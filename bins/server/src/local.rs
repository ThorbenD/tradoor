//! Local mode: a tradoor of one's own — on a desktop, a home server or a VPS —
//! with no Telegram or Discord bot to sign in through.
//!
//! The server keeps one account, its owner's (`account` row `local`/`local`),
//! and a browser signs in to it by asking: from the machine the server runs on
//! at once, from anywhere else with the server's password. What it gets is an
//! ordinary session (see `session`), so the journal, training, layouts, scripts
//! and every other account's thing work as they do for a Telegram account, and
//! every browser signed in shares them.
//!
//! There are no guests: a request that names a browser id without a session —
//! what reaches drawings, layouts, alerts, the journal, anything of someone's —
//! is refused (`session::middleware`), bar the few that sign in. What names no
//! one stays open as on any tradoor server: the page, the partitions under
//! /data, and the market data every reader shares (catalogue, relay, heatmap).
//!
//! "The machine the server runs on" is read strictly, because without a
//! password it is the only lock: the connection comes from loopback, no proxy
//! header says it was passed on from elsewhere, and the browser's own `Host`
//! and `Origin` name loopback too — a reverse proxy that forwards no address
//! still passes the page's public origin, and a page elsewhere that rebinds a
//! name to 127.0.0.1 still carries its own. A second user on a shared machine
//! can still connect from loopback: such a machine needs the password.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;

use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tradoor_store::now_ms;

use crate::api::AppState;
use crate::session::Sessions;

/// A password shorter than this is refused at start: the server may face the internet.
pub const MIN_PASSWORD: usize = 12;
/// Wrong passwords one address may send in a window before it waits.
const TRIES: u32 = 8;
const TRIES_WINDOW_MS: i64 = 15 * 60_000;
/// Every address's wrong passwords together, counted under this name: many
/// addresses guessing at once wait too.
const ALL: &str = "*";
const ALL_TRIES: u32 = 64;

pub struct Local {
    /// SHA-256 of the password; none lets this machine in only.
    password: Option<[u8; 32]>,
    /// Wrong passwords per address: how many, since when.
    misses: Mutex<HashMap<String, (u32, i64)>>,
}

impl Local {
    /// The owner's account, made on the first start in local mode and found on
    /// every one after, and known to `sessions` as an account's.
    pub async fn start(pool: &deadpool_postgres::Pool, sessions: &Sessions, password: &str) -> anyhow::Result<Self> {
        if !password.is_empty() && password.chars().count() < MIN_PASSWORD {
            anyhow::bail!("TRADOOR_LOCAL_PASSWORD must be {MIN_PASSWORD} characters or more");
        }
        let client = pool.get().await?;
        let fresh = fresh_owner();
        let now = now_ms();
        // Kept if it is there: the account, and everything under its id, outlives a restart.
        client
            .execute(
                "INSERT INTO account (provider, subject, owner, name, since, seen_at) VALUES ('local', 'local', $1, 'This server', $2, $2) ON CONFLICT (provider, subject) DO NOTHING",
                &[&fresh, &now],
            )
            .await?;
        sessions.add_account(&owner(&client).await?);
        let password = (!password.is_empty()).then(|| Sha256::digest(password.as_bytes()).into());
        Ok(Self { password, misses: Mutex::new(HashMap::new()) })
    }

    pub fn has_password(&self) -> bool {
        self.password.is_some()
    }

    fn password_matches(&self, given: &str) -> bool {
        let Some(want) = self.password else { return false };
        let got: [u8; 32] = Sha256::digest(given.as_bytes()).into();
        // Every byte compared, whatever the first wrong one: no timing to read.
        want.iter().zip(got.iter()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
    }

    /// Whether `who` may try again, and the miss written down when it may not have.
    fn may_try(&self, who: &str) -> bool {
        let now = now_ms();
        let Ok(mut misses) = self.misses.lock() else { return false };
        misses.retain(|_, (_, since)| now - *since < TRIES_WINDOW_MS);
        let most = if who == ALL { ALL_TRIES } else { TRIES };
        misses.get(who).is_none_or(|(n, _)| *n < most)
    }

    fn missed(&self, who: &str) {
        let now = now_ms();
        if let Ok(mut misses) = self.misses.lock() {
            let entry = misses.entry(who.to_string()).or_insert((0, now));
            entry.0 += 1;
        }
    }
}

/// The id the owner's things are kept under, read each time: joining the
/// account with a Telegram one (`account::merge`) may have moved it.
async fn owner(client: &tokio_postgres::Client) -> Result<String, tokio_postgres::Error> {
    Ok(client.query_one("SELECT owner FROM account WHERE provider = 'local' AND subject = 'local'", &[]).await?.get(0))
}

fn fresh_owner() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the system's randomness");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A name for this machine: `localhost`, a name under it, or a loopback address, with or without a port.
fn loopback_host(host: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    // `[::1]:8080`, `[::1]`, `127.0.0.1:8080`, `localhost:5173`
    let name = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or_default().to_string()
    } else {
        host.rsplit_once(':').filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit())).map_or(host.clone(), |(name, _)| name.to_string())
    };
    name == "localhost" || name.ends_with(".localhost") || name.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// The page's origin, `http://127.0.0.1:8080`, names this machine.
fn loopback_origin(origin: &str) -> bool {
    origin.strip_prefix("http://").or_else(|| origin.strip_prefix("https://")).is_some_and(|rest| !rest.contains('/') && loopback_host(rest))
}

/// Headers a proxy adds to say whom it passes a request on for.
const FORWARDED: [&str; 5] = ["forwarded", "x-forwarded-for", "x-real-ip", "cf-connecting-ip", "true-client-ip"];

/// A request from the machine the server runs on, read strictly (see the module's note).
fn from_this_machine(peer: SocketAddr, headers: &HeaderMap) -> bool {
    let text = |name: header::HeaderName| headers.get(name).and_then(|v| v.to_str().ok());
    peer.ip().is_loopback()
        && FORWARDED.iter().all(|h| !headers.contains_key(*h))
        && text(header::HOST).is_some_and(loopback_host)
        && text(header::ORIGIN).is_some_and(loopback_origin)
}

/// `POST /api/account/local`: a session of the server's account for this
/// browser — at once from this machine, with `{password}` from elsewhere.
pub async fn sign_in(State(state): State<AppState>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Option<Json<Value>>) -> Response {
    let Some(local) = state.local.as_ref() else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "this server is not in local mode" }))).into_response();
    };
    let refuse = |status: StatusCode, error: &str, password: bool| (status, Json(json!({ "error": error, "password": password }))).into_response();
    if local.has_password() {
        // Behind a proxy on this machine every visitor shares its address and the
        // proxy's header tells them apart; from anywhere else a header is the
        // sender's to make up, so the connection's own address counts.
        let who = if peer.ip().is_loopback() { crate::limits::client(&headers).unwrap_or_else(|| peer.ip().to_string()) } else { peer.ip().to_string() };
        if !local.may_try(&who) || !local.may_try(ALL) {
            return refuse(StatusCode::TOO_MANY_REQUESTS, "too many wrong passwords: wait a quarter of an hour", true);
        }
        let given = body.as_ref().and_then(|Json(b)| b["password"].as_str()).unwrap_or_default();
        if given.is_empty() {
            return refuse(StatusCode::UNAUTHORIZED, "this server asks for its password", true);
        }
        if given.len() > 1024 || !local.password_matches(given) {
            local.missed(&who);
            local.missed(ALL);
            tracing::warn!(from = %who, "local mode: a wrong password");
            return refuse(StatusCode::UNAUTHORIZED, "that is not this server's password", true);
        }
    } else if !from_this_machine(peer, &headers) {
        return refuse(StatusCode::FORBIDDEN, "this server lets in the machine it runs on only: set TRADOOR_LOCAL_PASSWORD to open it from other devices", false);
    }
    let agent = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok());
    let opened = async {
        let owner = owner(&*state.pool.get().await?).await?;
        state.sessions.open(&owner, "local", None, agent).await
    };
    match opened.await {
        Ok(session) => {
            tracing::info!("local mode: a browser signed in");
            crate::session::hand_over(&session, false, json!({}))
        }
        Err(e) => {
            tracing::error!(error = %e, "opening a local session");
            refuse(StatusCode::SERVICE_UNAVAILABLE, "the session could not be kept: try again", false)
        }
    }
}

/// What a browser id may still ask of a server in local mode without a
/// session: what it is, signing in, and what keeps its own key or comes back
/// from Discord's page.
pub fn open_without_session(path: &str) -> bool {
    let path = path.strip_prefix("/api").unwrap_or(path);
    matches!(path, "/health" | "/account" | "/account/local" | "/discord/callback") || path.starts_with("/admin/")
}

/// `401` with the flag the page acts on: it asks the server for a session.
pub fn sign_in_first() -> Response {
    (StatusCode::UNAUTHORIZED, Json(json!({ "error": "sign in to this server first", "local": true }))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(*k, HeaderValue::from_str(v).unwrap());
        }
        h
    }

    const HERE: &str = "127.0.0.1:50000";

    #[test]
    fn only_a_browser_on_this_machine_is_let_in_without_a_password() {
        let peer: SocketAddr = HERE.parse().unwrap();
        let page = [("host", "127.0.0.1:8080"), ("origin", "http://127.0.0.1:8080")];
        assert!(from_this_machine(peer, &headers(&page)));
        assert!(from_this_machine(peer, &headers(&[("host", "localhost:5173"), ("origin", "http://localhost:5173")])), "the dev server's proxy");
        assert!(from_this_machine("[::1]:5000".parse().unwrap(), &headers(&[("host", "[::1]:8080"), ("origin", "http://[::1]:8080")])));
        assert!(!from_this_machine("192.168.1.20:5000".parse().unwrap(), &headers(&page)), "another device on the network");
        assert!(!from_this_machine("172.17.0.1:5000".parse().unwrap(), &headers(&page)), "docker's bridge: could be anyone");
        assert!(!from_this_machine(peer, &headers(&[("host", "127.0.0.1:8080"), ("origin", "http://127.0.0.1:8080"), ("x-real-ip", "203.0.113.9")])), "passed on by a proxy");
        assert!(!from_this_machine(peer, &headers(&[("host", "127.0.0.1:8080"), ("origin", "http://127.0.0.1:8080"), ("x-forwarded-for", "127.0.0.1")])), "any proxy header at all");
        assert!(!from_this_machine(peer, &headers(&[("host", "127.0.0.1:8080"), ("origin", "https://trade.example.com")])), "a proxy that forwards no address still passes the page's origin");
        assert!(!from_this_machine(peer, &headers(&[("host", "evil.example:8080"), ("origin", "http://evil.example:8080")])), "a name rebound to 127.0.0.1");
        assert!(!from_this_machine(peer, &headers(&[("host", "127.0.0.1:8080")])), "no origin: not a page's request");
    }

    #[test]
    fn loopback_names() {
        for yes in ["localhost", "localhost:8080", "app.localhost:5173", "127.0.0.1", "127.0.0.1:8080", "127.5.5.5:1", "[::1]", "[::1]:8080", "LOCALHOST:80"] {
            assert!(loopback_host(yes), "{yes}");
        }
        for no in ["", "example.com", "localhost.example.com", "10.0.0.1:8080", "0.0.0.0:8080", "[::]:8080", "127.0.0.1.nip.io"] {
            assert!(!loopback_host(no), "{no}");
        }
        assert!(loopback_origin("http://localhost:5173") && loopback_origin("https://127.0.0.1"));
        assert!(!loopback_origin("null") && !loopback_origin("http://localhost:5173/x") && !loopback_origin("file://"));
    }

    #[test]
    fn signing_in_and_health_are_all_that_is_open_without_a_session() {
        for open in ["/health", "/api/health", "/account", "/account/local", "/api/account/local", "/discord/callback", "/admin/status"] {
            assert!(open_without_session(open), "{open}");
        }
        for shut in ["/journal", "/api/drawings", "/account/favourites", "/account/signin", "/markets", "/relay/rest", "/messenger"] {
            assert!(!open_without_session(shut), "{shut}");
        }
    }

    #[test]
    fn a_password_is_compared_whole_and_wrong_ones_are_counted() {
        let local = Local { password: Some(Sha256::digest(b"correct horse battery").into()), misses: Mutex::new(HashMap::new()) };
        assert!(local.password_matches("correct horse battery"));
        assert!(!local.password_matches("correct horse batter") && !local.password_matches(""));
        for _ in 0..TRIES {
            assert!(local.may_try("203.0.113.9"));
            local.missed("203.0.113.9");
        }
        assert!(!local.may_try("203.0.113.9"), "eight misses: it waits");
        assert!(local.may_try("198.51.100.7"), "another address does not");
        for _ in 0..ALL_TRIES {
            local.missed(ALL);
        }
        assert!(!local.may_try(ALL), "and past the overall bound, every address waits");
        let open = Local { password: None, misses: Mutex::new(HashMap::new()) };
        assert!(!open.password_matches(""), "no password set opens nothing by password");
    }
}
