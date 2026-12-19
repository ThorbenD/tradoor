//! MEXC perpetuals (`BTC_USDT`, sized in contracts of `contractSize` coins).
//! Its spot socket speaks only protobuf, so spot is left out. Its REST answers
//! no page, so charts come through the server's relay; its socket takes one.

use std::collections::HashMap;

use serde_json::Value;

use crate::catalog::{decimals_of, num, product, unique, Product};
use crate::{shape, Venue, VenueError};

pub const REST: &str = "https://contract.mexc.com";

pub fn contracts_url() -> String {
    format!("{REST}/api/v1/contract/detail")
}

pub fn tickers_url() -> String {
    format!("{REST}/api/v1/contract/ticker")
}

fn data(body: &str) -> Result<Vec<Value>, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    if v["success"] != true {
        return Err(VenueError::Api { code: v["code"].as_i64().unwrap_or(-1), message: v["message"].as_str().unwrap_or_default().to_string() });
    }
    v["data"].as_array().cloned().ok_or_else(|| shape("mexc data"))
}

/// Listed perpetuals in the dollar's stablecoins (`state` 0), with the ticker
/// table's last price, change (a fraction) and turnover (`amount24`).
pub fn parse_perps(list: &str, tickers: Option<&str>) -> Result<Vec<Product>, VenueError> {
    let stats: HashMap<String, Value> = match tickers.map(data) {
        Some(Ok(rows)) => rows.into_iter().filter_map(|r| Some((r["symbol"].as_str()?.to_string(), r))).collect(),
        _ => HashMap::new(),
    };
    let products = data(list)?
        .iter()
        .filter(|c| c["state"] == 0 && c["isHidden"] != true && matches!(c["quoteCoin"].as_str(), Some("USDT" | "USDC")))
        .filter_map(|c| {
            let native = c["symbol"].as_str()?;
            let t = stats.get(native);
            let change = t.and_then(|t| num(t.get("riseFallRate"))).map(|r| r * 100.0);
            product(Venue::MexcPerp, c["baseCoin"].as_str()?, c["quoteCoin"].as_str()?, native, num(c.get("priceUnit")).and_then(decimals_of), t.and_then(|t| num(t.get("amount24"))), t.and_then(|t| num(t.get("lastPrice"))), change)
        })
        .collect();
    Ok(unique(products))
}

/// The coins in each perpetual's contract, by its name.
pub fn contract_sizes(list: &str) -> HashMap<String, f64> {
    data(list).unwrap_or_default().iter().filter_map(|c| Some((c["symbol"].as_str()?.to_string(), num(c.get("contractSize"))?))).collect()
}

// ---------------------------------------------------------------- trades

pub use trades::TRADES;

/// Its public trade stream (see feed): addresses, frames, and the trade read from one.
mod trades {
    use serde_json::Value;

    use crate::feed::{no_reply, num, Print, TradeFeed};
    use crate::Venue;

    pub const TRADES: TradeFeed = TradeFeed { urls, subscribe, ping, reply: no_reply, gzipped: false, most_symbols: 100, read };

    fn urls(_: Venue) -> &'static [&'static str] {
        &["wss://contract.mexc.com/edge"]
    }

    fn subscribe(_: Venue, symbols: &[String]) -> Vec<String> {
        symbols.iter().map(|s| format!("{{\"method\":\"sub.deal\",\"param\":{{\"symbol\":\"{s}\"}}}}")).collect()
    }

    /// A socket that has not pinged in a minute is closed.
    fn ping(_: Venue) -> Option<String> {
        Some("{\"method\":\"ping\"}".into())
    }

    /// `T` is the taker's side: 1 bought, 2 sold. Sizes are contracts.
    fn read<'a>(_: Venue, frame: &'a Value, into: &mut Vec<Print<'a>>) {
        if frame["channel"] != "push.deal" {
            return;
        }
        let Some(symbol) = frame["symbol"].as_str() else { return };
        for t in frame["data"].as_array().into_iter().flatten() {
            let (Some(price), Some(qty)) = (num(&t["p"]), num(&t["v"])) else { continue };
            into.push(Print { symbol, price, qty, buy: t["T"] == 1, at: t["t"].as_i64().unwrap_or_default() });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::Print;

    // Captured 2026-12-08, trimmed.
    #[test]
    fn perpetuals_with_their_tickers() {
        let list = r#"{"success":true,"code":0,"data":[{"symbol":"BTC_USDT","baseCoin":"BTC","quoteCoin":"USDT","settleCoin":"USDT","contractSize":0.0001,"priceUnit":0.1,"state":0,"isHidden":false},{"symbol":"BTC_USD","baseCoin":"BTC","quoteCoin":"USD","contractSize":100,"priceUnit":0.1,"state":0}]}"#;
        let tickers = r#"{"success":true,"code":0,"data":[{"contractId":10,"symbol":"BTC_USDT","lastPrice":47450,"amount24":4081793728.76891,"riseFallRate":-0.0029}]}"#;
        let p = parse_perps(list, Some(tickers)).unwrap();
        assert_eq!(p.iter().map(|p| p.market.as_str()).collect::<Vec<_>>(), ["mexc-perp:BTCUSDT"]);
        assert_eq!((p[0].native.as_deref(), p[0].price_decimals, p[0].last_price, p[0].change_pct), (Some("BTC_USDT"), Some(1), Some(47450.0), Some(-0.29)));
        assert_eq!(contract_sizes(list).get("BTC_USDT"), Some(&0.0001));
    }

    #[test]
    fn deals_by_side() {
        let frame: Value = serde_json::from_str(r#"{"symbol":"BTC_USDT","data":[{"p":47582,"v":139,"T":2,"O":3,"M":2,"t":1796727621780,"i":"1"},{"p":47582.1,"v":3000,"T":1,"t":1796727621731,"i":"2"}],"channel":"push.deal","ts":1796727621780}"#).unwrap();
        let mut out = Vec::new();
        (TRADES.read)(Venue::MexcPerp, &frame, &mut out);
        assert_eq!(out, [Print { symbol: "BTC_USDT", price: 47582.0, qty: 139.0, buy: false, at: 1796727621780 }, Print { symbol: "BTC_USDT", price: 47582.1, qty: 3000.0, buy: true, at: 1796727621731 }]);
    }
}


// ---------------------------------------------------------------- candles

/// Bars one candle request returns at most.
pub const MAX_CANDLES: u32 = 2000;
/// Minutes MEXC still serves: a month of them. Longer bars go back further.
pub const KEPT_MINUTES: u32 = 43_200;

/// The bars of `symbol` (`BTC_USDT`) opening in `[from, to]`.
pub fn klines_url(symbol: &str, interval: tradoor_core::Interval, from: i64, to: i64) -> Option<String> {
    use tradoor_core::Interval as I;
    let name = match interval {
        I::M1 => "Min1",
        I::M5 => "Min5",
        I::M15 => "Min15",
        I::M30 => "Min30",
        I::H1 => "Min60",
        I::H4 => "Hour4",
        I::D1 => "Day1",
        _ => return None,
    };
    Some(format!("https://contract.mexc.com/api/v1/contract/kline/{symbol}?interval={name}&start={}&end={}", from.div_euclid(1000), to.div_euclid(1000)))
}

/// `{success, data: {time, open, high, low, close, amount}}`, a column each;
/// the coins are the turnover (`amount`) over the close.
pub fn parse_klines(body: &str) -> Result<Vec<crate::OwnedKline>, VenueError> {
    use crate::kline::{bar, coins_of, int, read_rows, refused};
    let v: Value = serde_json::from_str(body)?;
    let d = &v["data"];
    let Some(time) = d["time"].as_array().filter(|_| v["success"].as_bool() == Some(true)) else {
        return Err(refused(v["message"].as_str().unwrap_or("MEXC refused the candle request")));
    };
    let rows: Vec<Value> = (0..time.len()).map(|i| Value::Array(["time", "open", "high", "low", "close", "amount"].iter().map(|c| d[*c][i].clone()).collect())).collect();
    read_rows(Some(&rows), "mexc candles", |r| bar(int(&r[0])? * 1000, &r[1], &r[2], &r[3], &r[4], coins_of(&r[5], &r[4])))
}
