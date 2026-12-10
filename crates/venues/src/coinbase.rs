//! Coinbase Exchange's spot markets, named `BTC-USD`. Spot alone: its public
//! API lists no perpetual a chart could read.

use serde_json::Value;

use crate::catalog::{change, num, product, tick_decimals, unique, Product};
use crate::{shape, Venue, VenueError};

pub const REST: &str = "https://api.exchange.coinbase.com";
/// Quotes a pair is listed under here.
const QUOTES: [&str; 4] = ["USD", "USDT", "USDC", "EUR"];

pub fn products_url() -> String {
    format!("{REST}/products")
}

pub fn stats_url() -> String {
    format!("{REST}/products/stats")
}

/// Pairs that are online and trading. A day's volume is in coins.
pub fn parse_spot(products: &str, stats: Option<&str>) -> Result<Vec<Product>, VenueError> {
    let stats: Value = match stats {
        Some(s) => serde_json::from_str(s)?,
        None => Value::Null,
    };
    let products: Value = serde_json::from_str(products)?;
    let list = products
        .as_array()
        .ok_or_else(|| shape("coinbase products"))?
        .iter()
        .filter(|p| p["status"] == "online" && p["trading_disabled"] != true)
        .filter_map(|p| {
            let (id, base, quote) = (p["id"].as_str()?, p["base_currency"].as_str()?, p["quote_currency"].as_str()?);
            if !QUOTES.contains(&quote) {
                return None;
            }
            let day = &stats[id]["stats_24hour"];
            let last = num(day.get("last"));
            let turnover = num(day.get("volume")).zip(last).map(|(v, l)| v * l);
            product(Venue::CoinbaseSpot, base, quote, id, tick_decimals(p["quote_increment"].as_str()), turnover, last, change(num(day.get("open")), last))
        })
        .collect();
    Ok(unique(list))
}


// ---------------------------------------------------------------- trades

pub use trades::TRADES;

/// Its public trade stream (see feed): addresses, frames, and the trade read from one.
mod trades {
    use serde_json::Value;

    use crate::feed::{no_ping, no_reply, num, quoted, Print, TradeFeed};
    use crate::Venue;

    pub const TRADES: TradeFeed = TradeFeed { urls, subscribe, ping: no_ping, reply: no_reply, gzipped: false, most_symbols: usize::MAX, read };

    fn urls(_: Venue) -> &'static [&'static str] {
        &["wss://ws-feed.exchange.coinbase.com"]
    }

    /// The heartbeat is what keeps a socket on a quiet product from looking dead.
    fn subscribe(_: Venue, symbols: &[String]) -> Vec<String> {
        vec![format!("{{\"type\":\"subscribe\",\"product_ids\":[{}],\"channels\":[\"matches\",\"heartbeat\"]}}", quoted(symbols))]
    }

    fn read<'a>(_: Venue, frame: &'a Value, into: &mut Vec<Print<'a>>) {
        if frame["type"] != "match" {
            return;
        }
        let (Some(symbol), Some(price), Some(qty)) = (frame["product_id"].as_str(), num(&frame["price"]), num(&frame["size"])) else { return };
        // `side` is the maker's, so the taker bought when it is a sell.
        into.push(Print { symbol, price, qty, buy: frame["side"] == "sell", at: 0 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Captured 2026-11-05, trimmed.
    #[test]
    fn pairs_that_trade_with_the_days_stats() {
        let products = r#"[
            {"id":"BTC-USD","base_currency":"BTC","quote_currency":"USD","quote_increment":"0.01","status":"online","trading_disabled":false},
            {"id":"MASK-GBP","base_currency":"MASK","quote_currency":"GBP","quote_increment":"0.001","status":"online","trading_disabled":false},
            {"id":"OLD-USD","base_currency":"OLD","quote_currency":"USD","quote_increment":"0.01","status":"delisted","trading_disabled":true}]"#;
        let stats = r#"{"BTC-USD":{"stats_30day":{"volume":"168444.18"},"stats_24hour":{"open":"78490.26","high":"81130.79","low":"77897.7","last":"80178.31","volume":"10041.29"}}}"#;
        let p = parse_spot(products, Some(stats)).unwrap();
        assert_eq!(p.iter().map(|p| p.market.as_str()).collect::<Vec<_>>(), ["coinbase-spot:BTCUSD"]);
        assert_eq!((p[0].native.as_deref(), p[0].price_decimals, p[0].last_price), (Some("BTC-USD"), Some(2), Some(80178.31)));
        assert_eq!(p[0].quote_volume_24h, Some(10041.29 * 80178.31));
        assert!((p[0].change_pct.unwrap() - 2.1506).abs() < 0.001);
        assert_eq!(parse_spot(products, None).unwrap()[0].last_price, None, "the list stands without its stats");
    }
}


// ---------------------------------------------------------------- candles

/// Bars one candle request returns at most.
pub const MAX_CANDLES: u32 = 300;

/// Coinbase's bar lengths, in seconds; it has no others.
fn granularity(interval: tradoor_core::Interval) -> Option<u32> {
    use tradoor_core::Interval as I;
    Some(match interval {
        I::M1 => 60,
        I::M5 => 300,
        I::M15 => 900,
        I::H1 => 3600,
        I::H6 => 21600,
        I::D1 => 86400,
        _ => return None,
    })
}

/// The bars of `native` (`BTC-USD`) opening in `[from, to]`, by epoch seconds.
pub fn klines_url(native: &str, interval: tradoor_core::Interval, from: i64, to: i64) -> Option<String> {
    Some(format!("{REST}/products/{native}/candles?granularity={}&start={}&end={}", granularity(interval)?, from.div_euclid(1000), to.div_euclid(1000)))
}

/// Rows `[time s, low, high, open, close, volume]`, newest first; returned oldest
/// first. A minute nobody traded in has no row.
pub fn parse_klines(body: &str) -> Result<Vec<crate::OwnedKline>, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    if let Some(message) = v.get("message").and_then(Value::as_str) {
        return Err(VenueError::Api { code: -1, message: message.to_string() });
    }
    let rows = v.as_array().ok_or_else(|| shape("coinbase candles"))?;
    let mut out = rows
        .iter()
        .map(|r| {
            let a = r.as_array().filter(|a| a.len() >= 6).ok_or_else(|| shape("coinbase candle row"))?;
            let d = |i: usize| crate::kline::decimal(&a[i]).ok_or_else(|| shape(format!("coinbase candle field {i}")));
            Ok(crate::OwnedKline { open_time: a[0].as_i64().ok_or_else(|| shape("coinbase candle time"))? * 1000, open: d(3)?, high: d(2)?, low: d(1)?, close: d(4)?, volume: d(5)?, quote_volume: None, taker_buy_volume: None, trades: None })
        })
        .collect::<Result<Vec<_>, VenueError>>()?;
    out.sort_by_key(|k| k.open_time);
    Ok(out)
}

#[cfg(test)]
mod candle_tests {
    use super::*;

    #[test]
    fn candles_read_oldest_first_in_their_own_columns() {
        // From /products/BTC-USD/candles?granularity=60, 2024-03-15.
        let body = "[[1710506400,67766.05,67827.67,67780.62,67772.26,7.36149314],[1710506340,67700.5,67800,67750,67780.62,0.00001]]";
        let k = parse_klines(body).unwrap();
        assert_eq!(k[0].open_time, 1_710_506_340_000);
        assert_eq!((k[1].open.as_str(), k[1].high.as_str(), k[1].low.as_str(), k[1].close.as_str()), ("67780.62", "67827.67", "67766.05", "67772.26"));
        assert_eq!(k[0].volume, "0.00001", "never in exponent form");
        assert_eq!(klines_url("BTC-USD", tradoor_core::Interval::M1, 1_710_506_340_000, 1_710_524_279_999).unwrap(), "https://api.exchange.coinbase.com/products/BTC-USD/candles?granularity=60&start=1710506340&end=1710524279");
    }
}
