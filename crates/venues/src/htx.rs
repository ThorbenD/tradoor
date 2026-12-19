//! HTX spot, named `btcusdt`, and USDT perpetuals, named `BTC-USDT`. Both are
//! `BTCUSDT` here.

use std::collections::HashMap;

use serde_json::Value;

use crate::catalog::{change, num, product, tick_decimals, unique, Product};
use crate::{shape, Venue, VenueError};

pub const SPOT_REST: &str = "https://api.huobi.pro";
pub const PERP_REST: &str = "https://api.hbdm.com";
/// Quotes a spot pair is listed under here.
const SPOT_QUOTES: [&str; 2] = ["usdt", "usdc"];

pub fn spot_symbols_url() -> String {
    format!("{SPOT_REST}/v2/settings/common/symbols")
}

pub fn spot_tickers_url() -> String {
    format!("{SPOT_REST}/market/tickers")
}

pub fn contracts_url() -> String {
    format!("{PERP_REST}/linear-swap-api/v1/swap_contract_info?business_type=swap")
}

pub fn perp_tickers_url() -> String {
    format!("{PERP_REST}/linear-swap-ex/market/detail/batch_merged?business_type=swap")
}

fn stats(body: Option<&str>, rows: &str, key: &str) -> Result<HashMap<String, Value>, VenueError> {
    let Some(body) = body else { return Ok(HashMap::new()) };
    let v: Value = serde_json::from_str(body)?;
    Ok(v[rows].as_array().map(|rows| rows.iter().filter_map(|r| Some((r[key].as_str()?.to_string(), r.clone()))).collect()).unwrap_or_default())
}

/// Online pairs in USDT or USDC. A ticker's `vol` is the quote's turnover and
/// its `open` the day's.
pub fn parse_spot(symbols: &str, tickers: Option<&str>) -> Result<Vec<Product>, VenueError> {
    let stats = stats(tickers, "data", "symbol")?;
    let symbols: Value = serde_json::from_str(symbols)?;
    let list = symbols["data"]
        .as_array()
        .ok_or_else(|| shape("htx symbols"))?
        .iter()
        .filter(|s| s["state"] == "online")
        .filter_map(|s| {
            let (native, base, quote) = (s["sc"].as_str()?, s["bc"].as_str()?, s["qc"].as_str()?);
            if !SPOT_QUOTES.contains(&quote) {
                return None;
            }
            let t = stats.get(native);
            let last = t.and_then(|t| num(t.get("close")));
            product(Venue::HtxSpot, &base.to_ascii_uppercase(), &quote.to_ascii_uppercase(), native, s["tpp"].as_u64().map(|d| d as u8), t.and_then(|t| num(t.get("vol"))), last, change(t.and_then(|t| num(t.get("open"))), last))
        })
        .collect();
    Ok(unique(list))
}

/// Swaps that are trading (`contract_status` 1).
pub fn parse_perps(contracts: &str, tickers: Option<&str>) -> Result<Vec<Product>, VenueError> {
    let stats = stats(tickers, "ticks", "contract_code")?;
    let contracts: Value = serde_json::from_str(contracts)?;
    let list = contracts["data"]
        .as_array()
        .ok_or_else(|| shape("htx contracts"))?
        .iter()
        .filter(|c| c["contract_status"] == 1 && c["contract_type"] == "swap")
        .filter_map(|c| {
            let code = c["contract_code"].as_str()?;
            let (base, quote) = code.split_once('-')?;
            let t = stats.get(code);
            let last = t.and_then(|t| num(t.get("close")));
            // The tick comes as a number; its plain spelling gives the decimals.
            let tick = c.get("price_tick").and_then(|t| num(Some(t))).map(|t| format!("{t}"));
            product(Venue::HtxPerp, base, quote, code, tick_decimals(tick.as_deref()), t.and_then(|t| num(t.get("trade_turnover"))), last, change(t.and_then(|t| num(t.get("open"))), last))
        })
        .collect();
    Ok(unique(list))
}


// ---------------------------------------------------------------- trades

pub use trades::TRADES;

/// Its public trade stream (see feed): addresses, frames, and the trade read from one.
mod trades {
    use serde_json::Value;

    use serde_json::json;

    use crate::feed::{millis, no_ping, num, Print, TradeFeed};
    use crate::Venue;

    /// Every frame gzipped, and a ping every few seconds that must be answered.
    pub const TRADES: TradeFeed = TradeFeed { urls, subscribe, ping: no_ping, reply, gzipped: true, most_symbols: usize::MAX, read };

    fn urls(venue: Venue) -> &'static [&'static str] {
        if venue == Venue::HtxPerp { &["wss://api.hbdm.com/linear-swap-ws"] } else { &["wss://api.huobi.pro/ws"] }
    }

    fn subscribe(_: Venue, symbols: &[String]) -> Vec<String> {
        symbols.iter().map(|s| format!("{{\"sub\":\"market.{s}.trade.detail\",\"id\":\"{s}\"}}")).collect()
    }

    /// HTX pings, and closes a socket that does not answer.
    fn reply(_: Venue, text: &str) -> Option<String> {
        if !text.starts_with("{\"ping\"") {
            return None;
        }
        let frame: Value = serde_json::from_str(text).ok()?;
        Some(json!({ "pong": frame.get("ping")? }).to_string())
    }

    fn read<'a>(_: Venue, frame: &'a Value, into: &mut Vec<Print<'a>>) {
        let Some(symbol) = frame["ch"].as_str().and_then(|c| c.strip_prefix("market.")).and_then(|c| c.strip_suffix(".trade.detail")) else { return };
        let Some(rows) = frame["tick"]["data"].as_array() else { return };
        for r in rows {
            let (Some(price), Some(qty)) = (num(&r["price"]), num(&r["amount"])) else { continue };
            into.push(Print { symbol, price, qty, buy: r["direction"] == "buy", at: millis(&r["ts"]) });
        }
    }
}

// ---------------------------------------------------------- liquidations

pub use liquidations::LIQUIDATIONS;

/// Its public liquidation stream (see feed). Gzipped frames on the notification socket.
mod liquidations {
    use serde_json::{json, Value};

    use crate::feed::{Hit, Lookup, LiquidationFeed, secs, number, int, value, hit, coin_of};

    pub const LIQUIDATIONS: LiquidationFeed = LiquidationFeed { reply, silence: secs(60), gzip: true, ..LiquidationFeed::new("htx-perp", "wss://api.hbdm.com/linear-swap-notification", subscribe, parse) };

    fn subscribe(tickers: &[String], _: &Lookup) -> Vec<String> {
        tickers.iter().map(|t| json!({ "op": "sub", "topic": format!("public.{}-USDT.liquidation_orders", coin_of(t)) }).to_string()).collect()
    }

    /// HTX pings with `{"op":"ping","ts":…}` and closes a socket that does not answer.
    fn reply(text: &str) -> Option<String> {
        let v: Value = serde_json::from_str(text).ok()?;
        (v["op"] == "ping").then(|| json!({ "op": "pong", "ts": v["ts"] }).to_string())
    }

    /// HTX's liquidation notification: `amount` in coins, a `sell` closes a long.
    pub fn parse(text: &str, _: &Lookup) -> Vec<Hit> {
        let v = value(text);
        let Some(coin) = v["topic"].as_str().and_then(|t| t.strip_prefix("public.")).and_then(|t| t.strip_suffix("-USDT.liquidation_orders")) else { return Vec::new() };
        v["data"].as_array().into_iter().flatten().filter_map(|d| hit("htx-perp", coin, int(&d["created_at"]), number(&d["price"]), number(&d["amount"]), d["direction"] == "sell")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Captured 2026-11-05, trimmed.
    #[test]
    fn spot_is_named_in_lower_case() {
        let symbols = r#"{"status":"ok","data":[
            {"sc":"btcusdt","bc":"btc","qc":"usdt","state":"online","tpp":2},
            {"sc":"ethbtc","bc":"eth","qc":"btc","state":"online","tpp":6},
            {"sc":"oldusdt","bc":"old","qc":"usdt","state":"offline","tpp":4}]}"#;
        let tickers = r#"{"data":[{"symbol":"btcusdt","open":78000.0,"close":80253.17,"vol":203732585.05}]}"#;
        let p = parse_spot(symbols, Some(tickers)).unwrap();
        assert_eq!(p.iter().map(|p| p.market.as_str()).collect::<Vec<_>>(), ["htx-spot:BTCUSDT"]);
        assert_eq!((p[0].base.as_str(), p[0].native.as_deref(), p[0].price_decimals, p[0].quote_volume_24h), ("BTC", Some("btcusdt"), Some(2), Some(203732585.05)));
        assert!((p[0].change_pct.unwrap() - 2.8886).abs() < 0.001);
    }

    #[test]
    fn perps_keep_the_swaps_that_trade() {
        let contracts = r#"{"status":"ok","data":[
            {"symbol":"BTC","contract_code":"BTC-USDT","price_tick":0.100000000000000000,"contract_status":1,"contract_type":"swap"},
            {"symbol":"GONE","contract_code":"GONE-USDT","price_tick":0.1,"contract_status":5,"contract_type":"swap"}]}"#;
        let tickers = r#"{"status":"ok","ticks":[{"contract_code":"BTC-USDT","open":"80000","close":"80800","trade_turnover":"661726768.13"}]}"#;
        let p = parse_perps(contracts, Some(tickers)).unwrap();
        assert_eq!(p.iter().map(|p| p.market.as_str()).collect::<Vec<_>>(), ["htx-perp:BTCUSDT"]);
        assert_eq!((p[0].native.as_deref(), p[0].price_decimals, p[0].quote_volume_24h, p[0].change_pct), (Some("BTC-USDT"), Some(1), Some(661726768.13), Some(1.0)));
    }
}


// ---------------------------------------------------------------- candles

/// Bars one candle request returns at most.
pub const MAX_CANDLES: u32 = 2000;
/// The earliest time a perpetual's candle window may reach: 2018-01-01.
const FIRST: i64 = 1_514_764_800_000;

/// A perpetual's bars (`BTC-USDT`) opening in `[from, to]`. Its days open at
/// midnight in Beijing, off tradoor's UTC days: those are rolled up instead.
pub fn klines_url(contract: &str, interval: tradoor_core::Interval, from: i64, to: i64) -> Option<String> {
    use tradoor_core::Interval as I;
    let period = match interval {
        I::M1 => "1min",
        I::M5 => "5min",
        I::M15 => "15min",
        I::M30 => "30min",
        I::H1 => "60min",
        I::H4 => "4hour",
        _ => return None,
    };
    // A window reaching before 2018 is refused outright, though nothing traded then.
    let (from, to) = (from.max(FIRST), to.max(FIRST));
    Some(format!("https://api.hbdm.com/linear-swap-ex/market/history/kline?contract_code={contract}&period={period}&from={}&to={}", from.div_euclid(1000), to.div_euclid(1000)))
}

/// A spot market's (`btcusdt`) latest 2,000 bars: HTX spot serves no older
/// ones and takes no window, so every page is its latest.
pub fn spot_klines_url(symbol: &str, interval: tradoor_core::Interval) -> Option<String> {
    use tradoor_core::Interval as I;
    let period = match interval {
        I::M1 => "1min",
        I::M5 => "5min",
        I::M15 => "15min",
        I::M30 => "30min",
        I::H1 => "60min",
        I::H4 => "4hour",
        _ => return None,
    };
    Some(format!("https://api.huobi.pro/market/history/kline?symbol={symbol}&period={period}&size={MAX_CANDLES}"))
}

/// `{status, data: [{id s, open, close, high, low, amount (coins), vol}]}`, spot and perpetuals alike.
pub fn parse_klines(body: &str) -> Result<Vec<crate::OwnedKline>, VenueError> {
    use crate::kline::{bar, coins, int, read_rows, refused};
    let v: Value = serde_json::from_str(body)?;
    if v["status"].as_str() != Some("ok") {
        return Err(refused(v["err-msg"].as_str().unwrap_or("HTX refused the candle request")));
    }
    read_rows(v["data"].as_array(), "htx candles", |k| bar(int(&k["id"])? * 1000, &k["open"], &k["high"], &k["low"], &k["close"], coins(&k["amount"])))
}
