//! Nado perpetuals, named by product number as Lighter's are; prices and
//! sizes on its socket and candles are integers scaled by 10^18. Its socket
//! opens compressed only (`feed::DEFLATE`).

use std::collections::HashMap;

use serde_json::Value;

use crate::catalog::{decimals_of, num, product, unique, Product};
use crate::{shape, Venue, VenueError};

pub const ARCHIVE: &str = "https://api.prod.nado.xyz/archive/v2";

pub fn symbols_url() -> String {
    format!("{ARCHIVE}/symbols")
}

pub fn tickers_url() -> String {
    format!("{ARCHIVE}/tickers?market=perp")
}

/// Live perpetuals, the product number as the native name, with the ticker
/// table's last price, change (a percent) and turnover. The margin is USDT0, a
/// bridged USDT.
pub fn parse_perps(symbols: &str, tickers: Option<&str>) -> Result<Vec<Product>, VenueError> {
    let stats: HashMap<u64, Value> = match tickers.map(serde_json::from_str::<Value>) {
        Some(Ok(Value::Object(rows))) => rows.into_iter().filter_map(|(_, r)| Some((r["product_id"].as_u64()?, r))).collect(),
        _ => HashMap::new(),
    };
    let v: Value = serde_json::from_str(symbols)?;
    let list = v.as_object().ok_or_else(|| shape("nado symbols"))?;
    let mut products: Vec<Product> = list
        .values()
        .filter(|s| s["type"] == "perp" && s["trading_status"] == "live")
        .filter_map(|s| {
            let id = s["product_id"].as_u64()?;
            let base = s["symbol"].as_str()?.strip_suffix("-PERP")?;
            let tick = num(s.get("price_increment_x18")).map(|t| t / 1e18).and_then(decimals_of);
            let t = stats.get(&id);
            product(Venue::NadoPerp, base, "USDT", &id.to_string(), tick, t.and_then(|t| num(t.get("quote_volume"))), t.and_then(|t| num(t.get("last_price"))), t.and_then(|t| num(t.get("price_change_percent_24h"))))
        })
        .collect();
    products.sort_by(|a, b| a.native.cmp(&b.native));
    Ok(unique(products))
}

/// Its socket, for trades and liquidations alike; it will not open uncompressed.
const SOCKET: &str = "deflate:wss://api.prod.nado.xyz/gateway/v1/subscribe";

/// A price or a size Nado scales by 10^18.
fn x18(v: &Value) -> Option<f64> {
    crate::feed::number(v).map(|n| n / 1e18)
}

/// Its times are nanoseconds.
fn millis(v: &Value) -> Option<i64> {
    crate::feed::int(v).map(|ns| ns / 1_000_000)
}

// ---------------------------------------------------------------- trades

pub use trades::TRADES;

/// Its public trade stream (see feed): one request a market, by number.
mod trades {
    use std::sync::LazyLock;

    use serde_json::Value;

    use super::{millis, x18, SOCKET};
    use crate::feed::{no_reply, Print, TradeFeed};
    use crate::Venue;

    pub const TRADES: TradeFeed = TradeFeed { urls, subscribe, ping, reply: no_reply, gzipped: false, most_symbols: usize::MAX, read };

    fn urls(_: Venue) -> &'static [&'static str] {
        &[SOCKET]
    }

    fn subscribe(_: Venue, symbols: &[String]) -> Vec<String> {
        symbols.iter().filter_map(|s| s.parse::<u32>().ok()).map(|id| format!("{{\"method\":\"subscribe\",\"stream\":{{\"type\":\"trade\",\"product_id\":{id}}},\"id\":{id}}}")).collect()
    }

    /// It wants a word every thirty seconds.
    fn ping(_: Venue) -> Option<String> {
        Some(r#"{"method":"ping","id":0}"#.into())
    }

    /// Product numbers as names, so a trade can name its market as the others do.
    static NAMES: LazyLock<Vec<String>> = LazyLock::new(|| (0..4096).map(|n: u32| n.to_string()).collect());

    /// `is_taker_buyer` says the side; the taker's size is the trade's.
    fn read<'a>(_: Venue, frame: &'a Value, into: &mut Vec<Print<'a>>) {
        if frame["type"] != "trade" {
            return;
        }
        let Some(symbol) = frame["product_id"].as_u64().and_then(|id| NAMES.get(usize::try_from(id).ok()?)) else { return };
        let (Some(price), Some(qty)) = (x18(&frame["price"]), x18(&frame["taker_qty"]).map(f64::abs)) else { return };
        if price > 0.0 && qty > 0.0 {
            into.push(Print { symbol: symbol.as_str(), price, qty, buy: frame["is_taker_buyer"] == true, at: millis(&frame["timestamp"]).unwrap_or_default() });
        }
    }
}

// ---------------------------------------------------------- liquidations

pub use liquidations::LIQUIDATIONS;

/// Its public liquidation stream (see feed): one subscription carries every
/// market, named by number, so the numbers are fetched first.
mod liquidations {
    use serde_json::Value;

    use super::{millis, x18, SOCKET};
    use crate::feed::{hit, secs, value, Hit, LiquidationFeed, Lookup, Prepare};

    pub const LIQUIDATIONS: LiquidationFeed = LiquidationFeed {
        ping: Some((|| r#"{"method":"ping","id":0}"#.into(), secs(30))),
        prepare: Some(Prepare { url: "https://api.prod.nado.xyz/archive/v2/symbols", read: |v, lookup| lookup.markets = markets(v) }),
        ..LiquidationFeed::new("nado-perp", SOCKET, subscribe, parse)
    };

    fn subscribe(_: &[String], _: &Lookup) -> Vec<String> {
        vec![r#"{"method":"subscribe","stream":{"type":"liquidation","product_id":null},"id":1}"#.into()]
    }

    /// A positive amount was a long closed out.
    pub fn parse(text: &str, lookup: &Lookup) -> Vec<Hit> {
        let v = value(text);
        if v["type"] != "liquidation" {
            return Vec::new();
        }
        let amount = x18(&v["amount"]).unwrap_or_default();
        v["product_ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|id| {
                let id = id.as_u64()? as u32;
                let coin = lookup.markets.iter().find(|(_, m)| **m == id)?.0.clone();
                hit("nado-perp", coin, millis(&v["timestamp"]), x18(&v["price"]), Some(amount.abs()), amount > 0.0)
            })
            .collect()
    }

    /// Its live perpetuals' numbers by coin.
    pub fn markets(v: &Value) -> std::collections::HashMap<String, u32> {
        v.as_object()
            .into_iter()
            .flatten()
            .filter(|(_, s)| s["type"] == "perp")
            .filter_map(|(_, s)| Some((s["symbol"].as_str()?.strip_suffix("-PERP")?.to_string(), s["product_id"].as_u64()? as u32)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::{Hit, Lookup};

    // Captured 2026-12-08, trimmed.
    #[test]
    fn live_perpetuals_by_product_number() {
        let symbols = r#"{"BTC-PERP":{"type":"perp","product_id":2,"symbol":"BTC-PERP","price_increment_x18":"1000000000000000000","trading_status":"live"},
            "USDT0":{"type":"spot","product_id":0,"symbol":"USDT0","price_increment_x18":"1","trading_status":"live"},
            "OLD-PERP":{"type":"perp","product_id":9,"symbol":"OLD-PERP","price_increment_x18":"1","trading_status":"not_tradable"}}"#;
        let tickers = r#"{"BTC-PERP_USDT0":{"product_id":2,"ticker_id":"BTC-PERP_USDT0","base_currency":"BTC-PERP","quote_currency":"USDT0","last_price":47443.0,"base_volume":3707.86245,"quote_volume":175475647.09254923,"price_change_percent_24h":-0.3978505572532146}}"#;
        let p = parse_perps(symbols, Some(tickers)).unwrap();
        assert_eq!(p.iter().map(|p| p.market.as_str()).collect::<Vec<_>>(), ["nado-perp:BTCUSDT"]);
        assert_eq!((p[0].native.as_deref(), p[0].price_decimals, p[0].last_price), (Some("2"), Some(0), Some(47443.0)));
    }

    // Captured 2026-12-09 from its socket.
    #[test]
    fn a_trade_names_its_market_by_number() {
        let frame: Value = serde_json::from_str(r#"{"type":"trade","timestamp":"1796757731852082957","product_id":2,"price":"47620000000000000000000","taker_qty":"2100000000000000","maker_qty":"2100000000000000","is_taker_buyer":true}"#).unwrap();
        let mut prints = Vec::new();
        (TRADES.read)(Venue::NadoPerp, &frame, &mut prints);
        assert_eq!(prints.len(), 1);
        let p = prints[0];
        assert_eq!((p.symbol, p.price, p.buy, p.at), ("2", 47620.0, true, 1796757731852));
        assert!((p.qty - 0.0021).abs() < 1e-12);
        assert_eq!((TRADES.subscribe)(Venue::NadoPerp, &["2".into()]), [r#"{"method":"subscribe","stream":{"type":"trade","product_id":2},"id":2}"#]);
        assert!((TRADES.urls)(Venue::NadoPerp)[0].starts_with(crate::feed::DEFLATE), "it opens compressed only");
    }

    #[test]
    fn a_liquidation_is_named_by_coin() {
        let lookup = Lookup { markets: liquidations::markets(&serde_json::from_str(r#"{"BTC-PERP":{"type":"perp","product_id":2,"symbol":"BTC-PERP"},"USDT0":{"type":"spot","product_id":0,"symbol":"USDT0"}}"#).unwrap()), ..Lookup::default() };
        let hits = (LIQUIDATIONS.parse)(r#"{"type":"liquidation","timestamp":"1796757731852082957","product_ids":[2],"price":"47000000000000000000000","amount":"-500000000000000000"}"#, &lookup);
        assert_eq!(hits, [Hit { venue: "nado-perp", symbol: "BTC".into(), time: 1796757731852, price: 47000.0, qty: 0.5, long: false }]);
    }
}


// ---------------------------------------------------------------- candles

/// Bars one candle request returns at most.
pub const MAX_CANDLES: u32 = 500;
/// Where candles are asked: the first archive (the second has none).
pub const CANDLES: &str = "https://api.prod.nado.xyz/archive/v1";

/// The request body for product `id`'s bars up to `to`, newest first. The
/// archive answers only a client that takes gzip.
pub fn candles_body(id: &str, interval: tradoor_core::Interval, to: i64) -> Option<String> {
    use tradoor_core::Interval as I;
    if !matches!(interval, I::M1 | I::M5 | I::M15 | I::H1 | I::H4 | I::D1) {
        return None;
    }
    let id: u64 = id.parse().ok()?;
    Some(format!(r#"{{"candlesticks":{{"product_id":{id},"granularity":{},"max_time":{},"limit":{MAX_CANDLES}}}}}"#, interval.ms()? / 1000, to.div_euclid(1000)))
}

/// An `_x18` integer as decimal text: the number times 10^18.
fn x18_text(v: &Value) -> Option<String> {
    let s = v.as_str()?.trim();
    let (negative, digits) = s.strip_prefix('-').map_or((false, s), |d| (true, d));
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let padded = format!("{digits:0>19}");
    let (whole, frac) = padded.split_at(padded.len() - 18);
    let whole = whole.trim_start_matches('0');
    let text = format!("{}{}.{frac}", if negative { "-" } else { "" }, if whole.is_empty() { "0" } else { whole });
    crate::kline::rounded(&text)
}

/// `{candlesticks: [{timestamp s, open_x18, high_x18, low_x18, close_x18, volume}]}`, volume x18 coins.
pub fn parse_klines(body: &str) -> Result<Vec<crate::OwnedKline>, VenueError> {
    use crate::kline::{int, read_rows, refused, OwnedKline};
    let v: Value = serde_json::from_str(body)?;
    let Some(rows) = v["candlesticks"].as_array() else {
        return Err(refused(v["error"].as_str().unwrap_or("Nado refused the candle request")));
    };
    read_rows(Some(rows), "nado candles", |k| {
        Some(OwnedKline { open_time: int(&k["timestamp"])? * 1000, open: x18_text(&k["open_x18"])?, high: x18_text(&k["high_x18"])?, low: x18_text(&k["low_x18"])?, close: x18_text(&k["close_x18"])?, volume: x18_text(&k["volume"])?, quote_volume: None, taker_buy_volume: None, trades: None })
    })
}
