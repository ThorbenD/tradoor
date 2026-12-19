//! Crypto.com Exchange: spot (`BTC_USDT`) and perpetuals (`BTCUSD-PERP`,
//! sized in coins), one instrument list and one ticker table for both. Its
//! REST answers a page; its socket sends every trade with the taker's side.

use std::collections::HashMap;

use serde_json::Value;

use crate::catalog::{num, product, tick_decimals, unique, Product};
use crate::{shape, Venue, VenueError};

pub const REST: &str = "https://api.crypto.com/exchange/v1";

pub fn instruments_url() -> String {
    format!("{REST}/public/get-instruments")
}

pub fn tickers_url() -> String {
    format!("{REST}/public/get-tickers")
}

fn rows(body: &str) -> Result<Vec<Value>, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    if v["code"] != 0 {
        return Err(VenueError::Api { code: v["code"].as_i64().unwrap_or(-1), message: v["message"].as_str().unwrap_or_default().to_string() });
    }
    v["result"]["data"].as_array().cloned().ok_or_else(|| shape("crypto.com data"))
}

/// Tradable pairs (`CCY_PAIR`) or perpetuals (`PERPETUAL_SWAP`), with the
/// ticker table's last price (`a`), change (`c`, a fraction) and turnover (`vv`).
pub fn parse_products(venue: Venue, list: &str, tickers: Option<&str>) -> Result<Vec<Product>, VenueError> {
    let stats: HashMap<String, Value> = match tickers.map(rows) {
        Some(Ok(rows)) => rows.into_iter().filter_map(|r| Some((r["i"].as_str()?.to_string(), r))).collect(),
        _ => HashMap::new(),
    };
    let kind = if venue == Venue::CryptocomPerp { "PERPETUAL_SWAP" } else { "CCY_PAIR" };
    let products = rows(list)?
        .iter()
        .filter(|i| i["inst_type"] == kind && i["tradable"] == true)
        .filter_map(|i| {
            let native = i["symbol"].as_str()?;
            let t = stats.get(native);
            let change = t.and_then(|t| num(t.get("c"))).map(|r| r * 100.0);
            product(venue, i["base_ccy"].as_str()?, i["quote_ccy"].as_str()?, native, tick_decimals(i["price_tick_size"].as_str()), t.and_then(|t| num(t.get("vv"))), t.and_then(|t| num(t.get("a"))), change)
        })
        .collect();
    Ok(unique(products))
}

// ---------------------------------------------------------------- trades

pub use trades::TRADES;

/// Its public trade stream (see feed): addresses, frames, and the trade read from one.
mod trades {
    use serde_json::Value;

    use crate::feed::{no_ping, num, Print, TradeFeed};
    use crate::Venue;

    pub const TRADES: TradeFeed = TradeFeed { urls, subscribe, ping: no_ping, reply, gzipped: false, most_symbols: 200, read };

    fn urls(_: Venue) -> &'static [&'static str] {
        &["wss://stream.crypto.com/exchange/v1/market"]
    }

    fn subscribe(_: Venue, symbols: &[String]) -> Vec<String> {
        let channels: Vec<String> = symbols.iter().map(|s| format!("\"trade.{s}\"")).collect();
        vec![format!("{{\"id\":1,\"method\":\"subscribe\",\"params\":{{\"channels\":[{}]}}}}", channels.join(","))]
    }

    /// Its heartbeat wants an answer with the same id, or the socket is closed.
    fn reply(_: Venue, text: &str) -> Option<String> {
        let v: Value = serde_json::from_str(text).ok()?;
        (v["method"] == "public/heartbeat").then(|| format!("{{\"id\":{},\"method\":\"public/respond-heartbeat\"}}", v["id"]))
    }

    /// Updates come with id -1; the answer to subscribing carries the last
    /// trades, already past, and is skipped. `s` is the taker's side.
    fn read<'a>(_: Venue, frame: &'a Value, into: &mut Vec<Print<'a>>) {
        if frame["id"] != -1 || frame["result"]["channel"] != "trade" {
            return;
        }
        for t in frame["result"]["data"].as_array().into_iter().flatten() {
            let (Some(symbol), Some(price), Some(qty)) = (t["i"].as_str(), num(&t["p"]), num(&t["q"])) else { continue };
            into.push(Print { symbol, price, qty, buy: t["s"] == "BUY", at: t["t"].as_i64().unwrap_or_default() });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::Print;

    // Captured 2026-12-08, trimmed.
    const INSTRUMENTS: &str = r#"{"id":-1,"method":"public/get-instruments","code":0,"result":{"data":[
        {"symbol":"BTCUSD-PERP","inst_type":"PERPETUAL_SWAP","base_ccy":"BTC","quote_ccy":"USD","price_tick_size":"0.1","tradable":true,"contract_size":"1"},
        {"symbol":"BTC_USDT","inst_type":"CCY_PAIR","base_ccy":"BTC","quote_ccy":"USDT","price_tick_size":"0.01","tradable":true},
        {"symbol":"BTCUSD-260327","inst_type":"FUTURE","base_ccy":"BTC","quote_ccy":"USD","price_tick_size":"0.1","tradable":true}]}}"#;
    const TICKERS: &str = r#"{"id":-1,"method":"public/get-tickers","code":0,"result":{"data":[{"i":"BTCUSD-PERP","h":"48267.6","l":"46015.0","a":"47440.8","v":"2419.2411","vv":"114493980.93","c":"-0.0044","t":1796727461371}]}}"#;

    #[test]
    fn spot_and_perpetuals_from_one_list() {
        let perps = parse_products(Venue::CryptocomPerp, INSTRUMENTS, Some(TICKERS)).unwrap();
        assert_eq!(perps.iter().map(|p| p.market.as_str()).collect::<Vec<_>>(), ["cryptocom-perp:BTCUSD"], "dated futures stay out");
        assert_eq!((perps[0].native.as_deref(), perps[0].price_decimals, perps[0].last_price, perps[0].change_pct), (Some("BTCUSD-PERP"), Some(1), Some(47440.8), Some(-0.44)));
        let spot = parse_products(Venue::CryptocomSpot, INSTRUMENTS, None).unwrap();
        assert_eq!((spot[0].market.as_str(), spot[0].native.as_deref()), ("cryptocom-spot:BTCUSDT", Some("BTC_USDT")));
    }

    #[test]
    fn live_trades_and_the_heartbeat() {
        let frame: Value = serde_json::from_str(r#"{"id":-1,"method":"subscribe","code":0,"result":{"instrument_name":"BTCUSD-PERP","subscription":"trade.BTCUSD-PERP","channel":"trade","data":[{"d":"1","t":1796727602577,"p":"47546.3","q":"0.0057","s":"BUY","i":"BTCUSD-PERP"}]}}"#).unwrap();
        let mut out = Vec::new();
        (TRADES.read)(Venue::CryptocomPerp, &frame, &mut out);
        assert_eq!(out, [Print { symbol: "BTCUSD-PERP", price: 47546.3, qty: 0.0057, buy: true, at: 1796727602577 }]);
        let snapshot: Value = serde_json::from_str(&frame.to_string().replacen("\"id\":-1", "\"id\":1", 1)).unwrap();
        (TRADES.read)(Venue::CryptocomPerp, &snapshot, &mut out);
        assert_eq!(out.len(), 1, "the trades sent on subscribing are past");
        assert_eq!((TRADES.reply)(Venue::CryptocomPerp, r#"{"id":1796727602,"method":"public/heartbeat","code":0}"#).as_deref(), Some(r#"{"id":1796727602,"method":"public/respond-heartbeat"}"#));
    }
}


// ---------------------------------------------------------------- candles

/// Bars one candle request returns at most.
pub const MAX_CANDLES: u32 = 300;

/// The bars of `instrument` (`BTCUSD-PERP`, `BTC_USD`) opening in `[from, to]`.
pub fn klines_url(instrument: &str, interval: tradoor_core::Interval, from: i64, to: i64) -> Option<String> {
    use tradoor_core::Interval as I;
    let name = match interval {
        I::M1 | I::M5 | I::M15 | I::M30 | I::H1 | I::H4 => interval.as_str(),
        I::D1 => "1D",
        _ => return None,
    };
    Some(format!("https://api.crypto.com/exchange/v1/public/get-candlestick?instrument_name={instrument}&timeframe={name}&start_ts={from}&end_ts={}&count={MAX_CANDLES}", to + 1))
}

/// `{code, result: {data: [{t, o, h, l, c, v}]}}`, volume in coins.
pub fn parse_klines(body: &str) -> Result<Vec<crate::OwnedKline>, VenueError> {
    use crate::kline::{bar, coins, int, read_rows, refused};
    let v: Value = serde_json::from_str(body)?;
    if v["code"].as_i64() != Some(0) {
        return Err(refused(v["message"].as_str().unwrap_or("Crypto.com refused the candle request")));
    }
    read_rows(v["result"]["data"].as_array(), "cryptocom candles", |k| bar(int(&k["t"])?, &k["o"], &k["h"], &k["l"], &k["c"], coins(&k["v"])))
}
