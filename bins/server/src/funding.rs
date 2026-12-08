//! Aggregated funding: one coin's funding rate across its perpetuals, each
//! weighted by its open interest, in percent per eight hours.
//!
//! Every minute the server reads each venue's rate for the period now running
//! (the one it will settle next), puts it in eight hours' terms whatever the
//! venue's own period, and weighs it by the venue's open interest as the open
//! interest recorder last saw it. The month before recording began is filled an
//! hour at a time from the rates the venues settled, weighed by the open
//! interest recorded for that hour. The coins are the open interest recorder's.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::task::JoinSet;

use crate::api::{ApiError, ApiResult, AppState};
use crate::liquidations::now_ms;
use crate::open_interest::{self as oi, Coin, Http, OiVenue, BINANCE, BYBIT, DERIBIT, HYPERLIQUID, OKX};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const POLL: Duration = Duration::from_secs(60);
/// How far back a coin is filled from the venues' settled rates.
const BACKFILL_MS: i64 = 30 * DAY;
/// Open interest is backfilled first: its hours weigh the settled rates.
const BACKFILL_WAIT: Duration = Duration::from_secs(120);

/// The venues whose rates are weighed: the open interest venues that are
/// stablecoin-margined or Hyperliquid's and Deribit's dollar perpetuals.
pub const VENUES: [OiVenue; 5] = [OiVenue::BinanceUsdt, OiVenue::BybitUsdt, OiVenue::OkxUsdt, OiVenue::Deribit, OiVenue::Hyperliquid];

/// A rate for `hours` hours, as a fraction, in percent per eight hours.
pub fn per_eight_hours(rate: f64, hours: f64) -> Option<f64> {
    (rate.is_finite() && hours > 0.0).then(|| rate * 8.0 / hours * 100.0)
}

/// Numbers arrive as strings or numbers.
fn num(v: &Value) -> Option<f64> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_f64()).filter(|n: &f64| n.is_finite())
}

fn int(v: &Value) -> Option<i64> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_i64())
}

/// Binance's `premiumIndex`: the running period's rate. Its period is eight
/// hours unless `fundingInfo` lists the symbol with another.
pub fn parse_binance(v: &Value, hours: f64) -> Option<f64> {
    per_eight_hours(num(&v["lastFundingRate"])?, hours)
}

/// Binance's `fundingInfo`: the symbols whose period is not eight hours.
pub fn parse_binance_periods(v: &Value) -> HashMap<String, f64> {
    v.as_array().map(|rows| rows.iter().filter_map(|r| Some((r["symbol"].as_str()?.to_string(), num(&r["fundingIntervalHours"])?))).collect()).unwrap_or_default()
}

pub fn parse_bybit(v: &Value) -> Option<f64> {
    let t = &v["result"]["list"][0];
    per_eight_hours(num(&t["fundingRate"])?, num(&t["fundingIntervalHour"]).unwrap_or(8.0))
}

/// OKX names the running period's start and end.
pub fn parse_okx(v: &Value) -> Option<f64> {
    let d = &v["data"][0];
    let hours = match (int(&d["fundingTime"]), int(&d["prevFundingTime"])) {
        (Some(next), Some(prev)) if next > prev => (next - prev) as f64 / HOUR as f64,
        _ => 8.0,
    };
    per_eight_hours(num(&d["fundingRate"])?, hours)
}

/// Deribit gives it in eight hours' terms already.
pub fn parse_deribit(v: &Value) -> Option<f64> {
    per_eight_hours(num(&v["result"][0]["funding_8h"])?, 8.0)
}

/// Hyperliquid's `metaAndAssetCtxs`: hourly rates.
pub fn parse_hyperliquid(v: &Value, name: &str) -> Option<f64> {
    let universe = v[0]["universe"].as_array()?;
    let i = universe.iter().position(|u| u["name"] == name)?;
    per_eight_hours(num(&v[1][i]["funding"])?, 1.0)
}

/// The rates weighed by open interest, over the venues that have both. None
/// when none does.
pub fn weighted(rates: &[(&str, f64)], weights: &HashMap<String, f64>) -> Option<f64> {
    let (mut sum, mut total) = (0.0, 0.0);
    for (venue, rate) in rates {
        if let Some(w) = weights.get(*venue).filter(|w| **w > 0.0) {
            sum += rate * w;
            total += w;
        }
    }
    (total > 0.0).then(|| sum / total)
}

/// Settled rates, `(time it settled, rate per 8h in percent)`, oldest first.
/// Each one's period is the time since the one before; the first is taken to
/// run as long as the second.
pub fn settled(mut points: Vec<(i64, f64)>, hourly: bool) -> Vec<(i64, f64)> {
    points.sort_by_key(|p| p.0);
    points.dedup_by_key(|p| p.0);
    let gaps: Vec<i64> = points.windows(2).map(|w| w[1].0 - w[0].0).collect();
    points
        .iter()
        .enumerate()
        .filter_map(|(i, &(t, rate))| {
            let gap = if hourly { HOUR } else { i.checked_sub(1).map(|j| gaps[j]).or(gaps.first().copied()).unwrap_or(8 * HOUR) };
            // A period rounded to the hour: a settlement a few seconds late does not change it.
            let hours = ((gap as f64 / HOUR as f64).round()).max(1.0);
            Some((t, per_eight_hours(rate, hours)?))
        })
        .collect()
}

/// The rate running through the hour starting at `hour`: the next one to settle.
pub fn running_at(settled: &[(i64, f64)], hour: i64) -> Option<f64> {
    let i = settled.partition_point(|p| p.0 <= hour);
    settled.get(i).map(|p| p.1)
}

pub fn parse_binance_history(v: &Value) -> Vec<(i64, f64)> {
    v.as_array().map(|rows| rows.iter().filter_map(|r| Some((int(&r["fundingTime"])?, num(&r["fundingRate"])?))).collect()).unwrap_or_default()
}

pub fn parse_bybit_history(v: &Value) -> Vec<(i64, f64)> {
    v["result"]["list"].as_array().map(|rows| rows.iter().filter_map(|r| Some((int(&r["fundingRateTimestamp"])?, num(&r["fundingRate"])?))).collect()).unwrap_or_default()
}

pub fn parse_okx_history(v: &Value) -> Vec<(i64, f64)> {
    v["data"].as_array().map(|rows| rows.iter().filter_map(|r| Some((int(&r["fundingTime"])?, num(&r["realizedRate"]).or_else(|| num(&r["fundingRate"]))?))).collect()).unwrap_or_default()
}

/// Hyperliquid stamps each hour a few milliseconds past it.
pub fn parse_hyperliquid_history(v: &Value) -> Vec<(i64, f64)> {
    v.as_array().map(|rows| rows.iter().filter_map(|r| Some((int(&r["time"])? / HOUR * HOUR + HOUR, num(&r["fundingRate"])?))).collect()).unwrap_or_default()
}

/// One venue's current rate, per 8h in percent; Ok(None) where it does not list the coin.
async fn current(http: &Http, venue: OiVenue, coin: &Coin, hyperliquid: &Option<Value>, binance_periods: &HashMap<String, f64>) -> Result<Option<f64>, String> {
    let (name, bare) = (&coin.name, &coin.bare);
    Ok(match venue {
        OiVenue::BinanceUsdt => {
            let symbol = format!("{name}USDT");
            parse_binance(&http.get(&format!("{BINANCE}/fapi/v1/premiumIndex?symbol={symbol}")).await?, binance_periods.get(&symbol).copied().unwrap_or(8.0))
        }
        OiVenue::BybitUsdt => {
            let v = http.get(&format!("{BYBIT}/v5/market/tickers?category=linear&symbol={name}USDT")).await?;
            if v["retCode"] != 0 {
                return Ok(None);
            }
            parse_bybit(&v)
        }
        OiVenue::OkxUsdt => parse_okx(&http.get(&format!("{OKX}/api/v5/public/funding-rate?instId={bare}-USDT-SWAP")).await?),
        OiVenue::Deribit => {
            if coin.mult != 1.0 || !matches!(bare.as_str(), "BTC" | "ETH") {
                return Ok(None);
            }
            parse_deribit(&http.get(&format!("{DERIBIT}/api/v2/public/get_book_summary_by_instrument?instrument_name={bare}-PERPETUAL")).await?)
        }
        OiVenue::Hyperliquid => match (coin.hyperliquid(), hyperliquid) {
            (Some(n), Some(v)) => parse_hyperliquid(v, &n),
            _ => None,
        },
        _ => None,
    })
}

/// A venue's settled rates from `from` on, per 8h in percent, oldest first.
async fn history(http: &Http, venue: OiVenue, coin: &Coin, from: i64) -> Result<Vec<(i64, f64)>, String> {
    let (name, bare) = (&coin.name, &coin.bare);
    let mut out = Vec::new();
    match venue {
        OiVenue::BinanceUsdt => out = parse_binance_history(&http.get(&format!("{BINANCE}/fapi/v1/fundingRate?symbol={name}USDT&startTime={from}&limit=1000")).await?),
        OiVenue::BybitUsdt => {
            let mut end = now_ms();
            for _ in 0..8 {
                let page = parse_bybit_history(&http.get(&format!("{BYBIT}/v5/market/funding/history?category=linear&symbol={name}USDT&startTime={from}&endTime={end}&limit=200")).await?);
                let Some(oldest) = page.iter().map(|p| p.0).min() else { break };
                out.extend(page);
                if oldest <= from {
                    break;
                }
                end = oldest - 1;
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        }
        OiVenue::OkxUsdt => {
            let mut after: Option<i64> = None;
            for _ in 0..10 {
                let page_url = format!("{OKX}/api/v5/public/funding-rate-history?instId={bare}-USDT-SWAP&limit=100{}", after.map(|a| format!("&after={a}")).unwrap_or_default());
                let page = parse_okx_history(&http.get(&page_url).await?);
                let Some(oldest) = page.iter().map(|p| p.0).min() else { break };
                out.extend(page);
                if oldest <= from {
                    break;
                }
                after = Some(oldest);
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        }
        OiVenue::Hyperliquid => {
            let Some(hl) = coin.hyperliquid() else { return Ok(Vec::new()) };
            let mut start = from;
            for _ in 0..4 {
                let page = parse_hyperliquid_history(&http.post(HYPERLIQUID, &json!({ "type": "fundingHistory", "coin": hl, "startTime": start })).await?);
                let Some(newest) = page.iter().map(|p| p.0).max() else { break };
                let full = page.len() >= 500;
                out.extend(page);
                if !full {
                    break;
                }
                start = newest;
            }
        }
        _ => {}
    }
    Ok(settled(out.into_iter().filter(|p| p.0 >= from - DAY).collect(), venue == OiVenue::Hyperliquid))
}

pub struct Recorder {
    pool: deadpool_postgres::Pool,
    http: Http,
    oi: Arc<oi::Recorder>,
    /// Coins whose history has been filled since the server started.
    filled: Mutex<HashSet<String>>,
}

impl Recorder {
    pub fn start(pool: deadpool_postgres::Pool, oi: Arc<oi::Recorder>, doh: &Arc<crate::dns::Doh>) -> anyhow::Result<Arc<Self>> {
        let recorder = Arc::new(Self { pool, http: Http::new(doh)?, oi, filled: Mutex::new(HashSet::new()) });
        tokio::spawn(recorder.clone().poll());
        tokio::spawn(recorder.clone().trim());
        Ok(recorder)
    }

    /// The open interest recorder, which keeps the coins.
    pub fn open_interest(&self) -> &Arc<oi::Recorder> {
        &self.oi
    }

    async fn poll(self: Arc<Self>) {
        let mut every = tokio::time::interval(POLL);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            let now = now_ms();
            let hyperliquid = Arc::new(self.http.post(HYPERLIQUID, &json!({ "type": "metaAndAssetCtxs" })).await.ok());
            let periods = Arc::new(self.http.get(&format!("{BINANCE}/fapi/v1/fundingInfo")).await.map(|v| parse_binance_periods(&v)).unwrap_or_default());
            let mut rows: Vec<(String, f64)> = Vec::new();
            for name in self.oi.coins() {
                let Some(coin) = Coin::parse(&name) else { continue };
                let fresh = self.filled.lock().map(|mut f| f.insert(name.clone())).unwrap_or(false);
                if fresh {
                    tokio::spawn(self.clone().backfill(coin.clone()));
                }
                let mut reads = JoinSet::new();
                for venue in VENUES {
                    let (recorder, coin, hl, periods) = (self.clone(), coin.clone(), hyperliquid.clone(), periods.clone());
                    reads.spawn(async move { (venue, current(&recorder.http, venue, &coin, &hl, &periods).await) });
                }
                let mut rates: Vec<(&str, f64)> = Vec::new();
                while let Some(Ok((venue, read))) = reads.join_next().await {
                    if let Ok(Some(rate)) = read {
                        rates.push((venue.id(), rate));
                    }
                }
                let Ok(weights) = self.latest_oi(&name, now).await else { continue };
                if let Some(rate) = weighted(&rates, &weights) {
                    rows.push((name, rate));
                }
            }
            if let Err(e) = self.write(&rows, now - now.rem_euclid(MINUTE)).await {
                tracing::error!(error = %e, "writing funding");
            }
        }
    }

    /// Each venue's last open interest, as long as it is recent.
    async fn latest_oi(&self, coin: &str, now: i64) -> Result<HashMap<String, f64>, String> {
        let client = self.pool.get().await.map_err(|e| e.to_string())?;
        let rows = client
            .query("SELECT DISTINCT ON (venue) venue, oi FROM open_interest WHERE coin = $1 AND time >= $2 ORDER BY venue, time DESC", &[&coin, &(now - oi::STALE_MS)])
            .await
            .map_err(|e| e.to_string())?;
        Ok(rows.iter().map(|r| (r.get(0), r.get(1))).collect())
    }

    async fn write(&self, rows: &[(String, f64)], time: i64) -> Result<(), String> {
        if rows.is_empty() {
            return Ok(());
        }
        let client = self.pool.get().await.map_err(|e| e.to_string())?;
        let coins: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
        let rates: Vec<f64> = rows.iter().map(|r| r.1).collect();
        let times = vec![time; rows.len()];
        client
            .execute("INSERT INTO funding (coin, time, rate) SELECT * FROM UNNEST($1::text[], $2::int8[], $3::float8[]) ON CONFLICT (coin, time) DO UPDATE SET rate = EXCLUDED.rate", &[&coins, &times, &rates])
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// The hours before recording began, or missed since, from the settled rates.
    async fn backfill(self: Arc<Self>, coin: Coin) {
        tokio::time::sleep(BACKFILL_WAIT).await;
        let name = &coin.name;
        let now = now_ms();
        let from = now - BACKFILL_MS;
        let from = from - from.rem_euclid(HOUR);
        let recorded: Vec<i64> = match self.pool.get().await {
            Ok(client) => client.query("SELECT time FROM funding WHERE coin = $1 AND time >= $2 AND time % 3600000 = 0", &[name, &from]).await.map(|r| r.iter().map(|r| r.get(0)).collect()).unwrap_or_default(),
            Err(_) => return,
        };
        let hours: Vec<i64> = (0..).map(|i| from + i * HOUR).take_while(|h| *h < now - HOUR).filter(|h| !recorded.contains(h)).collect();
        if hours.is_empty() {
            return;
        }
        let mut rates: Vec<(&'static str, Vec<(i64, f64)>)> = Vec::new();
        for venue in VENUES {
            match history(&self.http, venue, &coin, from).await {
                Ok(points) if !points.is_empty() => rates.push((venue.id(), points)),
                Ok(_) => {}
                Err(e) => tracing::warn!(coin = %name, venue = venue.id(), error = %e, "funding backfill failed"),
            }
        }
        // Each venue's open interest an hour at a time, the last reading carried while recent.
        let weights: Vec<(String, i64, f64)> = match self.pool.get().await {
            Ok(client) => client
                .query(
                    "SELECT venue, (time / 3600000) * 3600000 AS h, (array_agg(oi ORDER BY time DESC))[1] FROM open_interest
                     WHERE coin = $1 AND time >= $2 GROUP BY venue, h ORDER BY h",
                    &[name, &(from - oi::STALE_MS)],
                )
                .await
                .map(|rows| rows.iter().map(|r| (r.get(0), r.get(1), r.get(2))).collect())
                .unwrap_or_default(),
            Err(_) => return,
        };
        let mut rows: Vec<(i64, f64)> = Vec::new();
        for hour in hours {
            let at: Vec<(&str, f64)> = rates.iter().filter_map(|(venue, points)| Some((*venue, running_at(points, hour)?))).collect();
            let mut w: HashMap<String, f64> = HashMap::new();
            for (venue, h, oi) in &weights {
                if *h <= hour && hour - h <= oi::STALE_MS {
                    w.insert(venue.clone(), *oi);
                }
            }
            if let Some(rate) = weighted(&at, &w) {
                rows.push((hour, rate));
            }
        }
        if rows.is_empty() {
            return;
        }
        let n = rows.len();
        let result = async {
            let client = self.pool.get().await.map_err(|e| e.to_string())?;
            let times: Vec<i64> = rows.iter().map(|r| r.0).collect();
            let values: Vec<f64> = rows.iter().map(|r| r.1).collect();
            let coins = vec![name.as_str(); n];
            client
                .execute("INSERT INTO funding (coin, time, rate) SELECT * FROM UNNEST($1::text[], $2::int8[], $3::float8[]) ON CONFLICT (coin, time) DO NOTHING", &[&coins, &times, &values])
                .await
                .map_err(|e| e.to_string())
        }
        .await;
        match result {
            Ok(_) => tracing::info!(coin = %name, hours = n, "funding backfilled"),
            Err(e) => tracing::warn!(coin = %name, error = %e, "funding backfill write failed"),
        }
    }

    async fn trim(self: Arc<Self>) {
        let mut every = tokio::time::interval(Duration::from_secs(3_600));
        loop {
            every.tick().await;
            if let Ok(client) = self.pool.get().await {
                let now = now_ms();
                let sql = "DELETE FROM funding WHERE (time < $1 AND time % 300000 <> 0) OR (time < $2 AND time % 3600000 <> 0) OR time < $3";
                if let Err(e) = client.execute(sql, &[&(now - oi::KEEP_MINUTES_MS), &(now - oi::KEEP_MS), &(now - oi::KEEP_HOURLY_MS)]).await {
                    tracing::error!(error = %e, "trimming funding");
                }
            }
        }
    }
}

#[derive(Deserialize)]
pub struct Params {
    coin: String,
    step: i64,
    from: i64,
    to: Option<i64>,
}

/// `GET /api/funding?coin=BTC&step=3600000&from=…`: the weighted rate in
/// percent per eight hours, as candles of `step` with each one's mean, oldest first.
pub async fn candles(State(state): State<AppState>, Query(p): Query<Params>) -> ApiResult<Json<Value>> {
    let recorder = state.funding.as_ref().ok_or_else(|| ApiError::not_found("funding is not being recorded on this server"))?;
    let coin = Coin::parse(&p.coin).ok_or_else(|| ApiError::bad_request("a coin is capital letters and digits, like BTC or 1000PEPE"))?;
    if !oi::STEPS.contains(&p.step) {
        return Err(ApiError::bad_request("step is one of 60000, 300000, 900000, 1800000, 3600000 or 86400000 ms"));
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
    // The database's rows, and before its first the files' (kept past its 400 days, and backfilled).
    let client = state.pool.get().await?;
    let begins: i64 = client.query_one("SELECT MIN(time) FROM funding WHERE coin = $1", &[&coin.name]).await?.get::<_, Option<i64>>(0).unwrap_or(i64::MAX);
    let begins = begins - begins.rem_euclid(p.step);
    let mut out: Vec<(i64, [f64; 5])> = Vec::new();
    if from < begins {
        let kept = state.archive.read(&crate::archive::FUNDING, &coin.name, from, to.min(begins), p.step);
        out = crate::archive::candles(&kept, 0, p.step);
    }
    if to > begins {
        let rows = client
            .query(
                "SELECT (time / $4) * $4 AS b, (array_agg(rate ORDER BY time))[1], MAX(rate), MIN(rate), (array_agg(rate ORDER BY time DESC))[1], AVG(rate)
                 FROM funding WHERE coin = $1 AND time >= $2 AND time < $3 GROUP BY b ORDER BY b",
                &[&coin.name, &from.max(begins), &to, &p.step],
            )
            .await?;
        out.extend(rows.iter().map(|r| (r.get::<_, i64>(0), [r.get(1), r.get(2), r.get(3), r.get(4), r.get(5)])));
    }
    let col = |i: usize| out.iter().map(|r| r.1[i]).collect::<Vec<_>>();
    Ok(Json(json!({
        "coin": coin.name,
        "step": p.step,
        "time": out.iter().map(|r| r.0).collect::<Vec<_>>(),
        "open": col(0),
        "high": col(1),
        "low": col(2),
        "close": col(3),
        "mean": col(4),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    // Captured 2026-12-08.
    #[test]
    fn current_rates_in_percent_per_eight_hours() {
        let b = v(r#"{"symbol":"BTCUSDT","markPrice":"47796.68","lastFundingRate":"0.00002971","nextFundingTime":1796745600000}"#);
        assert!((parse_binance(&b, 8.0).unwrap() - 0.002971).abs() < 1e-12);
        assert!((parse_binance(&b, 4.0).unwrap() - 0.005942).abs() < 1e-12, "a four-hour rate counts twice in eight hours");
        let periods = parse_binance_periods(&v(r#"[{"symbol":"GTCUSDT","fundingIntervalHours":4}]"#));
        assert_eq!(periods.get("GTCUSDT"), Some(&4.0));
        let y = v(r#"{"retCode":0,"result":{"list":[{"symbol":"BTCUSDT","fundingRate":"0.0001","fundingIntervalHour":"8"}]}}"#);
        assert!((parse_bybit(&y).unwrap() - 0.01).abs() < 1e-12);
        let o = v(r#"{"code":"0","data":[{"fundingRate":"0.0000059484909605","fundingTime":"1796745600000","prevFundingTime":"1796716800000"}]}"#);
        assert!((parse_okx(&o).unwrap() - 0.00059484909605).abs() < 1e-12);
        let d = v(r#"{"result":[{"instrument_name":"BTC-PERPETUAL","funding_8h":-1.097e-5}]}"#);
        assert!((parse_deribit(&d).unwrap() + 0.001097).abs() < 1e-12);
        let h = v(r#"[{"universe":[{"name":"BTC"}]},[{"funding":"0.0000125"}]]"#);
        assert!((parse_hyperliquid(&h, "BTC").unwrap() - 0.01).abs() < 1e-12, "hourly, eight of them");
    }

    #[test]
    fn rates_are_weighed_by_open_interest_where_there_is_some() {
        let w = HashMap::from([("a".to_string(), 3.0), ("b".to_string(), 1.0)]);
        assert_eq!(weighted(&[("a", 0.01), ("b", 0.05), ("c", 9.0)], &w), Some(0.02));
        assert_eq!(weighted(&[("c", 9.0)], &w), None);
    }

    #[test]
    fn settled_rates_take_their_period_and_run_until_they_settle() {
        let h = HOUR;
        // Settled every 8 hours, then every 4: the 4-hour one counts double.
        let s = settled(vec![(16 * h, 0.0002), (0, 0.0001), (8 * h, 0.0001), (20 * h, 0.0001)], false);
        assert_eq!(s.iter().map(|p| p.0).collect::<Vec<_>>(), vec![0, 8 * h, 16 * h, 20 * h]);
        assert!((s[3].1 - 0.02).abs() < 1e-12);
        assert!((s[0].1 - 0.01).abs() < 1e-12, "the first runs as long as the next gap");
        assert_eq!(running_at(&s, 9 * h), Some(s[2].1), "the hour after 8:00 pays what settles at 16:00");
        assert_eq!(running_at(&s, 20 * h), None, "past the last settled: the live reading's");
        let hl = parse_hyperliquid_history(&v(r#"[{"coin":"BTC","fundingRate":"0.0000125","time":1796702400046}]"#));
        assert_eq!(hl, vec![(1_796_706_000_000, 0.0000125)], "an hour's rate settles at its end");
        assert!((settled(hl, true)[0].1 - 0.01).abs() < 1e-12);
    }

    #[test]
    fn histories_parse() {
        assert_eq!(parse_binance_history(&v(r#"[{"symbol":"BTCUSDT","fundingTime":1796688000000,"fundingRate":"-0.00000416"}]"#)), vec![(1_796_688_000_000, -0.00000416)]);
        assert_eq!(parse_bybit_history(&v(r#"{"retCode":0,"result":{"list":[{"fundingRate":"-0.00000065","fundingRateTimestamp":"1796716800000"}]}}"#)), vec![(1_796_716_800_000, -0.00000065)]);
        assert_eq!(parse_okx_history(&v(r#"{"code":"0","data":[{"fundingRate":"0.1","fundingTime":"1796716800000","realizedRate":"-0.0000135"}]}"#)), vec![(1_796_716_800_000, -0.0000135)]);
    }
}
