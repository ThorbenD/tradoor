//! A one-time import of the history from before the recording began, from a
//! public aggregator's API (a free key, 40 calls a minute): daily for as far as
//! it goes, hourly for its last 2000 hours. Two steps:
//!
//! 1. `import-history fetch --coins BTC,ETH --out DIR` with the key in
//!    `TRADOOR_HISTORY_KEY`: writes the history as metric files under DIR, and
//!    prints how it compares with what the live server recorded where both have it.
//! 2. `import-history merge DIR` on the server: adds those files under what the
//!    server keeps, never over a recorded row.

use tradoor_limits::Limited;
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context};
use serde_json::Value;
use tradoor_codec::Series;

use crate::archive::{Archive, Kind, DAY, FUNDING, HOUR, LIQUIDATIONS, LONG_SHORT, OPEN_INTEREST};
use crate::open_interest::{Coin, OiVenue};

const API: &str = "https://api.coinalyze.net/v1";
/// The live server, to compare the import with what it recorded.
const LIVE: &str = "https://tradoorterminal.com/api";
/// Daily history from here; the API answers from wherever it begins.
const EPOCH_S: i64 = 1_451_606_400; // 2016-01-01
const HOURS_KEPT: i64 = 2000;

struct Client {
    http: reqwest::Client,
    key: String,
    calls: Vec<Instant>,
}

impl Client {
    /// One request costing `cost` calls, kept under 38 a minute.
    async fn get(&mut self, path: &str, cost: usize) -> anyhow::Result<Value> {
        loop {
            let now = Instant::now();
            self.calls.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
            if self.calls.len() + cost <= 38 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        for _ in 0..5 {
            let now = Instant::now();
            self.calls.extend(std::iter::repeat_n(now, cost));
            let resp = self.http.get(format!("{API}{path}")).header("api_key", &self.key).send_limited().await?;
            let status = resp.status();
            if status.as_u16() == 429 {
                let wait = resp.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse::<u64>().ok()).unwrap_or(10);
                tokio::time::sleep(Duration::from_secs(wait + 1)).await;
                continue;
            }
            let body = resp.text().await?;
            if !status.is_success() {
                bail!("{status} from {path}: {}", body.chars().take(200).collect::<String>());
            }
            return Ok(serde_json::from_str(&body)?);
        }
        bail!("still limited after five tries: {path}")
    }

    /// Every symbol's history, `(symbol, points)`, twenty symbols a request.
    async fn history(&mut self, what: &str, symbols: &[String], interval: &str, from: i64, to: i64, usd: bool) -> anyhow::Result<HashMap<String, Vec<Value>>> {
        let mut out = HashMap::new();
        for chunk in symbols.chunks(20) {
            let usd = if usd { "&convert_to_usd=true" } else { "" };
            let v = self.get(&format!("/{what}?symbols={}&interval={interval}&from={from}&to={to}{usd}", chunk.join(",")), chunk.len()).await?;
            for item in v.as_array().into_iter().flatten() {
                if let (Some(s), Some(h)) = (item["symbol"].as_str(), item["history"].as_array()) {
                    out.insert(s.to_string(), h.clone());
                }
            }
        }
        Ok(out)
    }
}

#[derive(Clone, Debug)]
pub struct Market {
    pub symbol: String,
    pub exchange: String,
    pub on_exchange: String,
    pub base: String,
    pub perpetual: bool,
    pub long_short: bool,
    pub ohlcv: bool,
}

/// The markets the API lists, each with its exchange's name.
pub fn parse_markets(markets: &Value, exchanges: &Value) -> Vec<Market> {
    let names: HashMap<&str, &str> = exchanges.as_array().into_iter().flatten().filter_map(|e| Some((e["code"].as_str()?, e["name"].as_str()?))).collect();
    markets
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let code = m["exchange"].as_str()?;
            Some(Market {
                symbol: m["symbol"].as_str()?.to_string(),
                exchange: names.get(code).copied().unwrap_or(code).to_lowercase(),
                on_exchange: m["symbol_on_exchange"].as_str()?.to_string(),
                base: m["base_asset"].as_str()?.to_uppercase(),
                perpetual: m["is_perpetual"].as_bool().unwrap_or(false),
                long_short: m["has_long_short_ratio_data"].as_bool().unwrap_or(false),
                ohlcv: m["has_ohlcv_data"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}

/// Our venue's market there: its exchange's name holds one of `names`, and the symbol is the exchange's own.
pub fn venue_market<'a>(markets: &'a [Market], venue: OiVenue, coin: &Coin) -> Option<&'a Market> {
    let (name, bare) = (coin.name.as_str(), coin.bare.as_str());
    let kraken = if bare == "BTC" { "XBT" } else { bare };
    let (names, symbols): (&[&str], Vec<String>) = match venue {
        OiVenue::BinanceUsdt => (&["binance"], vec![format!("{name}USDT")]),
        OiVenue::BinanceUsdc => (&["binance"], vec![format!("{name}USDC")]),
        OiVenue::BinanceUsd => (&["binance"], vec![format!("{bare}USD_PERP")]),
        OiVenue::BybitUsdt => (&["bybit"], vec![format!("{name}USDT")]),
        OiVenue::BybitUsdc => (&["bybit"], vec![format!("{name}PERP")]),
        OiVenue::BybitUsd => (&["bybit"], vec![format!("{bare}USD")]),
        OiVenue::OkxUsdt => (&["okx", "okex"], vec![format!("{bare}-USDT-SWAP")]),
        OiVenue::OkxUsd => (&["okx", "okex"], vec![format!("{bare}-USD-SWAP")]),
        OiVenue::Deribit => (&["deribit"], vec![format!("{bare}-PERPETUAL")]),
        OiVenue::Hyperliquid => (&["hyperliquid"], vec![name.to_string(), format!("{name}-USD"), format!("{name}USD")]),
        OiVenue::BlofinUsdt => (&["blofin"], vec![format!("{bare}-USDT")]),
        OiVenue::BitfinexUsdt => (&["bitfinex"], vec![format!("t{bare}F0:USTF0"), format!("{bare}F0:USTF0")]),
        OiVenue::KrakenUsd => (&["kraken"], vec![format!("PF_{kraken}USD"), format!("pf_{}usd", kraken.to_lowercase())]),
        OiVenue::HtxUsdt => (&["huobi", "htx"], vec![format!("{bare}-USDT")]),
        OiVenue::HtxUsd => (&["huobi", "htx"], vec![format!("{bare}-USD")]),
    };
    markets.iter().find(|m| m.perpetual && names.iter().any(|n| m.exchange.contains(n)) && symbols.iter().any(|s| m.on_exchange.eq_ignore_ascii_case(s)))
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.parse().ok()).filter(|n: &f64| n.is_finite())
}

/// `(time ms, field)` of each point.
fn points(history: &[Value], field: &str) -> Vec<(i64, f64)> {
    history.iter().filter_map(|p| Some((p["t"].as_i64()? * 1000, num(&p[field])?))).collect()
}

/// The exchanges whose liquidations the server follows (liquidations.rs VENUES).
const FOLLOWED: [&str; 11] = ["binance", "bybit", "okx", "bitget", "gate", "huobi", "bitfinex", "lighter", "aster", "deribit", "kraken"];

/// Binance's USDT perpetual closes at `step` (a day or an hour) from `from`, time to close.
async fn binance_closes(http: &reqwest::Client, name: &str, step: i64, from: i64) -> Vec<(i64, f64)> {
    let interval = if step == DAY { "1d" } else { "1h" };
    let mut out = Vec::new();
    let mut start = from;
    for _ in 0..20 {
        let url = format!("https://fapi.binance.com/fapi/v1/klines?symbol={name}USDT&interval={interval}&limit=1500&startTime={start}");
        let Ok(resp) = http.get(&url).send_limited().await else { break };
        let Ok(text) = resp.text().await else { break };
        let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(&text) else { break };
        let page: Vec<(i64, f64)> = rows.iter().filter_map(|r| Some((r[0].as_i64()?, num(&r[4])?))).collect();
        let Some(&(last, _)) = page.last() else { break };
        out.extend(page);
        if rows.len() < 1500 {
            break;
        }
        start = last + step;
    }
    out
}

/// The funding venues, as the server weighs them (funding.rs).
const FUNDING_VENUES: [OiVenue; 5] = [OiVenue::BinanceUsdt, OiVenue::BybitUsdt, OiVenue::OkxUsdt, OiVenue::Deribit, OiVenue::Hyperliquid];

pub async fn fetch(coins: &[String], out: &Path) -> anyhow::Result<()> {
    let key = std::env::var("TRADOOR_HISTORY_KEY").context("put the API key in TRADOOR_HISTORY_KEY")?;
    let mut api = Client { http: reqwest::Client::builder().timeout(Duration::from_secs(60)).build()?, key, calls: Vec::new() };
    let exchanges = api.get("/exchanges", 1).await?;
    let all = api.get("/future-markets", 1).await?;
    let markets = parse_markets(&all, &exchanges);
    println!("{} markets on {} exchanges", markets.len(), exchanges.as_array().map_or(0, |e| e.len()));
    let staging = Archive::new(out);
    let live = reqwest::Client::builder().timeout(Duration::from_secs(30)).build()?;
    let now_s = crate::liquidations::now_ms() / 1000;
    for name in coins {
        let coin = Coin::parse(name).ok_or_else(|| anyhow!("{name} is no coin"))?;
        let mine: Vec<&Market> = markets.iter().filter(|m| m.perpetual && m.base == coin.bare).collect();
        println!("\n== {name}: {} perpetuals", mine.len());
        let venues: Vec<(OiVenue, &Market)> = OiVenue::ALL.iter().filter_map(|&v| venue_market(&markets, v, &coin).map(|m| (v, m))).collect();
        let missing: Vec<&str> = OiVenue::ALL.iter().filter(|v| !venues.iter().any(|(w, _)| w == *v)).map(|v| v.id()).collect();
        println!("venues found: {}", venues.iter().map(|(v, m)| format!("{}={}", v.id(), m.symbol)).collect::<Vec<_>>().join(" "));
        if !missing.is_empty() {
            println!("venues not found: {}", missing.join(" "));
        }
        let Some(priced) = venues.iter().find(|(v, m)| *v == OiVenue::BinanceUsdt && m.ohlcv).or_else(|| venues.iter().find(|(_, m)| m.ohlcv)).map(|(_, m)| m.symbol.clone()) else {
            println!("no market with prices: skipped");
            continue;
        };
        // Daily first: the hours' days are then added under it, never over.
        for (interval, step, from) in [("daily", DAY, EPOCH_S), ("1hour", HOUR, now_s - HOURS_KEPT * 3600)] {
            let mut price: HashMap<i64, f64> = points(api.history("ohlcv-history", std::slice::from_ref(&priced), interval, from, now_s, false).await?.get(&priced).map_or(&[][..], |h| h), "c").into_iter().collect();
            // Where the API's prices stop, Binance's own candles reach further back.
            for (t, c) in binance_closes(&live, &coin.name, step, from * 1000).await {
                price.entry(t).or_insert(c);
            }
            let coins_at = |t: i64, usd: f64| price.get(&t).filter(|p| **p > 0.0).map(|p| usd / p);

            // Open interest: each venue in coins, Bybit's two sides as one, as the server counts it.
            let symbols: Vec<String> = venues.iter().map(|(_, m)| m.symbol.clone()).collect();
            let oi = api.history("open-interest-history", &symbols, interval, from, now_s, true).await?;
            let mut rows: HashMap<i64, Vec<f64>> = HashMap::new();
            let mut oi_usd: HashMap<(usize, i64), f64> = HashMap::new();
            for (venue, market) in &venues {
                let Some(col) = OiVenue::ALL.iter().position(|v| v == venue) else { continue };
                let half = if matches!(venue, OiVenue::BybitUsdt | OiVenue::BybitUsdc | OiVenue::BybitUsd) { 0.5 } else { 1.0 };
                for (t, usd) in points(oi.get(&market.symbol).map_or(&[][..], |h| h), "c") {
                    oi_usd.insert((col, t), usd * half);
                    if let Some(c) = coins_at(t, usd * half) {
                        rows.entry(t).or_insert_with(|| vec![f64::NAN; OPEN_INTEREST.scales.len()])[col] = c;
                    }
                }
            }
            keep(&staging, &OPEN_INTEREST, name, step, rows)?;

            // Funding: the server's five venues weighted by their open interest; Hyperliquid's hourly rate made eight hours'.
            let fv: Vec<(usize, &Market, f64)> = FUNDING_VENUES
                .iter()
                .filter_map(|v| {
                    let col = OiVenue::ALL.iter().position(|w| w == v)?;
                    venues.iter().find(|(w, _)| w == v).map(|(_, m)| (col, *m, if *v == OiVenue::Hyperliquid { 8.0 } else { 1.0 }))
                })
                .collect();
            let symbols: Vec<String> = fv.iter().map(|(_, m, _)| m.symbol.clone()).collect();
            let fr = api.history("funding-rate-history", &symbols, interval, from, now_s, false).await?;
            let mut sums: HashMap<i64, (f64, f64)> = HashMap::new();
            for (col, market, scale) in &fv {
                for (t, rate) in points(fr.get(&market.symbol).map_or(&[][..], |h| h), "c") {
                    if let Some(w) = oi_usd.get(&(*col, t)).filter(|w| **w > 0.0) {
                        let s = sums.entry(t).or_default();
                        s.0 += rate * scale * w;
                        s.1 += w;
                    }
                }
            }
            keep(&staging, &FUNDING, name, step, sums.into_iter().map(|(t, (r, w))| (t, vec![r / w])).collect())?;

            // Liquidations: the coin's perpetuals on the exchanges the server follows (liquidations.rs),
            // in dollars, and in coins at the price, so the history runs on into the recording alike.
            let symbols: Vec<String> = mine.iter().filter(|m| FOLLOWED.iter().any(|f| m.exchange.contains(f))).map(|m| m.symbol.clone()).collect();
            let lq = api.history("liquidation-history", &symbols, interval, from, now_s, true).await?;
            let mut rows: HashMap<i64, Vec<f64>> = HashMap::new();
            for history in lq.values() {
                for p in history {
                    let (Some(t), Some(l), Some(s)) = (p["t"].as_i64(), num(&p["l"]), num(&p["s"])) else { continue };
                    let r = rows.entry(t * 1000).or_insert_with(|| vec![0.0; 4]);
                    r[2] += l;
                    r[3] += s;
                }
            }
            for (t, r) in rows.iter_mut() {
                r[0] = coins_at(*t, r[2]).unwrap_or(f64::NAN);
                r[1] = coins_at(*t, r[3]).unwrap_or(f64::NAN);
            }
            keep(&staging, &LIQUIDATIONS, name, step, rows)?;

            // Long/short: the share long on Binance, Bybit and OKX's stablecoin perpetuals.
            let ls: Vec<(usize, &Market)> = [OiVenue::BinanceUsdt, OiVenue::BybitUsdt, OiVenue::OkxUsdt].iter().enumerate().filter_map(|(c, v)| venues.iter().find(|(w, m)| w == v && m.long_short).map(|(_, m)| (c, *m))).collect();
            let symbols: Vec<String> = ls.iter().map(|(_, m)| m.symbol.clone()).collect();
            let got = api.history("long-short-ratio-history", &symbols, interval, from, now_s, false).await?;
            let mut rows: HashMap<i64, Vec<f64>> = HashMap::new();
            for (c, market) in &ls {
                for (t, long) in points(got.get(&market.symbol).map_or(&[][..], |h| h), "l") {
                    rows.entry(t).or_insert_with(|| vec![f64::NAN; 3])[*c] = long;
                }
            }
            keep(&staging, &LONG_SHORT, name, step, rows)?;
            println!("{interval}: done");
        }
        compare(&live, &staging, name).await;
    }
    println!("\nWritten under {}. Next, on the server: import-history merge with that folder.", out.display());
    Ok(())
}

fn keep(staging: &Archive, kind: &Kind, coin: &str, step: i64, rows: HashMap<i64, Vec<f64>>) -> anyhow::Result<()> {
    let mut times: Vec<i64> = rows.keys().copied().filter(|t| t % step == 0).collect();
    times.sort_unstable();
    let mut s = Series::empty(step, kind.scales);
    for t in times {
        s.push(t, &rows[&t]);
    }
    if let (Some(a), Some(b)) = (s.time.first(), s.time.last()) {
        println!("  {} {}: {} rows, {} to {}", kind.name, crate::archive::step_name(step), s.len(), day(*a), day(*b));
    }
    staging.add(kind, coin, step, &s)
}

fn day(ms: i64) -> String {
    crate::archive::period(crate::archive::MINUTE, ms).0
}

/// The import beside what the live server recorded over the last days: the
/// median of import / recorded, per kind, which should be near 1.
async fn compare(live: &reqwest::Client, staging: &Archive, coin: &str) {
    let to = crate::liquidations::now_ms();
    let from = to - 10 * DAY;
    let from = from - from.rem_euclid(HOUR);
    let mut lines = Vec::new();
    let read = |kind: &Kind| staging.read(kind, coin, from, to, HOUR);
    let get = |path: String| {
        let live = live.clone();
        async move { serde_json::from_str::<Value>(&live.get(format!("{LIVE}{path}")).send_limited().await.ok()?.text().await.ok()?).ok() }
    };
    let ratio = |mine: Vec<(i64, f64)>, theirs: Vec<(i64, f64)>| -> String {
        let at: HashMap<i64, f64> = theirs.into_iter().collect();
        let mut r: Vec<f64> = mine.iter().filter_map(|(t, v)| at.get(t).filter(|x| x.abs() > 1e-12).map(|x| v / x)).filter(|r| r.is_finite()).collect();
        if r.is_empty() {
            return "no overlap".into();
        }
        r.sort_by(|a, b| a.total_cmp(b));
        format!("median {:.3} over {} hours", r[r.len() / 2], r.len())
    };
    let col = |v: &Value, k: &str| -> Vec<(i64, f64)> { v["time"].as_array().into_iter().flatten().zip(v[k].as_array().into_iter().flatten()).filter_map(|(t, x)| Some((t.as_i64()?, x.as_f64()?))).collect() };

    for venue in OiVenue::ALL {
        let c = OiVenue::ALL.iter().position(|v| *v == venue).unwrap_or(0);
        let mine: Vec<(i64, f64)> = read(&OPEN_INTEREST).iter().filter(|r| r.1 == HOUR).filter_map(|r| r.2[c].is_finite().then_some((r.0, r.2[c]))).collect();
        if mine.is_empty() {
            continue;
        }
        if let Some(v) = get(format!("/open-interest?coin={coin}&step={HOUR}&from={from}&venues={}", venue.id())).await {
            lines.push(format!("open interest {}: {}", venue.id(), ratio(mine, col(&v, "close"))));
        }
    }
    let funding: Vec<(i64, f64)> = read(&FUNDING).iter().filter(|r| r.1 == HOUR).map(|r| (r.0, r.2[0])).collect();
    if let Some(v) = get(format!("/funding?coin={coin}&step={HOUR}&from={from}")).await {
        lines.push(format!("funding: {}", ratio(funding, col(&v, "mean"))));
    }
    let liq: Vec<(i64, f64)> = read(&LIQUIDATIONS).iter().filter(|r| r.1 == HOUR).map(|r| (r.0, r.2[2] + r.2[3])).collect();
    if let Some(v) = get(format!("/liquidation-history?coin={coin}&step={HOUR}&from={from}")).await {
        let theirs: Vec<(i64, f64)> = col(&v, "longUsd").into_iter().zip(col(&v, "shortUsd")).map(|((t, l), (_, s))| (t, l + s)).collect();
        lines.push(format!("liquidations usd: {}", ratio(liq, theirs)));
    }
    for (c, ex) in ["binance", "bybit", "okx"].iter().enumerate() {
        let mine: Vec<(i64, f64)> = read(&LONG_SHORT).iter().filter(|r| r.1 == HOUR).filter_map(|r| r.2[c].is_finite().then_some((r.0, r.2[c]))).collect();
        if let Some(v) = get(format!("/long-short?coin={coin}&step={HOUR}&from={from}")).await {
            lines.push(format!("long/short {ex}: {}", ratio(mine, col(&v, ex))));
        }
    }
    println!("compared with the live server, last 10 days:");
    for l in lines {
        println!("  {l}");
    }
}

/// The fetched files added under what this server keeps, never over a kept row.
pub fn merge(from: &Path, data_dir: &Path) -> anyhow::Result<()> {
    let staging = from.join("metrics");
    let archive = Archive::new(data_dir);
    let mut files = 0;
    for kind in [&LIQUIDATIONS, &LONG_SHORT, &FUNDING, &OPEN_INTEREST] {
        let Ok(coins) = std::fs::read_dir(staging.join(kind.name)) else { continue };
        for coin in coins.flatten() {
            let Some(name) = coin.file_name().to_str().map(str::to_string) else { continue };
            if !coin.path().is_dir() {
                continue;
            }
            for step in Archive::levels(kind) {
                let Ok(entries) = std::fs::read_dir(coin.path().join(crate::archive::step_name(step))) else { continue };
                for e in entries.flatten() {
                    let bytes = std::fs::read(e.path())?;
                    let rows = Series::decode_gz(&bytes).map_err(|err| anyhow!("{}: {err}", e.path().display()))?;
                    if rows.step != step || rows.scales != kind.scales {
                        bail!("{}: not a {} file at {}", e.path().display(), kind.name, crate::archive::step_name(step));
                    }
                    archive.put(kind, &name, step, &rows, false)?;
                    files += 1;
                }
            }
        }
    }
    println!("{files} files added under {}", data_dir.join("metrics").display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_venues_are_found_among_the_listed_markets() {
        let exchanges: Value = serde_json::json!([{"name": "Binance", "code": "A"}, {"name": "Bybit", "code": "6"}, {"name": "OKX", "code": "3"}, {"name": "Huobi", "code": "4"}, {"name": "Kraken", "code": "K"}]);
        let markets: Value = serde_json::json!([
            {"symbol": "BTCUSDT_PERP.A", "exchange": "A", "symbol_on_exchange": "BTCUSDT", "base_asset": "BTC", "is_perpetual": true, "has_long_short_ratio_data": true, "has_ohlcv_data": true},
            {"symbol": "BTCUSD_PERP.A", "exchange": "A", "symbol_on_exchange": "BTCUSD_PERP", "base_asset": "BTC", "is_perpetual": true},
            {"symbol": "BTCUSDT.6", "exchange": "6", "symbol_on_exchange": "BTCUSDT", "base_asset": "BTC", "is_perpetual": true},
            {"symbol": "BTC-USDT-SWAP.3", "exchange": "3", "symbol_on_exchange": "BTC-USDT-SWAP", "base_asset": "BTC", "is_perpetual": true},
            {"symbol": "BTC-USDT.4", "exchange": "4", "symbol_on_exchange": "BTC-USDT", "base_asset": "BTC", "is_perpetual": true},
            {"symbol": "PF_XBTUSD.K", "exchange": "K", "symbol_on_exchange": "PF_XBTUSD", "base_asset": "BTC", "is_perpetual": true},
            {"symbol": "BTCUSDT_250926.A", "exchange": "A", "symbol_on_exchange": "BTCUSDT_250926", "base_asset": "BTC", "is_perpetual": false}
        ]);
        let list = parse_markets(&markets, &exchanges);
        let btc = Coin::parse("BTC").unwrap();
        let found = |v| venue_market(&list, v, &btc).map(|m| m.symbol.as_str());
        assert_eq!(found(OiVenue::BinanceUsdt), Some("BTCUSDT_PERP.A"));
        assert_eq!(found(OiVenue::BinanceUsd), Some("BTCUSD_PERP.A"));
        assert_eq!(found(OiVenue::BybitUsdt), Some("BTCUSDT.6"));
        assert_eq!(found(OiVenue::OkxUsdt), Some("BTC-USDT-SWAP.3"));
        assert_eq!(found(OiVenue::HtxUsdt), Some("BTC-USDT.4"));
        assert_eq!(found(OiVenue::KrakenUsd), Some("PF_XBTUSD.K"));
        assert_eq!(found(OiVenue::Deribit), None);
        assert_eq!(points(&[serde_json::json!({"t": 1796688000, "c": 1.5})], "c"), [(1_796_688_000_000, 1.5)]);
    }

    #[test]
    fn merging_adds_under_what_is_kept() {
        let base = std::env::temp_dir().join(format!("tradoor-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (staging, data) = (base.join("staging"), base.join("data"));
        let mut fetched = Series::empty(DAY, FUNDING.scales);
        fetched.push(10 * DAY, &[0.5]);
        fetched.push(11 * DAY, &[0.5]);
        Archive::new(&staging).add(&FUNDING, "BTC", DAY, &fetched).unwrap();
        let mut kept = Series::empty(DAY, FUNDING.scales);
        kept.push(11 * DAY, &[0.25]);
        Archive::new(&data).put(&FUNDING, "BTC", DAY, &kept, true).unwrap();
        merge(&staging, &data).unwrap();
        let read = Archive::new(&data).read(&FUNDING, "BTC", 0, 20 * DAY, DAY);
        assert_eq!(read.iter().map(|r| (r.0, r.2[0])).collect::<Vec<_>>(), [(10 * DAY, 0.5), (11 * DAY, 0.25)]);
        let _ = std::fs::remove_dir_all(&base);
    }
}
