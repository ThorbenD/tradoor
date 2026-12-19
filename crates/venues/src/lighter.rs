//! Lighter perpetuals. Markets are numbered; the number is the native name.

use serde_json::Value;

use crate::catalog::{num, product, unique, Product};
use crate::{shape, Venue, VenueError};

pub const REST: &str = "https://mainnet.zklighter.elliot.ai";

pub fn details_url() -> String {
    format!("{REST}/api/v1/orderBookDetails")
}

/// Active perpetuals, priced in USD. `daily_price_change` is a percent.
pub fn parse_products(body: &str) -> Result<Vec<Product>, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    let list = v["order_book_details"]
        .as_array()
        .ok_or_else(|| shape("lighter order_book_details"))?
        .iter()
        .filter(|o| o["status"] == "active" && o["market_type"] == "perp")
        .filter_map(|o| {
            let id = o["market_id"].as_u64()?;
            product(
                Venue::LighterPerp,
                o["symbol"].as_str()?,
                "USD",
                &id.to_string(),
                o["price_decimals"].as_u64().map(|d| d as u8),
                num(o.get("daily_quote_token_volume")),
                num(o.get("last_trade_price")),
                num(o.get("daily_price_change")),
            )
        })
        .collect();
    Ok(unique(list))
}


// ---------------------------------------------------------------- trades

pub use trades::TRADES;

/// Its public trade stream (see feed): addresses, frames, and the trade read from one.
mod trades {
    use serde_json::Value;

    use crate::feed::{no_ping, no_reply, num, Print, TradeFeed};
    use crate::Venue;

    pub const TRADES: TradeFeed = TradeFeed { urls, subscribe, ping: no_ping, reply: no_reply, gzipped: false, most_symbols: usize::MAX, read };

    fn urls(_: Venue) -> &'static [&'static str] {
        &["wss://mainnet.zklighter.elliot.ai/stream"]
    }

    /// Asked with a slash, answered with a colon.
    fn subscribe(_: Venue, symbols: &[String]) -> Vec<String> {
        symbols.iter().map(|s| format!("{{\"type\":\"subscribe\",\"channel\":\"market_stats/{s}\"}}")).collect()
    }

    /// Lighter streams the market rather than each trade: the last price is
    /// there, which is what an alert reads; flow is not followed here.
    fn read<'a>(_: Venue, frame: &'a Value, into: &mut Vec<Print<'a>>) {
        let Some(market) = frame["channel"].as_str().and_then(|c| c.strip_prefix("market_stats:")) else { return };
        let Some(price) = num(&frame["market_stats"]["last_trade_price"]) else { return };
        into.push(Print { symbol: market, price, qty: 0.0, buy: false, at: 0 });
    }
}

// ---------------------------------------------------------- liquidations

pub use liquidations::LIQUIDATIONS;

/// Its public liquidation stream (see feed). Markets are numbers: they are fetched first.
mod liquidations {
    use std::collections::HashMap;

    use serde_json::{json, Value};

    use crate::feed::{Hit, Lookup, LiquidationFeed, Prepare, secs, number, int, value, hit, coin_of};

    pub const LIQUIDATIONS: LiquidationFeed = LiquidationFeed { ping: Some((|| r#"{"type":"ping"}"#.into(), secs(30))), silence: secs(120), prepare: Some(Prepare { url: "https://mainnet.zklighter.elliot.ai/api/v1/orderBooks", read: |v, lookup| lookup.markets = markets(v) }), ..LiquidationFeed::new("lighter-perp", "wss://mainnet.zklighter.elliot.ai/stream", subscribe, parse) };

    fn subscribe(tickers: &[String], lookup: &Lookup) -> Vec<String> {
        tickers.iter().filter_map(|t| lookup.markets.get(coin_of(t))).map(|id| json!({ "type": "subscribe", "channel": format!("trade/{id}") }).to_string()).collect()
    }

    /// Lighter's trade channel carries `liquidation_trades` apart from the rest.
    /// The liquidated account is the taker: a position that was short before is a
    /// short closed out.
    pub fn parse(text: &str, lookup: &Lookup) -> Vec<Hit> {
        let v = value(text);
        if v["type"] != "update/trade" {
            return Vec::new();
        }
        v["liquidation_trades"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| {
                let id = t["market_id"].as_u64()? as u32;
                let coin = lookup.markets.iter().find(|(_, m)| **m == id)?.0.clone();
                // Milliseconds, or seconds on older pushes.
                let time = int(&t["timestamp"]).map(|ts| if ts >= 1_000_000_000_000 { ts } else { ts * 1000 });
                hit("lighter-perp", coin, time, number(&t["price"]), number(&t["size"]), number(&t["taker_position_size_before"]).is_some_and(|p| p > 0.0))
            })
            .collect()
    }

    /// Lighter's perpetual markets by coin.
    pub fn markets(v: &Value) -> HashMap<String, u32> {
        v["order_books"].as_array().into_iter().flatten().filter(|o| o["market_type"] == "perp").filter_map(|o| Some((o["symbol"].as_str()?.to_string(), o["market_id"].as_u64()? as u32))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Captured 2026-09-23, trimmed.
    #[test]
    fn markets_carry_their_number() {
        let body = r#"{"code":200,"order_book_details":[
            {"symbol":"BTC","market_id":1,"status":"active","market_type":"perp","last_trade_price":86600.1,"daily_price_change":1.2,"daily_quote_token_volume":1000.0,"price_decimals":1},
            {"symbol":"PLTR","market_id":111,"status":"inactive","market_type":"perp","price_decimals":3}],"spot_order_book_details":[]}"#;
        let p = parse_products(body).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].market.as_str(), p[0].native.as_deref(), p[0].change_pct), ("lighter-perp:BTCUSD", Some("1"), Some(1.2)));
    }
}


// ---------------------------------------------------------------- candles

/// Bars one candle request returns at most.
pub const MAX_CANDLES: u32 = 500;

/// The bars of market number `id` opening in `[from, to]`.
pub fn klines_url(id: &str, interval: tradoor_core::Interval, from: i64, to: i64) -> Option<String> {
    use tradoor_core::Interval as I;
    if !matches!(interval, I::M1 | I::M5 | I::M15 | I::M30 | I::H1 | I::H4 | I::D1) {
        return None;
    }
    Some(format!("https://mainnet.zklighter.elliot.ai/api/v1/candles?market_id={id}&resolution={}&start_timestamp={from}&end_timestamp={}&count_back={MAX_CANDLES}", interval.as_str(), to + 1))
}

/// `{code, c: [{t, o, h, l, c, v}]}`, volume in coins.
pub fn parse_klines(body: &str) -> Result<Vec<crate::OwnedKline>, VenueError> {
    use crate::kline::{bar, coins, int, read_rows, refused};
    let v: Value = serde_json::from_str(body)?;
    if v["code"].as_i64() != Some(200) {
        return Err(refused(v["message"].as_str().unwrap_or("Lighter refused the candle request")));
    }
    read_rows(v["c"].as_array(), "lighter candles", |k| bar(int(&k["t"])?, &k["o"], &k["h"], &k["l"], &k["c"], coins(&k["v"])))
}
