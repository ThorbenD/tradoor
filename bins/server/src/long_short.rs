//! The long/short account ratio: the share of accounts long on Binance, Bybit
//! and OKX, every five minutes, for the coins open interest is recorded for.
//! The exchanges keep about a month of it, so a coin's month is backfilled when
//! it is first seen and the rest recorded from then on; closed days go to the
//! metric files (archive.rs), only the open ones stay in `long_short`.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::{ApiError, ApiResult, AppState};
use crate::archive::{self, Archive, LONG_SHORT};
use crate::liquidations::now_ms;
use crate::open_interest::{self as oi, Coin, Http, BINANCE, BYBIT, OKX};

const MINUTE: i64 = 60_000;
const STEP: i64 = 5 * MINUTE;
const DAY: i64 = 86_400_000;
/// Binance keeps thirty days; asking for the very edge of that is refused.
const BACKFILL_MS: i64 = 29 * DAY;
/// A new coin's month is filled once its first readings are in.
const BACKFILL_WAIT: Duration = Duration::from_secs(150);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exchange {
    Binance,
    Bybit,
    Okx,
}

pub const EXCHANGES: [Exchange; 3] = [Exchange::Binance, Exchange::Bybit, Exchange::Okx];

impl Exchange {
    fn column(self) -> &'static str {
        match self {
            Self::Binance => "binance",
            Self::Bybit => "bybit",
            Self::Okx => "okx",
        }
    }
}

fn num(v: &Value) -> Option<f64> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_f64()).filter(|n: &f64| n.is_finite())
}

fn int(v: &Value) -> Option<i64> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_i64())
}

/// Binance's `globalLongShortAccountRatio`: the long share as a fraction.
pub fn parse_binance(v: &Value) -> Vec<(i64, f64)> {
    v.as_array().into_iter().flatten().filter_map(|p| Some((int(&p["timestamp"])?, num(&p["longAccount"])? * 100.0))).collect()
}

/// Bybit's `account-ratio`: `buyRatio` is the long share, newest first.
pub fn parse_bybit(v: &Value) -> Vec<(i64, f64)> {
    let mut out: Vec<(i64, f64)> = v["result"]["list"].as_array().into_iter().flatten().filter_map(|p| Some((int(&p["timestamp"])?, num(&p["buyRatio"])? * 100.0))).collect();
    out.sort_by_key(|p| p.0);
    out
}

/// OKX's contract ratio is longs over shorts, newest first: the long share is r / (1 + r).
pub fn parse_okx(v: &Value) -> Vec<(i64, f64)> {
    let mut out: Vec<(i64, f64)> = v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let (t, r) = (int(&p[0])?, num(&p[1])?);
            (r >= 0.0).then(|| (t, r / (1.0 + r) * 100.0))
        })
        .collect();
    out.sort_by_key(|p| p.0);
    out
}

/// The exchange's readings from `from` up to `to`, oldest first; a coin it
/// does not list has none.
async fn read(http: &Http, exchange: Exchange, coin: &Coin, from: i64, to: i64) -> Vec<(i64, f64)> {
    let (name, bare) = (&coin.name, &coin.bare);
    let mut out: Vec<(i64, f64)> = Vec::new();
    let mut end = to;
    for _ in 0..120 {
        if end <= from {
            break;
        }
        let page = match exchange {
            Exchange::Binance => {
                let start = (end - 499 * STEP).max(from);
                http.get(&format!("{BINANCE}/futures/data/globalLongShortAccountRatio?symbol={name}USDT&period=5m&limit=500&startTime={start}&endTime={end}")).await.map(|v| parse_binance(&v))
            }
            Exchange::Bybit => {
                let start = (end - 499 * STEP).max(from);
                http.get(&format!("{BYBIT}/v5/market/account-ratio?category=linear&symbol={name}USDT&period=5min&limit=500&startTime={start}&endTime={end}")).await.map(|v| parse_bybit(&v))
            }
            Exchange::Okx => http.get(&format!("{OKX}/api/v5/rubik/stat/contracts/long-short-account-ratio-contract?instId={bare}-USDT-SWAP&period=5m&limit=100&end={end}")).await.map(|v| parse_okx(&v)),
        };
        let page = match page {
            Ok(p) => p,
            Err(e) => {
                if !e.starts_with("400") {
                    tracing::debug!(coin = %name, exchange = exchange.column(), error = %e, "long/short read failed");
                }
                break;
            }
        };
        let Some(&(oldest, _)) = page.first() else { break };
        out.extend(page.into_iter().filter(|(t, _)| *t >= from && *t < to && t % STEP == 0));
        if oldest >= end {
            break;
        }
        end = oldest - 1;
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    out.sort_by_key(|p| p.0);
    out.dedup_by_key(|p| p.0);
    out
}

pub struct Recorder {
    pool: deadpool_postgres::Pool,
    http: Http,
    oi: Arc<oi::Recorder>,
    archive: Arc<Archive>,
    filled: Mutex<HashSet<String>>,
}

impl Recorder {
    pub fn start(pool: deadpool_postgres::Pool, oi: Arc<oi::Recorder>, archive: Arc<Archive>, doh: &Arc<crate::dns::Doh>) -> anyhow::Result<Arc<Self>> {
        let recorder = Arc::new(Self { pool, http: Http::new(doh)?, oi, archive, filled: Mutex::new(HashSet::new()) });
        tokio::spawn(recorder.clone().poll());
        Ok(recorder)
    }

    pub fn open_interest(&self) -> &Arc<oi::Recorder> {
        &self.oi
    }

    /// A minute after each five, the newest readings of every coin.
    async fn poll(self: Arc<Self>) {
        loop {
            let now = now_ms();
            let next = now - now.rem_euclid(STEP) + STEP + MINUTE;
            tokio::time::sleep(Duration::from_millis((next - now) as u64)).await;
            let now = now_ms();
            for name in self.oi.coins() {
                let Some(coin) = Coin::parse(&name) else { continue };
                if self.filled.lock().map(|mut f| f.insert(name.clone())).unwrap_or(false) {
                    tokio::spawn(self.clone().backfill(coin.clone()));
                }
                for exchange in EXCHANGES {
                    let points = read(&self.http, exchange, &coin, now - 3 * STEP, now).await;
                    if let Err(e) = self.write(&name, exchange, &points).await {
                        tracing::error!(error = %e, "writing long/short");
                    }
                }
            }
        }
    }

    async fn write(&self, coin: &str, exchange: Exchange, points: &[(i64, f64)]) -> Result<(), String> {
        if points.is_empty() {
            return Ok(());
        }
        let client = self.pool.get().await.map_err(|e| e.to_string())?;
        let col = exchange.column();
        let coins: Vec<&str> = points.iter().map(|_| coin).collect();
        let times: Vec<i64> = points.iter().map(|p| p.0).collect();
        let values: Vec<f64> = points.iter().map(|p| p.1).collect();
        client
            .execute(
                &format!("INSERT INTO long_short (coin, time, {col}) SELECT * FROM UNNEST($1::text[], $2::int8[], $3::float8[]) ON CONFLICT (coin, time) DO UPDATE SET {col} = EXCLUDED.{col}"),
                &[&coins, &times, &values],
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// The month the exchanges keep: days already closed go straight to the
    /// files, under anything recorded; the open ones to the database.
    async fn backfill(self: Arc<Self>, coin: Coin) {
        tokio::time::sleep(BACKFILL_WAIT).await;
        let now = now_ms();
        let from = now - BACKFILL_MS;
        let from = from - from.rem_euclid(STEP);
        let closed = self.archive.closed(&LONG_SHORT).unwrap_or(i64::MIN);
        let mut rows = empty();
        for (c, exchange) in EXCHANGES.into_iter().enumerate() {
            let points = read(&self.http, exchange, &coin, from, now).await;
            let (old, open): (Vec<_>, Vec<_>) = points.into_iter().partition(|(t, _)| *t < closed);
            if let Err(e) = self.write(&coin.name, exchange, &open).await {
                tracing::warn!(coin = %coin.name, error = %e, "long/short backfill write failed");
            }
            let mut one = empty();
            for (t, v) in old {
                let mut row = [f64::NAN; 3];
                row[c] = v;
                one.push(t, &row);
            }
            rows = rows.merge(&one);
        }
        let n = rows.len();
        match self.archive.add(&LONG_SHORT, &coin.name, STEP, &rows) {
            Ok(()) => tracing::info!(coin = %coin.name, points = n, "long/short backfilled"),
            Err(e) => tracing::warn!(coin = %coin.name, error = %e, "long/short backfill failed"),
        }
    }
}

fn empty() -> tradoor_codec::Series {
    tradoor_codec::Series::empty(STEP, LONG_SHORT.scales)
}

#[derive(Deserialize)]
pub struct Params {
    coin: String,
    step: i64,
    from: i64,
    to: Option<i64>,
}

/// `GET /api/long-short?coin=BTC&step=3600000&from=…`: the share of accounts
/// long on each exchange, percent, averaged in steps, oldest first.
pub async fn history(State(state): State<AppState>, Query(p): Query<Params>) -> ApiResult<Json<Value>> {
    let recorder = state.long_short.as_ref().ok_or_else(|| ApiError::not_found("the long/short ratio is not being recorded on this server"))?;
    let coin = Coin::parse(&p.coin).ok_or_else(|| ApiError::bad_request("a coin is capital letters and digits, like BTC or 1000PEPE"))?;
    if !oi::STEPS.contains(&p.step) || p.step < STEP {
        return Err(ApiError::bad_request("step is one of 300000, 900000, 1800000, 3600000 or 86400000 ms"));
    }
    let to = p.to.unwrap_or_else(now_ms);
    let from = p.from - p.from.rem_euclid(p.step);
    if to <= from || (to - from) / p.step > oi::MAX_BUCKETS {
        return Err(ApiError::bad_request(format!("from..to must span 1 to {} steps", oi::MAX_BUCKETS)));
    }
    let open_interest = recorder.open_interest();
    if !open_interest.coins().contains(&coin.name) {
        if !state.catalog.lists_perp(&coin.name).await {
            return Err(ApiError::not_found(format!("no exchange lists a {} perpetual", coin.name)));
        }
        open_interest.track(&coin.name).await;
    }
    // Closed days from the files, the rest from the database; before any day is
    // closed, the files hold what came before the database's first day.
    let client = state.pool.get().await?;
    let closed = match state.archive.closed(&LONG_SHORT) {
        Some(c) => c,
        None => client.query_one("SELECT MIN(time) FROM long_short WHERE coin = $1", &[&coin.name]).await?.get::<_, Option<i64>>(0).map_or(i64::MAX, |t| t - t.rem_euclid(DAY)),
    };
    let mut out: Vec<(i64, Vec<f64>)> = Vec::new();
    if from < closed {
        let kept = state.archive.read(&LONG_SHORT, &coin.name, from, to.min(closed), p.step);
        out = archive::buckets(&kept, p.step, 3, archive::Fold::Mean);
    }
    if to > closed {
        let rows = client
            .query(
                "SELECT (time / $4) * $4 AS b, AVG(binance), AVG(bybit), AVG(okx) FROM long_short
                 WHERE coin = $1 AND time >= $2 AND time < $3 GROUP BY b ORDER BY b",
                &[&coin.name, &from.max(closed), &to, &p.step],
            )
            .await?;
        out.extend(rows.iter().map(|r| (r.get::<_, i64>(0), (1..4).map(|i| r.get::<_, Option<f64>>(i).unwrap_or(f64::NAN)).collect())));
    }
    let col = |i: usize| out.iter().map(|r| finite(r.1[i])).collect::<Vec<_>>();
    Ok(Json(json!({
        "coin": coin.name,
        "step": p.step,
        "time": out.iter().map(|r| r.0).collect::<Vec<_>>(),
        "binance": col(0),
        "bybit": col(1),
        "okx": col(2),
    })))
}

/// JSON has no NaN: a missing reading is null.
fn finite(v: f64) -> Option<f64> {
    v.is_finite().then_some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    // Captured 2026-12-08.
    #[test]
    fn each_exchange_reads_as_the_share_long_oldest_first() {
        let b = v(r#"[{"symbol":"BTCUSDT","longAccount":"0.6691","longShortRatio":"2.0221","shortAccount":"0.3309","timestamp":1796740800000},{"symbol":"BTCUSDT","longAccount":"0.6715","longShortRatio":"2.0441","shortAccount":"0.3285","timestamp":1796741100000}]"#);
        let got = parse_binance(&b);
        assert_eq!(got.iter().map(|p| p.0).collect::<Vec<_>>(), [1796740800000, 1796741100000]);
        assert!((got[0].1 - 66.91).abs() < 1e-9);
        let y = v(r#"{"retCode":0,"result":{"list":[{"symbol":"BTCUSDT","buyRatio":"0.6917","sellRatio":"0.3083","timestamp":"1796741100000"},{"symbol":"BTCUSDT","buyRatio":"0.6928","sellRatio":"0.3072","timestamp":"1796740800000"}]}}"#);
        let got = parse_bybit(&y);
        assert_eq!(got[0].0, 1796740800000);
        assert!((got[0].1 - 69.28).abs() < 1e-9);
        let o = v(r#"{"code":"0","data":[["1796741100000","1.7812214019888963"],["1796740800000","3"]],"msg":""}"#);
        let got = parse_okx(&o);
        assert_eq!(got[0], (1796740800000, 75.0), "three longs to one short is 75% long");
        assert!(parse_bybit(&v(r#"{"retCode":10001,"retMsg":"params error: symbol not support","result":{}}"#)).is_empty());
        assert!(parse_okx(&v(r#"{"code":"51001","data":[],"msg":"Instrument ID doesn't exist."}"#)).is_empty());
    }
}
