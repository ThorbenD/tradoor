//! HashKey Global: spot (`BTCUSDT`) and USDT perpetuals (`BTCUSDT-PERPETUAL`,
//! sized in contracts of `contractMultiplier` coins). One exchange list holds
//! both. Its socket sends a day of trades on subscribing, then each one.

use std::collections::HashMap;

use serde_json::Value;

use crate::catalog::{change, num, product, tick_decimals, unique, Product};
use crate::{shape, Venue, VenueError};

pub const REST: &str = "https://api-glb.hashkey.com";

pub fn info_url() -> String {
    format!("{REST}/api/v1/exchangeInfo")
}

pub fn tickers_url() -> String {
    format!("{REST}/quote/v1/ticker/24hr")
}

/// Trading spot pairs (`symbols`) or perpetuals (`contracts`), with the
/// ticker table's last price, open and turnover where it lists them.
pub fn parse_products(venue: Venue, info: &str, tickers: Option<&str>) -> Result<Vec<Product>, VenueError> {
    let stats: HashMap<String, Value> = match tickers.map(serde_json::from_str::<Value>) {
        Some(Ok(Value::Array(rows))) => rows.into_iter().filter_map(|r| Some((r["s"].as_str()?.to_string(), r))).collect(),
        _ => HashMap::new(),
    };
    let v: Value = serde_json::from_str(info)?;
    let perp = venue == Venue::HashkeyPerp;
    let list = v[if perp { "contracts" } else { "symbols" }].as_array().ok_or_else(|| shape("hashkey exchangeInfo"))?;
    let products = list
        .iter()
        .filter(|s| s["status"] == "TRADING" && s["inverse"] != true)
        .filter_map(|s| {
            let native = s["symbol"].as_str()?;
            let base = if perp { s["underlying"].as_str()? } else { s["baseAsset"].as_str()? };
            let tick = s["filters"].as_array()?.iter().find(|f| f["filterType"] == "PRICE_FILTER").and_then(|f| f["tickSize"].as_str());
            let t = stats.get(native);
            let last = t.and_then(|t| num(t.get("c")));
            product(venue, base, s["quoteAsset"].as_str()?, native, tick_decimals(tick), t.and_then(|t| num(t.get("qv"))), last, change(t.and_then(|t| num(t.get("o"))), last))
        })
        .collect();
    Ok(unique(products))
}

/// The coins in each perpetual's contract, by its name.
pub fn contract_sizes(info: &str) -> HashMap<String, f64> {
    let v: Value = serde_json::from_str(info).unwrap_or_default();
    v["contracts"].as_array().into_iter().flatten().filter_map(|c| Some((c["symbol"].as_str()?.to_string(), num(c.get("contractMultiplier"))?))).collect()
}

// ---------------------------------------------------------------- trades

pub use trades::TRADES;

/// Its public trade stream (see feed): addresses, frames, and the trade read from one.
mod trades {
    use serde_json::Value;

    use crate::feed::{no_reply, now_ms, num, Print, TradeFeed};
    use crate::Venue;

    pub const TRADES: TradeFeed = TradeFeed { urls, subscribe, ping, reply: no_reply, gzipped: false, most_symbols: 50, read };

    fn urls(_: Venue) -> &'static [&'static str] {
        &["wss://stream-glb.hashkey.com/quote/ws/v1"]
    }

    fn subscribe(_: Venue, symbols: &[String]) -> Vec<String> {
        symbols.iter().map(|s| format!("{{\"symbol\":\"{s}\",\"topic\":\"trade\",\"event\":\"sub\",\"params\":{{\"binary\":false}}}}")).collect()
    }

    /// A socket that has not pinged in five minutes is closed.
    fn ping(_: Venue) -> Option<String> {
        Some(format!("{{\"ping\":{}}}", now_ms()))
    }

    /// `m` is whether the buyer made the market, so the taker sold when it is
    /// true. The day of trades sent on subscribing is past: a minute back is kept.
    fn read<'a>(_: Venue, frame: &'a Value, into: &mut Vec<Print<'a>>) {
        if frame["topic"] != "trade" {
            return;
        }
        let Some(symbol) = frame["symbol"].as_str() else { return };
        let since = now_ms() - 60_000;
        for t in frame["data"].as_array().into_iter().flatten() {
            let (Some(price), Some(qty), Some(at)) = (num(&t["p"]), num(&t["q"]), t["t"].as_i64()) else { continue };
            if at >= since {
                into.push(Print { symbol, price, qty, buy: t["m"] == false, at });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::{now_ms, Print};

    // Captured 2026-12-08, trimmed.
    const INFO: &str = r#"{"timezone":"UTC","symbols":[{"symbol":"BTCUSDT","status":"TRADING","baseAsset":"BTC","quoteAsset":"USDT","filters":[{"minPrice":"0.01","tickSize":"0.01","filterType":"PRICE_FILTER"}]}],
        "contracts":[{"symbol":"BTCUSDT-PERPETUAL","status":"TRADING","baseAsset":"BTCUSDT-PERPETUAL","quoteAsset":"USDT","inverse":false,"contractMultiplier":"0.001","underlying":"BTC","filters":[{"minPrice":"0.1","tickSize":"0.1","filterType":"PRICE_FILTER"}]}]}"#;

    #[test]
    fn spot_and_perpetuals_from_one_list() {
        let tickers = r#"[{"t":1796727452228,"s":"BTCUSDT","c":"47868.27","h":"48253.21","l":"46242.97","o":"47606.14","v":"0.35239","qv":"16699.0179561","it":"SPOT"}]"#;
        let spot = parse_products(Venue::HashkeySpot, INFO, Some(tickers)).unwrap();
        assert_eq!((spot[0].market.as_str(), spot[0].price_decimals, spot[0].last_price, spot[0].quote_volume_24h), ("hashkey-spot:BTCUSDT", Some(2), Some(47868.27), Some(16699.0179561)));
        let perps = parse_products(Venue::HashkeyPerp, INFO, Some(tickers)).unwrap();
        assert_eq!((perps[0].market.as_str(), perps[0].native.as_deref(), perps[0].last_price), ("hashkey-perp:BTCUSDT", Some("BTCUSDT-PERPETUAL"), None));
        assert_eq!(contract_sizes(INFO).get("BTCUSDT-PERPETUAL"), Some(&0.001));
    }

    #[test]
    fn a_maker_buyer_is_a_taker_selling_and_old_trades_stay_out() {
        let now = now_ms();
        let frame: Value = serde_json::from_str(&format!(r#"{{"symbol":"BTCUSDT-PERPETUAL","topic":"trade","data":[{{"v":"1","t":1796717613800,"p":"47545.3","q":"1","m":true}},{{"v":"2","t":{now},"p":"47571.3","q":"2","m":true}}]}}"#)).unwrap();
        let mut out = Vec::new();
        (TRADES.read)(Venue::HashkeyPerp, &frame, &mut out);
        assert_eq!(out, [Print { symbol: "BTCUSDT-PERPETUAL", price: 47571.3, qty: 2.0, buy: false, at: now }]);
    }
}


// ---------------------------------------------------------------- candles

/// Bars one candle request returns at most.
pub const MAX_CANDLES: u32 = 1000;

/// The bars of `symbol` (`BTCUSDT`, `BTCUSDT-PERPETUAL`) opening in `[from, to]`.
pub fn klines_url(symbol: &str, interval: tradoor_core::Interval, from: i64, to: i64) -> Option<String> {
    use tradoor_core::Interval as I;
    if !matches!(interval, I::M1 | I::M5 | I::M15 | I::M30 | I::H1 | I::H4 | I::D1) {
        return None;
    }
    Some(format!("https://api-glb.hashkey.com/quote/v1/klines?symbol={symbol}&interval={}&limit={MAX_CANDLES}&startTime={from}&endTime={to}", interval.as_str()))
}

/// `[[time, open, high, low, close, size, _, turnover, ..]]`. A perpetual's size
/// is contracts, so its coins are the turnover over the close.
pub fn parse_klines(venue: Venue, body: &str) -> Result<Vec<crate::OwnedKline>, VenueError> {
    use crate::kline::{bar, coins, coins_of, int, read_rows, refused};
    let v: Value = serde_json::from_str(body)?;
    if !v.is_array() {
        return Err(refused(v["msg"].as_str().unwrap_or("HashKey refused the candle request")));
    }
    let perp = venue == Venue::HashkeyPerp;
    read_rows(v.as_array(), "hashkey candles", |k| bar(int(&k[0])?, &k[1], &k[2], &k[3], &k[4], if perp { coins_of(&k[7], &k[4]) } else { coins(&k[5]) }))
}
