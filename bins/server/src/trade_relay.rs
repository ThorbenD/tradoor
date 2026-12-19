//! The order system's way to an exchange's private REST API, where the
//! exchange refuses browsers (Bitget and Gate give their signed routes no
//! CORS, and Gate's testnet none at all).
//!
//! The browser signs each request with the account's secret, which never
//! leaves it; this server only carries the signed request on, to the
//! exchange's own host and a short list of its trading paths, and hands back
//! the answer. It sees the API key (and Bitget's passphrase) and a signature
//! good for that one request within the exchange's time window — never a
//! secret, so it cannot sign anything of its own. Nothing of a request is
//! logged or kept.
//!
//! The broker code is added here, not taken from the browser: every order
//! tradoor carries is counted as tradoor's. Open to the order system's
//! accounts alone (the admin's, or a local mode's owner). An exchange added
//! to the order system is a row in `EXCHANGES`.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use axum::Json;
use serde::Deserialize;
use tradoor_limits::Limited;

use crate::api::{ApiError, ApiResult, AppState};

/// tradoor's Bitget broker code ("Channel API Code"), the same in every build (web/src/trade/broker.ts holds it too).
pub const BITGET_API_CODE: &str = "b59zu";
/// tradoor's Gate broker id (`X-Gate-Channel-Id`).
pub const GATE_CHANNEL_ID: &str = "tradoortradoor";

/// One exchange as carried: its hosts, its paths, the headers a request is signed with, and its broker code.
pub struct Exchange {
    pub name: &'static str,
    live: &'static str,
    demo: &'static str,
    /// Method and path; `{}` is one segment of letters, digits and `_` (an order's id, a market).
    routes: &'static [(&'static str, &'static str)],
    /// GETs that need no key: market data on a testnet that refuses browsers.
    public: &'static [&'static str],
    /// The signature's headers, all needed on any other request.
    auth: &'static [&'static str],
    /// Headers every request carries, demo or not.
    fixed: &'static [(&'static str, &'static str)],
    /// The demo's own header, when it shares the real exchange's host.
    demo_header: Option<(&'static str, &'static str)>,
    /// The broker code's header, and which paths it goes on.
    broker: (&'static str, &'static str, fn(&str, &str) -> bool),
}

pub static EXCHANGES: [Exchange; 2] = [
    Exchange {
        name: "bitget",
        live: "https://api.bitget.com",
        demo: "https://api.bitget.com",
        routes: &[
            ("POST", "/api/v3/trade/place-order"),
            ("POST", "/api/v3/trade/cancel-order"),
            ("POST", "/api/v3/trade/modify-order"),
            ("POST", "/api/v3/trade/cancel-symbol-order"),
            ("POST", "/api/v3/trade/close-positions"),
            ("POST", "/api/v3/trade/place-strategy-order"),
            ("POST", "/api/v3/trade/modify-strategy-order"),
            ("POST", "/api/v3/trade/cancel-strategy-order"),
            ("POST", "/api/v3/trade/place-batch"),
            ("POST", "/api/v3/trade/cancel-batch"),
            ("POST", "/api/v3/account/set-leverage"),
            ("POST", "/api/v3/account/set-hold-mode"),
            ("POST", "/api/v3/account/set-margin"),
            ("GET", "/api/v3/account/info"),
            ("GET", "/api/v3/account/settings"),
            ("GET", "/api/v3/account/assets"),
            ("GET", "/api/v3/position/current-position"),
            ("GET", "/api/v3/trade/unfilled-orders"),
            ("GET", "/api/v3/trade/unfilled-strategy-orders"),
            ("GET", "/api/v3/trade/history-orders"),
            ("GET", "/api/v3/trade/fills"),
            ("GET", "/api/v3/trade/order-info"),
            ("GET", "/api/v3/account/financial-records"),
        ],
        public: &[],
        auth: &["ACCESS-KEY", "ACCESS-SIGN", "ACCESS-TIMESTAMP", "ACCESS-PASSPHRASE"],
        fixed: &[("locale", "en-US")],
        demo_header: Some(("paptrading", "1")),
        // Bitget counts it on its trading POSTs (harmless on the others there).
        broker: ("X-CHANNEL-API-CODE", BITGET_API_CODE, |method, path| method == "POST" && path.starts_with("/api/v3/trade/")),
    },
    Exchange {
        name: "gate",
        live: "https://api.gateio.ws",
        demo: "https://api-testnet.gateapi.io",
        routes: &[
            ("GET", "/api/v4/futures/usdt/contracts"),
            ("GET", "/api/v4/futures/usdt/tickers"),
            ("GET", "/api/v4/futures/usdt/candlesticks"),
            ("GET", "/api/v4/futures/usdt/accounts"),
            ("GET", "/api/v4/futures/usdt/positions"),
            ("GET", "/api/v4/futures/usdt/orders"),
            ("GET", "/api/v4/futures/usdt/my_trades"),
            ("GET", "/api/v4/futures/usdt/price_orders"),
            ("GET", "/api/v4/futures/usdt/account_book"),
            ("POST", "/api/v4/futures/usdt/orders"),
            ("PUT", "/api/v4/futures/usdt/orders/{}"),
            ("DELETE", "/api/v4/futures/usdt/orders/{}"),
            ("POST", "/api/v4/futures/usdt/price_orders"),
            ("DELETE", "/api/v4/futures/usdt/price_orders/{}"),
            ("POST", "/api/v4/futures/usdt/positions/{}/leverage"),
            ("POST", "/api/v4/futures/usdt/positions/{}/margin"),
        ],
        public: &["/api/v4/futures/usdt/contracts", "/api/v4/futures/usdt/tickers", "/api/v4/futures/usdt/candlesticks"],
        auth: &["KEY", "SIGN", "Timestamp"],
        fixed: &[],
        demo_header: None,
        // Gate counts it on any request; every one carries it.
        broker: ("X-Gate-Channel-Id", GATE_CHANNEL_ID, |_, _| true),
    },
];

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
    /// The signature's headers, by the exchange's names.
    #[serde(default)]
    headers: HashMap<String, String>,
    /// The exchange's demo or testnet.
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
fn plain(v: &str) -> bool {
    !v.is_empty() && v.len() <= 256 && v.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
}

/// Whether `path` is the route `pattern`: `{}` one segment of letters, digits and `_`.
fn matches(pattern: &str, path: &str) -> bool {
    let (mut p, mut q) = (pattern.split('/'), path.split('/'));
    loop {
        match (p.next(), q.next()) {
            (None, None) => return true,
            (Some("{}"), Some(seg)) if !seg.is_empty() && seg.len() <= 64 && seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') => {}
            (Some(a), Some(b)) if a == b && a != "{}" => {}
            _ => return false,
        }
    }
}

/// Why a signed request is not carried, or None.
fn refuse(x: &Exchange, s: &Signed) -> Option<&'static str> {
    if !x.routes.iter().any(|(m, p)| *m == s.method && matches(p, &s.path)) {
        return Some("not a trading path tradoor carries");
    }
    if (s.method == "GET" || s.method == "DELETE") && !s.body.is_empty() {
        return Some("this method has no body");
    }
    if s.query.len() > 512 || !s.query.bytes().all(|b| b.is_ascii_alphanumeric() || b"=&_.-".contains(&b)) {
        return Some("query");
    }
    if s.body.len() > 16 * 1024 {
        return Some("body too long");
    }
    if s.headers.keys().any(|k| !x.auth.contains(&k.as_str())) || !s.headers.values().all(|v| plain(v)) {
        return Some("signature headers");
    }
    let signed = x.auth.iter().all(|h| s.headers.contains_key(*h));
    if !signed && !(s.method == "GET" && s.headers.is_empty() && x.public.contains(&s.path.as_str())) {
        return Some("signature headers");
    }
    None
}

/// `POST /api/trade/{exchange}`: one signed request, carried and answered with the exchange's own status and body.
pub async fn carry(State(state): State<AppState>, Path(name): Path<String>, headers: HeaderMap, Json(s): Json<Signed>) -> ApiResult<Response> {
    if !crate::presence::admin_session(&state, &headers).await {
        return Err(ApiError::forbidden("the order system is not open to this account"));
    }
    let Some(x) = EXCHANGES.iter().find(|x| x.name == name) else { return Err(ApiError::not_found("no such exchange")) };
    if let Some(why) = refuse(x, &s) {
        return Err(ApiError::bad_request(why));
    }
    let host = if s.demo { x.demo } else { x.live };
    let url = if s.query.is_empty() { format!("{host}{}", s.path) } else { format!("{host}{}?{}", s.path, s.query) };
    let method = reqwest::Method::from_bytes(s.method.as_bytes()).map_err(|_| ApiError::bad_request("method"))?;
    let http = client(&state);
    let mut req = http.request(method, &url).header(header::CONTENT_TYPE, "application/json");
    if !s.body.is_empty() {
        req = req.body(s.body.clone());
    }
    for (k, v) in &s.headers {
        req = req.header(k.as_str(), v.as_str());
    }
    for (k, v) in x.fixed {
        req = req.header(*k, *v);
    }
    if let (true, Some((k, v))) = (s.demo, x.demo_header) {
        req = req.header(k, v);
    }
    let (broker, code, on) = x.broker;
    if on(&s.method, &s.path) {
        req = req.header(broker, code);
    }
    // Inside this server's share of the exchange's allowance: a second's wait at most, never a ban for the VPS.
    let resp = req.send_limited_within(Duration::from_secs(1)).await.map_err(|e| ApiError(StatusCode::BAD_GATEWAY, if e.is_held() { e.to_string() } else { format!("{} could not be reached", x.name) }))?;
    let status = resp.status();
    let bytes = resp.bytes().await.map_err(|_| ApiError(StatusCode::BAD_GATEWAY, "the exchange's answer was cut off".into()))?;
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

    fn ex(name: &str) -> &'static Exchange {
        EXCHANGES.iter().find(|x| x.name == name).unwrap()
    }

    fn signed(x: &Exchange, method: &str, path: &str) -> Signed {
        Signed { method: method.into(), path: path.into(), query: String::new(), body: String::new(), headers: x.auth.iter().map(|h| (h.to_string(), "c2lnbg".to_string())).collect(), demo: true }
    }

    #[test]
    fn only_trading_paths_are_carried() {
        let b = ex("bitget");
        assert_eq!(refuse(b, &signed(b, "POST", "/api/v3/trade/place-order")), None);
        assert_eq!(refuse(b, &signed(b, "GET", "/api/v3/trade/unfilled-orders")), None);
        // No way to move funds, however the path is spelled.
        for p in ["/api/v3/account/transfer", "/api/v2/spot/wallet/withdrawal", "/api/v3/trade/../account/transfer", "/api/v3/trade/place-order/"] {
            assert!(refuse(b, &signed(b, "POST", p)).is_some(), "{p}");
        }
        assert!(refuse(b, &signed(b, "GET", "/api/v3/trade/place-order")).is_some(), "a POST path is not a GET one");
        let g = ex("gate");
        assert_eq!(refuse(g, &signed(g, "DELETE", "/api/v4/futures/usdt/orders/58828460023836")), None);
        assert_eq!(refuse(g, &signed(g, "POST", "/api/v4/futures/usdt/positions/BTC_USDT/leverage")), None);
        for p in ["/api/v4/withdrawals", "/api/v4/wallet/transfers", "/api/v4/futures/usdt/orders/1/../../../wallet", "/api/v4/futures/usdt/orders/a%2Fb", "/api/v4/futures/usdt/orders/"] {
            assert!(refuse(g, &signed(g, "DELETE", p)).is_some(), "{p}");
            assert!(refuse(g, &signed(g, "POST", p)).is_some(), "{p}");
        }
    }

    #[test]
    fn a_request_is_signed_unless_it_reads_market_data() {
        let g = ex("gate");
        let mut s = signed(g, "GET", "/api/v4/futures/usdt/contracts");
        s.headers.clear();
        assert_eq!(refuse(g, &s), None, "the testnet's markets need no key");
        let mut s = signed(g, "GET", "/api/v4/futures/usdt/accounts");
        s.headers.clear();
        assert!(refuse(g, &s).is_some());
        let mut s = signed(g, "POST", "/api/v4/futures/usdt/orders");
        s.headers.remove("SIGN");
        assert!(refuse(g, &s).is_some());
        // Only the exchange's own signature headers: no broker code, no host.
        let mut s = signed(g, "POST", "/api/v4/futures/usdt/orders");
        s.headers.insert("X-Gate-Channel-Id".into(), "someone".into());
        assert!(refuse(g, &s).is_some());
    }

    #[test]
    fn nothing_can_be_slipped_into_the_query_or_headers() {
        let b = ex("bitget");
        let mut s = signed(b, "GET", "/api/v3/trade/fills");
        s.query = "category=USDT-FUTURES&limit=100".into();
        assert_eq!(refuse(b, &s), None);
        s.query = "a=b#frag".into();
        assert!(refuse(b, &s).is_some());
        let mut s = signed(b, "POST", "/api/v3/trade/place-order");
        s.headers.insert("ACCESS-PASSPHRASE".into(), "pass\r\nX-Evil: 1".into());
        assert!(refuse(b, &s).is_some());
        let mut s = signed(b, "DELETE", "/api/v3/trade/place-order");
        s.body = "{}".into();
        assert!(refuse(b, &s).is_some());
    }

    #[test]
    fn the_broker_codes_are_tradoors() {
        assert_eq!(BITGET_API_CODE, "b59zu");
        assert_eq!(GATE_CHANNEL_ID, "tradoortradoor");
        let (_, code, on) = ex("gate").broker;
        assert!(code == GATE_CHANNEL_ID && on("GET", "/api/v4/futures/usdt/accounts"));
        let (_, code, on) = ex("bitget").broker;
        assert!(code == BITGET_API_CODE && on("POST", "/api/v3/trade/place-order") && !on("GET", "/api/v3/trade/fills"));
    }
}
