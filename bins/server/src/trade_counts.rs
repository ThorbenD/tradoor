//! The order system's use, counted for the status page: the trading accounts
//! connected and the fills of orders tradoor placed, by exchange and network.
//! The page sends them; an account is kept only as a hash of the exchange's
//! own account, never its address or key. A fill is a row once, however often
//! it is sent.

use axum::extract::{Query, State};
use axum::http::{header, HeaderMap};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use tradoor_store::now_ms;

use crate::api::{owner, ApiError, ApiResult, AppState};
use crate::liquidations::DAY_MS;
use crate::presence::refused;

const VENUES: [&str; 4] = ["hyperliquid", "lighter", "bitget", "gate"];
/// Real money alone: testnets and demo accounts are not counted.
const NETWORKS: [&str; 1] = ["mainnet"];
const MAX_ACCOUNTS: usize = 50;
const MAX_FILLS: usize = 2_000;
/// The days of volume the status page shows.
const DAYS: i64 = 30;

#[derive(Deserialize)]
pub struct Account {
    venue: String,
    network: String,
    account: String,
}

#[derive(Deserialize)]
pub struct Fill {
    venue: String,
    network: String,
    account: String,
    tid: String,
    at: i64,
    notional: f64,
    fee: f64,
    taker: bool,
}

#[derive(Deserialize)]
pub struct Counts {
    #[serde(default)]
    accounts: Vec<Account>,
    /// `accounts` is every account this browser has: the others it sent before were taken out.
    #[serde(default)]
    all: bool,
    #[serde(default)]
    fills: Vec<Fill>,
}

/// Whether a row is counted: an exchange of the order system's, on real money.
/// A testnet's, from a page not yet reloaded, is passed over.
fn place(venue: &str, network: &str) -> ApiResult<bool> {
    if VENUES.contains(&venue) {
        Ok(NETWORKS.contains(&network))
    } else {
        Err(ApiError::bad_request("venue unknown"))
    }
}

/// The exchange's account, as kept: a hash, so the table names no one.
fn hashed(venue: &str, network: &str, account: &str) -> ApiResult<String> {
    if account.is_empty() || account.len() > 200 {
        return Err(ApiError::bad_request("account must be 1 to 200 characters"));
    }
    Ok(crate::session::hash(&format!("{venue}:{network}:{}", account.to_ascii_lowercase())))
}

fn fill_ok(f: &Fill, now: i64) -> bool {
    !f.tid.is_empty()
        && f.tid.len() <= 100
        && f.at > 1_600_000_000_000
        && f.at <= now + DAY_MS
        && f.notional.is_finite()
        && (0.0..1e10).contains(&f.notional)
        && f.fee.is_finite()
        && f.fee.abs() < 1e8
}

/// `POST /api/trade/counts` `{accounts: [{venue, network, account}], all, fills: [{venue, network, account, tid, at, notional, fee, taker}]}`:
/// the accounts the order system has connected, and fills of tradoor's own orders.
/// For the order system's accounts alone, like the rest of it.
pub async fn report(State(state): State<AppState>, headers: HeaderMap, Json(body): Json<Counts>) -> ApiResult<Json<Value>> {
    if !crate::presence::admin_session(&state, &headers).await {
        return Err(ApiError::forbidden("the order system is not open to this account"));
    }
    let who = owner(&headers)?;
    if body.accounts.len() > MAX_ACCOUNTS || body.fills.len() > MAX_FILLS {
        return Err(ApiError::bad_request(format!("at most {MAX_ACCOUNTS} accounts and {MAX_FILLS} fills a call")));
    }
    let now = now_ms();
    let client = state.pool.get().await?;
    let mut kept = Vec::with_capacity(body.accounts.len());
    for a in &body.accounts {
        if !place(&a.venue, &a.network)? {
            continue;
        }
        let account = hashed(&a.venue, &a.network, &a.account)?;
        client
            .execute(
                "INSERT INTO trade_account (venue, network, account, owner, first_seen, last_seen) VALUES ($1, $2, $3, $4, $5, $5)
                 ON CONFLICT (venue, network, account) DO UPDATE SET last_seen = $5, owner = $4, removed_at = NULL",
                &[&a.venue, &a.network, &account, &who, &now],
            )
            .await?;
        kept.push(format!("{}:{}:{account}", a.venue, a.network));
    }
    if body.all {
        client
            .execute(
                "UPDATE trade_account SET removed_at = $2 WHERE owner = $1 AND removed_at IS NULL AND NOT (venue || ':' || network || ':' || account = ANY($3))",
                &[&who, &now, &kept],
            )
            .await?;
    }
    let mut added = 0;
    for f in &body.fills {
        if !place(&f.venue, &f.network)? || !fill_ok(f, now) {
            continue;
        }
        let account = hashed(&f.venue, &f.network, &f.account)?;
        added += client
            .execute(
                "INSERT INTO trade_fill (venue, network, account, tid, at, notional, fee, taker) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                 ON CONFLICT DO NOTHING",
                &[&f.venue, &f.network, &account, &f.tid, &f.at, &f.notional, &f.fee, &f.taker],
            )
            .await?;
    }
    Ok(Json(json!({ "added": added })))
}

/// The days asked for: `from` and `to`, each a UTC day's start in ms, both days counted.
#[derive(Deserialize)]
pub struct Range {
    from: Option<i64>,
    to: Option<i64>,
}

/// The range as [start, end): whole UTC days, the last 30 when none is asked for, `to` never before `from`.
fn span(q: &Range, now: i64) -> (i64, i64) {
    let day = |ms: i64| ms - ms.rem_euclid(DAY_MS);
    let today = day(now);
    let end = q.to.map_or(today, day) + DAY_MS;
    let start = q.from.map_or(today - (DAYS - 1) * DAY_MS, |f| day(f.max(0)));
    (start.min(end - DAY_MS), end)
}

/// `GET /api/admin/trade-counts?from=&to=`: by exchange and network, the accounts and what
/// tradoor's orders filled — ever, in the days asked for (the last 30 if none) and today,
/// UTC — and a row a day of that range.
pub async fn admin(State(state): State<AppState>, headers: HeaderMap, Query(q): Query<Range>) -> Response {
    if let Some(answer) = refused(&state, &headers).await {
        return answer;
    }
    let now = now_ms();
    let today = now - now.rem_euclid(DAY_MS);
    let (month, end) = span(&q, now);
    let read = async {
        let client = state.pool.get().await?;
        let accounts = client
            .query(
                "SELECT venue, network, count(*), count(*) FILTER (WHERE first_seen >= $1 AND first_seen < $2), count(*) FILTER (WHERE last_seen >= $1), count(DISTINCT owner)
                 FROM trade_account WHERE removed_at IS NULL GROUP BY 1, 2",
                &[&month, &end],
            )
            .await?;
        let fills = client
            .query(
                "SELECT venue, network, count(*), count(*) FILTER (WHERE at >= $1 AND at < $3), count(*) FILTER (WHERE at >= $2),
                        coalesce(sum(notional), 0), coalesce(sum(notional) FILTER (WHERE at >= $1 AND at < $3), 0), coalesce(sum(notional) FILTER (WHERE at >= $2), 0),
                        coalesce(sum(fee), 0), count(DISTINCT account) FILTER (WHERE at >= $1 AND at < $3), count(*) FILTER (WHERE taker), min(at),
                        coalesce(sum(fee) FILTER (WHERE at >= $1 AND at < $3), 0), count(*) FILTER (WHERE taker AND at >= $1 AND at < $3)
                 FROM trade_fill GROUP BY 1, 2",
                &[&month, &today, &end],
            )
            .await?;
        let days = client
            .query(
                "SELECT at - at % $2 AS day, venue, network, count(*), sum(notional) FROM trade_fill WHERE at >= $1 AND at < $3 GROUP BY 1, 2, 3 ORDER BY 1 DESC, 2, 3",
                &[&month, &DAY_MS, &end],
            )
            .await?;
        let mut rows: Vec<Value> = Vec::new();
        for venue in VENUES {
            for network in NETWORKS {
                let a = accounts.iter().find(|r| r.get::<_, &str>(0) == venue && r.get::<_, &str>(1) == network);
                let f = fills.iter().find(|r| r.get::<_, &str>(0) == venue && r.get::<_, &str>(1) == network);
                if a.is_none() && f.is_none() {
                    continue;
                }
                let ai = |i: usize| a.map_or(0, |r| r.get::<_, i64>(i));
                let fi = |i: usize| f.map_or(0, |r| r.get::<_, i64>(i));
                let ff = |i: usize| f.map_or(0.0, |r| r.get::<_, f64>(i));
                rows.push(json!({
                    "venue": venue, "network": network,
                    "accounts": ai(2), "newMonth": ai(3), "seenMonth": ai(4), "users": ai(5),
                    "fills": fi(2), "fillsMonth": fi(3), "fillsToday": fi(4),
                    "volume": ff(5), "volumeMonth": ff(6), "volumeToday": ff(7),
                    "fees": ff(8), "tradedMonth": fi(9), "taker": fi(10),
                    "since": f.and_then(|r| r.get::<_, Option<i64>>(11)),
                    "feesRange": ff(12), "takerRange": fi(13),
                }));
            }
        }
        let days: Vec<Value> = days
            .iter()
            .map(|r| json!({ "day": r.get::<_, i64>(0), "venue": r.get::<_, &str>(1), "network": r.get::<_, &str>(2), "fills": r.get::<_, i64>(3), "volume": r.get::<_, f64>(4) }))
            .collect();
        anyhow::Ok(json!({ "now": now, "from": month, "to": end - DAY_MS, "exchanges": rows, "days": days }))
    };
    let body = read.await.unwrap_or(Value::Null);
    ([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(tid: &str, at: i64, notional: f64) -> Fill {
        Fill { venue: "gate".into(), network: "mainnet".into(), account: "x".into(), tid: tid.into(), at, notional, fee: 0.1, taker: true }
    }

    #[test]
    fn the_range_is_whole_utc_days_the_last_30_by_default() {
        let now = 20_000 * DAY_MS + 3_600_000;
        let none = Range { from: None, to: None };
        assert_eq!(span(&none, now), (19_971 * DAY_MS, 20_001 * DAY_MS));
        // Mid-day times are their day; `to` counts its whole day.
        let one = Range { from: Some(19_990 * DAY_MS + 5), to: Some(19_995 * DAY_MS + 7) };
        assert_eq!(span(&one, now), (19_990 * DAY_MS, 19_996 * DAY_MS));
        // From the start; and a `to` before `from` is that one day.
        assert_eq!(span(&Range { from: Some(0), to: None }, now), (0, 20_001 * DAY_MS));
        assert_eq!(span(&Range { from: Some(19_995 * DAY_MS), to: Some(19_990 * DAY_MS) }, now), (19_990 * DAY_MS, 19_991 * DAY_MS));
    }

    #[test]
    fn only_the_four_exchanges_on_real_money() {
        assert_eq!(place("gate", "mainnet").ok(), Some(true));
        assert_eq!(place("gate", "testnet").ok(), Some(false), "passed over, not refused");
        assert!(place("binance", "mainnet").is_err());
    }

    #[test]
    fn an_account_is_kept_as_a_hash_alone() {
        let h = hashed("hyperliquid", "mainnet", "0xABCdef").unwrap();
        assert_eq!(h.len(), 64);
        assert!(!h.contains("abcdef"));
        assert_eq!(h, hashed("hyperliquid", "mainnet", "0xabcdef").unwrap(), "addresses are matched without case");
        assert_ne!(h, hashed("hyperliquid", "testnet", "0xabcdef").unwrap());
        assert!(hashed("gate", "mainnet", "").is_err());
    }

    #[test]
    fn a_fill_out_of_reason_is_left_out() {
        let now = 1_800_000_000_000;
        assert!(fill_ok(&fill("1", now - 1000, 250.0), now));
        assert!(!fill_ok(&fill("", now, 250.0), now));
        assert!(!fill_ok(&fill("1", 5, 250.0), now));
        assert!(!fill_ok(&fill("1", now + 2 * DAY_MS, 250.0), now));
        assert!(!fill_ok(&fill("1", now, f64::NAN), now));
        assert!(!fill_ok(&fill("1", now, -1.0), now));
    }
}
