//! KuCoin spot (`BTC-USDT`) and USDT-margined perpetuals (`XBTUSDTM`, sized in
//! contracts of `multiplier` coins; bitcoin is XBT). Its REST answers no page,
//! so charts come through the server's relay; its sockets want a token first,
//! handed out by a POST no page may make, so the relay asks for it (see
//! `feed::BULLET`) and the page's sockets go through the relay too.

use std::collections::HashMap;

use serde_json::Value;

use crate::catalog::{decimals_of, num, product, tick_decimals, unique, Product};
use crate::{shape, Venue, VenueError};

pub const SPOT_REST: &str = "https://api.kucoin.com";
pub const FUTURES_REST: &str = "https://api-futures.kucoin.com";

pub fn spot_symbols_url() -> String {
    format!("{SPOT_REST}/api/v2/symbols")
}

pub fn spot_tickers_url() -> String {
    format!("{SPOT_REST}/api/v1/market/allTickers")
}

/// Every open contract, with its last price and 24h figures.
pub fn contracts_url() -> String {
    format!("{FUTURES_REST}/api/v1/contracts/active")
}

fn data(body: &str) -> Result<Value, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    if v["code"] != "200000" {
        return Err(VenueError::Api { code: v["code"].as_str().and_then(|c| c.parse().ok()).unwrap_or(-1), message: v["msg"].as_str().unwrap_or_default().to_string() });
    }
    Ok(v["data"].clone())
}

/// KuCoin spells bitcoin XBT on its futures.
fn coin(name: &str) -> &str {
    if name == "XBT" { "BTC" } else { name }
}

/// Tradable spot pairs, with the ticker table's last price, change (a
/// fraction) and turnover (`volValue`).
pub fn parse_spot(list: &str, tickers: Option<&str>) -> Result<Vec<Product>, VenueError> {
    let stats: HashMap<String, Value> = match tickers.map(data) {
        Some(Ok(v)) => v["ticker"].as_array().into_iter().flatten().filter_map(|t| Some((t["symbol"].as_str()?.to_string(), t.clone()))).collect(),
        _ => HashMap::new(),
    };
    let list = data(list)?;
    let products = list
        .as_array()
        .ok_or_else(|| shape("kucoin symbols"))?
        .iter()
        .filter(|s| s["enableTrading"] == true)
        .filter_map(|s| {
            let native = s["symbol"].as_str()?;
            let t = stats.get(native);
            let change = t.and_then(|t| num(t.get("changeRate"))).map(|r| r * 100.0);
            product(Venue::KucoinSpot, s["baseCurrency"].as_str()?, s["quoteCurrency"].as_str()?, native, tick_decimals(s["priceIncrement"].as_str()), t.and_then(|t| num(t.get("volValue"))), t.and_then(|t| num(t.get("last"))), change)
        })
        .collect();
    Ok(unique(products))
}

/// Open linear perpetuals in the dollar's stablecoins.
pub fn parse_perps(body: &str) -> Result<Vec<Product>, VenueError> {
    let list = data(body)?;
    let products = list
        .as_array()
        .ok_or_else(|| shape("kucoin contracts"))?
        .iter()
        .filter(|c| c["status"] == "Open" && c["isInverse"] == false && c["type"] == "FFWCSX" && matches!(c["quoteCurrency"].as_str(), Some("USDT" | "USDC")))
        .filter_map(|c| {
            let change = num(c.get("priceChgPct")).map(|r| r * 100.0);
            product(Venue::KucoinPerp, coin(c["baseCurrency"].as_str()?), c["quoteCurrency"].as_str()?, c["symbol"].as_str()?, num(c.get("tickSize")).and_then(decimals_of), num(c.get("turnoverOf24h")), num(c.get("lastTradePrice")), change)
        })
        .collect();
    Ok(unique(products))
}

/// The coins in each perpetual's contract, by its name.
pub fn contract_sizes(body: &str) -> HashMap<String, f64> {
    data(body).ok().and_then(|v| v.as_array().cloned()).into_iter().flatten().filter_map(|c| Some((c["symbol"].as_str()?.to_string(), num(c.get("multiplier"))?))).collect()
}

/// The socket address in a token answer: its first server, with the token.
pub fn socket_address(answer: &str) -> Option<String> {
    let v = data(answer).ok()?;
    let server = v["instanceServers"].get(0)?["endpoint"].as_str()?;
    Some(format!("{server}?token={}&connectId=tradoor", v["token"].as_str()?))
}

// ---------------------------------------------------------------- trades

pub use trades::TRADES;

/// Its public trade stream (see feed): addresses, frames, and the trade read from one.
mod trades {
    use serde_json::Value;

    use crate::feed::{no_reply, num, Print, TradeFeed};
    use crate::Venue;

    pub const TRADES: TradeFeed = TradeFeed { urls, subscribe, ping, reply: no_reply, gzipped: false, most_symbols: 100, read };

    /// Token addresses: the socket's own is in their answer (see feed's `BULLET`).
    fn urls(venue: Venue) -> &'static [&'static str] {
        if venue == Venue::KucoinPerp { &["bullet:https://api-futures.kucoin.com/api/v1/bullet-public"] } else { &["bullet:https://api.kucoin.com/api/v1/bullet-public"] }
    }

    /// Spot takes a list a topic; futures, one market a topic.
    fn subscribe(venue: Venue, symbols: &[String]) -> Vec<String> {
        let frame = |topic: String| format!("{{\"id\":\"{topic}\",\"type\":\"subscribe\",\"topic\":\"{topic}\",\"response\":true}}");
        if venue == Venue::KucoinPerp { symbols.iter().map(|s| frame(format!("/contractMarket/execution:{s}"))).collect() } else { vec![frame(format!("/market/match:{}", symbols.join(",")))] }
    }

    /// A socket that has not pinged in its interval, eighteen seconds, is closed.
    fn ping(_: Venue) -> Option<String> {
        Some("{\"id\":\"ping\",\"type\":\"ping\"}".into())
    }

    /// `side` is the taker's. Times are nanoseconds; futures sizes are contracts.
    fn read<'a>(_: Venue, frame: &'a Value, into: &mut Vec<Print<'a>>) {
        if frame["type"] != "message" {
            return;
        }
        let d = &frame["data"];
        let (Some(symbol), Some(price), Some(qty)) = (d["symbol"].as_str(), num(&d["price"]), num(&d["size"])) else { return };
        let ns = d["ts"].as_i64().or_else(|| d["time"].as_str().and_then(|t| t.parse().ok())).unwrap_or_default();
        into.push(Print { symbol, price, qty, buy: d["side"] == "buy", at: ns / 1_000_000 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::Print;

    // Captured 2026-12-08, trimmed.
    #[test]
    fn spot_and_perps() {
        let symbols = r#"{"code":"200000","data":[{"symbol":"BTC-USDT","baseCurrency":"BTC","quoteCurrency":"USDT","priceIncrement":"0.1","enableTrading":true},{"symbol":"OLD-USDT","baseCurrency":"OLD","quoteCurrency":"USDT","priceIncrement":"0.1","enableTrading":false}]}"#;
        let tickers = r#"{"code":"200000","data":{"time":1796727460034,"ticker":[{"symbol":"BTC-USDT","changeRate":"-0.0076","last":"47450.1","volValue":"151855349.6"}]}}"#;
        let s = parse_spot(symbols, Some(tickers)).unwrap();
        assert_eq!(s.iter().map(|p| p.market.as_str()).collect::<Vec<_>>(), ["kucoin-spot:BTCUSDT"]);
        assert_eq!((s[0].native.as_deref(), s[0].price_decimals, s[0].last_price), (Some("BTC-USDT"), Some(1), Some(47450.1)));
        let contracts = r#"{"code":"200000","data":[{"symbol":"XBTUSDTM","baseCurrency":"XBT","quoteCurrency":"USDT","status":"Open","type":"FFWCSX","multiplier":0.001,"tickSize":0.1,"lastTradePrice":47449.9,"priceChgPct":-0.0037,"turnoverOf24h":801663877.8836,"isInverse":false},{"symbol":"XBTUSDM","baseCurrency":"XBT","quoteCurrency":"USD","status":"Open","type":"FFWCSX","multiplier":-1,"isInverse":true}]}"#;
        let p = parse_perps(contracts).unwrap();
        assert_eq!(p.iter().map(|p| p.market.as_str()).collect::<Vec<_>>(), ["kucoin-perp:BTCUSDT"]);
        assert_eq!((p[0].native.as_deref(), p[0].price_decimals, p[0].change_pct), (Some("XBTUSDTM"), Some(1), Some(-0.37)));
        assert_eq!(contract_sizes(contracts).get("XBTUSDTM"), Some(&0.001));
        assert!(parse_perps(r#"{"code":"400100","msg":"busy"}"#).is_err());
    }

    #[test]
    fn a_token_answer_is_a_socket_address() {
        let answer = r#"{"code":"200000","data":{"token":"abc=","instanceServers":[{"endpoint":"wss://ws-api-spot.kucoin.com/","encrypt":true,"protocol":"websocket","pingInterval":18000,"pingTimeout":10000}]}}"#;
        assert_eq!(socket_address(answer).as_deref(), Some("wss://ws-api-spot.kucoin.com/?token=abc=&connectId=tradoor"));
    }

    #[test]
    fn matches_and_executions() {
        let spot: Value = serde_json::from_str(r#"{"type":"message","topic":"/market/match:BTC-USDT","subject":"trade.l3match","data":{"price":"47650.1","sequence":"1","side":"sell","size":"0.002","symbol":"BTC-USDT","time":"1796727841450000000","tradeId":"1"}}"#).unwrap();
        let perp: Value = serde_json::from_str(r#"{"type":"message","topic":"/contractMarket/execution:XBTUSDTM","subject":"match","data":{"symbol":"XBTUSDTM","sequence":1,"side":"buy","size":3,"price":"47646.4","ts":1796727841450000000}}"#).unwrap();
        let mut out = Vec::new();
        (TRADES.read)(Venue::KucoinSpot, &spot, &mut out);
        (TRADES.read)(Venue::KucoinPerp, &perp, &mut out);
        assert_eq!(out, [Print { symbol: "BTC-USDT", price: 47650.1, qty: 0.002, buy: false, at: 1796727841450 }, Print { symbol: "XBTUSDTM", price: 47646.4, qty: 3.0, buy: true, at: 1796727841450 }]);
    }
}


// ---------------------------------------------------------------- candles

/// Bars one spot candle request returns at most.
pub const SPOT_CANDLES: u32 = 1500;
/// Bars one futures candle request returns at most.
pub const FUTURES_CANDLES: u32 = 200;

/// The bars of `symbol` (`BTC-USDT`, `XBTUSDTM`) opening in `[from, to]`.
pub fn klines_url(venue: Venue, symbol: &str, interval: tradoor_core::Interval, from: i64, to: i64) -> Option<String> {
    use tradoor_core::Interval as I;
    let minutes = match interval {
        I::M1 | I::M5 | I::M15 | I::M30 | I::H1 | I::H4 | I::D1 => interval.ms()? / 60_000,
        _ => return None,
    };
    if venue == Venue::KucoinPerp {
        return Some(format!("https://api-futures.kucoin.com/api/v1/kline/query?symbol={symbol}&granularity={minutes}&from={from}&to={to}"));
    }
    let name = match interval {
        I::H1 => "1hour".to_string(),
        I::H4 => "4hour".to_string(),
        I::D1 => "1day".to_string(),
        _ => format!("{minutes}min"),
    };
    Some(format!("https://api.kucoin.com/api/v1/market/candles?type={name}&symbol={symbol}&startAt={}&endAt={}", from.div_euclid(1000), to.div_euclid(1000) + 1))
}

/// Spot `[[time s, open, close, high, low, coins, turnover]]`, newest first;
/// futures `[[time ms, open, high, low, close, contracts, turnover]]`, whose
/// coins are the turnover over the close.
pub fn parse_klines(venue: Venue, body: &str) -> Result<Vec<crate::OwnedKline>, VenueError> {
    use crate::kline::{bar, coins, coins_of, int, read_rows, refused};
    let v: Value = serde_json::from_str(body)?;
    if v["code"].as_str() != Some("200000") {
        return Err(refused(v["msg"].as_str().unwrap_or("KuCoin refused the candle request")));
    }
    if venue == Venue::KucoinPerp {
        read_rows(v["data"].as_array(), "kucoin futures candles", |k| bar(int(&k[0])?, &k[1], &k[2], &k[3], &k[4], coins_of(&k[6], &k[4])))
    } else {
        read_rows(v["data"].as_array(), "kucoin candles", |k| bar(int(&k[0])? * 1000, &k[1], &k[3], &k[4], &k[2], coins(&k[5])))
    }
}
