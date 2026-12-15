//! The order system's way to an exchange's private REST API, where the
//! exchange refuses browsers (Bitget gives its signed routes no CORS).
//!
//! The browser signs each request with the account's secret, which never
//! leaves it; this server only carries the signed request on, to the
//! exchange's own host and a short list of its trading paths, and hands back
//! the answer. It sees the API key, the passphrase and a signature good for
//! that one request within the exchange's time window — never a secret, so it
//! cannot sign anything of its own. Nothing of a request is logged or kept.
//!
//! The broker code is added here, not taken from the browser: every order
//! tradoor carries is counted as tradoor's. Open to the order system's
//! accounts alone (the admin's, or a local mode's owner).

use std::sync::OnceLock;
use std::time::Duration;

use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use axum::Json;
use serde::Deserialize;
use tradoor_limits::Limited;

use crate::api::{ApiError, ApiResult, AppState};

/// tradoor's Bitget broker code ("Channel API Code"), the same in every build (web/src/trade/broker.ts holds it too).
pub const BITGET_API_CODE: &str = "b59zu";

const BITGET: &str = "https://api.bitget.com";

/// The paths carried, by method: trading, its settings and its reads. No transfer, no withdrawal, no sub-account.
const BITGET_POST: [&str; 13] = [
    "/api/v3/trade/place-order",
    "/api/v3/trade/cancel-order",
    "/api/v3/trade/modify-order",
    "/api/v3/trade/cancel-symbol-order",
    "/api/v3/trade/close-positions",
    "/api/v3/trade/place-strategy-order",
    "/api/v3/trade/modify-strategy-order",
    "/api/v3/trade/cancel-strategy-order",
    "/api/v3/account/set-leverage",
    "/api/v3/account/set-hold-mode",
    "/api/v3/account/set-margin",
    "/api/v3/trade/place-batch",
    "/api/v3/trade/cancel-batch",
];
const BITGET_GET: [&str; 9] = [
    "/api/v3/account/info",
    "/api/v3/account/settings",
    "/api/v3/account/assets",
    "/api/v3/position/current-position",
    "/api/v3/trade/unfilled-orders",
    "/api/v3/trade/unfilled-strategy-orders",
    "/api/v3/trade/history-orders",
    "/api/v3/trade/fills",
    "/api/v3/trade/order-info",
];
/// The orders the broker code is counted on (Bitget's list; harmless anywhere else, so every trading POST carries it).
const BROKER_PREFIX: &str = "/api/v3/trade/";

#[derive(Deserialize)]
pub struct Signed {
    method: String,
    path: String,
    /// As signed: sorted, unencoded.
    #[serde(default)]
    query: String,
    /// As signed, byte for byte.
    #[serde(default)]
    body: String,
    key: String,
    sign: String,
    ts: String,
    passphrase: String,
    /// Bitget's demo (`paptrading: 1`).
    #[serde(default)]
    demo: bool,
}

fn client(state: &AppState) -> &'static reqwest::Client {
    static HTTP: OnceLock<reqwest::Client> = OnceLock::new();
    HTTP.get_or_init(|| {
        reqwest::Client::builder()
            .dns_resolver(state.relay.doh.resolver())
            .user_agent(concat!("tradoor/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("an HTTP client")
    })
}

/// A header's value as an exchange gives them: short, printable, nothing to split a header on.
fn plain(v: &str, max: usize) -> bool {
    !v.is_empty() && v.len() <= max && v.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
}

/// Why a signed request is not carried, or None.
fn refuse(s: &Signed) -> Option<&'static str> {
    let listed = match s.method.as_str() {
        "POST" => BITGET_POST.contains(&s.path.as_str()),
        "GET" => BITGET_GET.contains(&s.path.as_str()),
        _ => false,
    };
    if !listed {
        return Some("not a trading path tradoor carries");
    }
    if s.method == "GET" && !s.body.is_empty() {
        return Some("a GET has no body");
    }
    if s.query.len() > 512 || !s.query.bytes().all(|b| b.is_ascii_alphanumeric() || b"=&_.-".contains(&b)) {
        return Some("query");
    }
    if s.body.len() > 16 * 1024 {
        return Some("body too long");
    }
    if !(plain(&s.key, 128) && plain(&s.sign, 256) && plain(&s.passphrase, 128) && s.ts.len() <= 16 && s.ts.bytes().all(|b| b.is_ascii_digit())) {
        return Some("signature headers");
    }
    None
}

/// `POST /api/trade/bitget`: one signed Bitget request, carried and answered with Bitget's own status and body.
pub async fn bitget(State(state): State<AppState>, headers: HeaderMap, Json(s): Json<Signed>) -> ApiResult<Response> {
    if !crate::presence::admin_session(&state, &headers).await {
        return Err(ApiError::forbidden("the order system is not open to this account"));
    }
    if let Some(why) = refuse(&s) {
        return Err(ApiError::bad_request(why));
    }
    let url = if s.query.is_empty() { format!("{BITGET}{}", s.path) } else { format!("{BITGET}{}?{}", s.path, s.query) };
    let http = client(&state);
    let mut req = if s.method == "POST" { http.post(&url).body(s.body) } else { http.get(&url) };
    req = req
        .header("ACCESS-KEY", &s.key)
        .header("ACCESS-SIGN", &s.sign)
        .header("ACCESS-TIMESTAMP", &s.ts)
        .header("ACCESS-PASSPHRASE", &s.passphrase)
        .header(header::CONTENT_TYPE, "application/json")
        .header("locale", "en-US");
    if s.demo {
        req = req.header("paptrading", "1");
    }
    if s.method == "POST" && s.path.starts_with(BROKER_PREFIX) {
        req = req.header("X-CHANNEL-API-CODE", BITGET_API_CODE);
    }
    // Inside this server's share of Bitget's allowance: a second's wait at most, never a ban for the VPS.
    let resp = req.send_limited_within(Duration::from_secs(1)).await.map_err(|e| ApiError(StatusCode::BAD_GATEWAY, if e.is_held() { e.to_string() } else { "Bitget could not be reached".into() }))?;
    let status = resp.status();
    let bytes = resp.bytes().await.map_err(|_| ApiError(StatusCode::BAD_GATEWAY, "Bitget's answer was cut off".into()))?;
    Ok(Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(bytes))
        .unwrap_or_else(|_| Response::new(Body::empty())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signed(method: &str, path: &str) -> Signed {
        Signed { method: method.into(), path: path.into(), query: String::new(), body: String::new(), key: "bg_abc".into(), sign: "c2lnbg==".into(), ts: "1700000000000".into(), passphrase: "pass".into(), demo: true }
    }

    #[test]
    fn only_trading_paths_are_carried() {
        assert_eq!(refuse(&signed("POST", "/api/v3/trade/place-order")), None);
        assert_eq!(refuse(&signed("GET", "/api/v3/trade/unfilled-orders")), None);
        // No way to move funds, however the path is spelled.
        for p in ["/api/v3/account/transfer", "/api/v2/spot/wallet/withdrawal", "/api/v3/trade/../account/transfer", "/api/v3/trade/place-order/"] {
            assert!(refuse(&signed("POST", p)).is_some(), "{p}");
        }
        assert!(refuse(&signed("GET", "/api/v3/trade/place-order")).is_some(), "a POST path is not a GET one");
        assert!(refuse(&signed("DELETE", "/api/v3/trade/place-order")).is_some());
    }

    #[test]
    fn nothing_can_be_slipped_into_the_query_or_headers() {
        let mut s = signed("GET", "/api/v3/trade/fills");
        s.query = "category=USDT-FUTURES&limit=100".into();
        assert_eq!(refuse(&s), None);
        s.query = "a=b#frag".into();
        assert!(refuse(&s).is_some());
        let mut s = signed("POST", "/api/v3/trade/place-order");
        s.passphrase = "pass\r\nX-Evil: 1".into();
        assert!(refuse(&s).is_some());
        let mut s = signed("POST", "/api/v3/trade/place-order");
        s.ts = "17e12".into();
        assert!(refuse(&s).is_some());
    }

    #[test]
    fn the_broker_code_is_tradoors() {
        assert_eq!(BITGET_API_CODE, "b59zu");
    }
}
