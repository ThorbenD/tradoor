//! Deribit's perpetuals: the inverse `BTC-PERPETUAL` and `ETH-PERPETUAL`, quoted
//! in the dollar, and the linear `SOL_USDC-PERPETUAL` and the like. Each has its
//! currency's list of stats, and only the three currencies below have any.

use std::collections::HashMap;

use serde_json::Value;

use crate::catalog::{decimals_of, num, product, unique, Product};
use crate::{shape, Venue, VenueError};

pub const REST: &str = "https://www.deribit.com/api/v2/public";

pub fn instruments_url() -> String {
    format!("{REST}/get_instruments?currency=any&kind=future")
}

/// `any` is refused here: BTC, ETH and USDC settle every perpetual.
pub fn summary_url(currency: &str) -> String {
    format!("{REST}/get_book_summary_by_currency?currency={currency}&kind=future")
}

/// Active perpetuals (a dated future expires, and its chart with it). `price_change`
/// is already a percent.
pub fn parse_perps(instruments: &str, summaries: &[Option<String>]) -> Result<Vec<Product>, VenueError> {
    let mut stats: HashMap<String, Value> = HashMap::new();
    for body in summaries.iter().flatten() {
        let v: Value = serde_json::from_str(body)?;
        for row in v["result"].as_array().into_iter().flatten() {
            if let Some(name) = row["instrument_name"].as_str() {
                stats.insert(name.to_string(), row.clone());
            }
        }
    }
    let v: Value = serde_json::from_str(instruments)?;
    let list = v["result"]
        .as_array()
        .ok_or_else(|| shape("deribit instruments"))?
        .iter()
        .filter(|i| i["settlement_period"] == "perpetual" && i["is_active"] == true)
        .filter_map(|i| {
            let name = i["instrument_name"].as_str()?;
            let t = stats.get(name);
            product(Venue::DeribitPerp, i["base_currency"].as_str()?, i["quote_currency"].as_str()?, name, num(i.get("tick_size")).and_then(decimals_of), t.and_then(|t| num(t.get("volume_usd"))), t.and_then(|t| num(t.get("last"))), t.and_then(|t| num(t.get("price_change"))))
        })
        .collect();
    Ok(unique(list))
}


// ---------------------------------------------------------------- trades

pub use trades::TRADES;

/// Its public trade stream (see feed): addresses, frames, and the trade read from one.
mod trades {
    use serde_json::Value;

    use crate::feed::{millis, no_reply, num, Print, TradeFeed};
    use crate::Venue;

    pub const TRADES: TradeFeed = TradeFeed { urls, subscribe, ping, reply: no_reply, gzipped: false, most_symbols: usize::MAX, read };

    fn urls(_: Venue) -> &'static [&'static str] {
        &["wss://www.deribit.com/ws/api/v2"]
    }

    fn subscribe(_: Venue, symbols: &[String]) -> Vec<String> {
        let channels: Vec<String> = symbols.iter().map(|s| format!("\"trades.{s}.100ms\"")).collect();
        vec![format!("{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"public/subscribe\",\"params\":{{\"channels\":[{}]}}}}", channels.join(","))]
    }

    fn ping(_: Venue) -> Option<String> {
        Some("{\"jsonrpc\":\"2.0\",\"id\":0,\"method\":\"public/test\"}".to_string())
    }

    fn read<'a>(_: Venue, frame: &'a Value, into: &mut Vec<Print<'a>>) {
        if !frame["params"]["channel"].as_str().is_some_and(|c| c.starts_with("trades.")) {
            return;
        }
        let Some(rows) = frame["params"]["data"].as_array() else { return };
        for r in rows {
            let (Some(symbol), Some(price), Some(qty)) = (r["instrument_name"].as_str(), num(&r["price"]), num(&r["amount"])) else { continue };
            into.push(Print { symbol, price, qty, buy: r["direction"] == "buy", at: millis(&r["timestamp"]) });
        }
    }
}

// ---------------------------------------------------------- liquidations

pub use liquidations::LIQUIDATIONS;

/// Its public liquidation stream (see feed). Marked on the trades themselves; its heartbeat wants answers.
mod liquidations {
    use serde_json::{json, Value};

    use crate::feed::{Hit, Lookup, LiquidationFeed, secs, number, int, value, hit, coin_of};

    pub const LIQUIDATIONS: LiquidationFeed = LiquidationFeed { reply, silence: secs(90), ..LiquidationFeed::new("deribit-perp", "wss://www.deribit.com/ws/api/v2", subscribe, parse) };

    fn instruments(tickers: &[String]) -> Vec<String> {
        tickers.iter().map(|t| coin_of(t)).filter(|c| matches!(*c, "BTC" | "ETH")).map(|c| format!("trades.{c}-PERPETUAL.100ms")).collect()
    }

    /// Deribit drops a socket that does not answer its heartbeat's test requests.
    fn subscribe(tickers: &[String], _: &Lookup) -> Vec<String> {
        vec![
            json!({ "jsonrpc": "2.0", "id": 1, "method": "public/set_heartbeat", "params": { "interval": 30 } }).to_string(),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "public/subscribe", "params": { "channels": instruments(tickers) } }).to_string(),
        ]
    }

    fn reply(text: &str) -> Option<String> {
        let v: Value = serde_json::from_str(text).ok()?;
        (v["method"] == "heartbeat" && v["params"]["type"] == "test_request").then(|| json!({ "jsonrpc": "2.0", "id": 3, "method": "public/test", "params": {} }).to_string())
    }

    /// Deribit marks a liquidation on the trade itself: `T` when the taker was
    /// liquidated, `M` the maker. The perpetual is inverse — `amount` is dollars.
    /// A taker selling, or a maker on the buy side of a sell, was long.
    pub fn parse(text: &str, _: &Lookup) -> Vec<Hit> {
        let v = value(text);
        if v["method"] != "subscription" {
            return Vec::new();
        }
        v["params"]["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| {
                let liquidated = t["liquidation"].as_str()?;
                let coin = t["instrument_name"].as_str()?.strip_suffix("-PERPETUAL")?;
                let price = number(&t["price"])?;
                let sold = t["direction"] == "sell";
                let long = if liquidated.contains('T') { sold } else { !sold };
                hit("deribit-perp", coin, int(&t["timestamp"]), Some(price), number(&t["amount"]).map(|usd| usd / price), long)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Captured 2026-11-05, trimmed.
    #[test]
    fn perpetuals_only_with_stats_from_their_currency() {
        let instruments = r#"{"result":[
            {"instrument_name":"BTC-PERPETUAL","base_currency":"BTC","quote_currency":"USD","tick_size":0.5,"is_active":true,"settlement_period":"perpetual"},
            {"instrument_name":"SOL_USDC-PERPETUAL","base_currency":"SOL","quote_currency":"USDC","tick_size":0.001,"is_active":true,"settlement_period":"perpetual"},
            {"instrument_name":"BTC-29JAN27","base_currency":"BTC","quote_currency":"USD","tick_size":2.5,"is_active":true,"settlement_period":"month"},
            {"instrument_name":"OLD_USDC-PERPETUAL","base_currency":"OLD","quote_currency":"USDC","tick_size":0.1,"is_active":false,"settlement_period":"perpetual"}]}"#;
        let btc = r#"{"result":[{"instrument_name":"BTC-PERPETUAL","last":80278.5,"price_change":2.2604,"volume_usd":2242161710}]}"#.to_string();
        let usdc = r#"{"result":[{"instrument_name":"SOL_USDC-PERPETUAL","last":96.683,"price_change":3.4118,"volume_usd":688685020.82}]}"#.to_string();
        let p = parse_perps(instruments, &[Some(btc), None, Some(usdc)]).unwrap();
        assert_eq!(p.iter().map(|p| p.market.as_str()).collect::<Vec<_>>(), ["deribit-perp:BTCUSD", "deribit-perp:SOLUSDC"]);
        assert_eq!((p[0].native.as_deref(), p[0].price_decimals, p[0].change_pct), (Some("BTC-PERPETUAL"), Some(1), Some(2.2604)));
        assert_eq!((p[1].native.as_deref(), p[1].price_decimals, p[1].quote_volume_24h), (Some("SOL_USDC-PERPETUAL"), Some(3), Some(688685020.82)));
    }
}


// ---------------------------------------------------------------- candles

/// Bars one candle request returns at most.
pub const MAX_CANDLES: u32 = 5000;

/// The bars of `instrument` (`BTC-PERPETUAL`) opening in `[from, to]`. Deribit
/// has no 4-hour bars, and its days open at 08:00 UTC: both are rolled up from
/// its hours and minutes instead.
pub fn klines_url(instrument: &str, interval: tradoor_core::Interval, from: i64, to: i64) -> Option<String> {
    use tradoor_core::Interval as I;
    let resolution = match interval {
        I::M1 => "1",
        I::M5 => "5",
        I::M15 => "15",
        I::M30 => "30",
        I::H1 => "60",
        _ => return None,
    };
    Some(format!("https://www.deribit.com/api/v2/public/get_tradingview_chart_data?instrument_name={instrument}&start_timestamp={from}&end_timestamp={to}&resolution={resolution}"))
}

/// `{result: {ticks, open, high, low, close, volume}}`, a column each, volume in coins.
pub fn parse_klines(body: &str) -> Result<Vec<crate::OwnedKline>, VenueError> {
    use crate::kline::{bar, coins, int, read_rows, refused};
    let v: Value = serde_json::from_str(body)?;
    let r = &v["result"];
    let Some(ticks) = r["ticks"].as_array() else {
        return Err(refused(v["error"]["message"].as_str().unwrap_or("Deribit refused the candle request")));
    };
    let rows: Vec<Value> = (0..ticks.len()).map(|i| Value::Array(vec![ticks[i].clone(), r["open"][i].clone(), r["high"][i].clone(), r["low"][i].clone(), r["close"][i].clone(), r["volume"][i].clone()])).collect();
    read_rows(Some(&rows), "deribit candles", |r| bar(int(&r[0])?, &r[1], &r[2], &r[3], &r[4], coins(&r[5])))
}
