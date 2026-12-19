//! Poloniex spot (`BTC_USDT`) and USDT perpetuals (`BTC_USDT_PERP`, sized in
//! contracts of `ctVal` coins). Its REST answers no page, so charts come
//! through the server's relay; its sockets take one.

use std::collections::HashMap;

use serde_json::Value;

use crate::catalog::{decimals_of, num, product, unique, Product};
use crate::{shape, Venue, VenueError};

pub const REST: &str = "https://api.poloniex.com";

pub fn spot_symbols_url() -> String {
    format!("{REST}/markets")
}

pub fn spot_tickers_url() -> String {
    format!("{REST}/markets/ticker24h")
}

pub fn contracts_url() -> String {
    format!("{REST}/v3/market/allInstruments")
}

pub fn perp_tickers_url() -> String {
    format!("{REST}/v3/market/tickers")
}

/// The futures answers' `data`, or the error they carry.
fn data(body: &str) -> Result<Vec<Value>, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    if v["code"] != 200 {
        return Err(VenueError::Api { code: v["code"].as_i64().unwrap_or(-1), message: v["msg"].as_str().unwrap_or_default().to_string() });
    }
    v["data"].as_array().cloned().ok_or_else(|| shape("poloniex data"))
}

/// Spot markets trading now (`NORMAL`), with the 24-hour table's close,
/// turnover in the quote (`amount`) and change (a fraction).
pub fn parse_spot(list: &str, tickers: Option<&str>) -> Result<Vec<Product>, VenueError> {
    let stats: HashMap<String, Value> = match tickers.map(serde_json::from_str::<Value>) {
        Some(Ok(Value::Array(rows))) => rows.into_iter().filter_map(|r| Some((r["symbol"].as_str()?.to_string(), r))).collect(),
        _ => HashMap::new(),
    };
    let list: Value = serde_json::from_str(list)?;
    let products = list
        .as_array()
        .ok_or_else(|| shape("poloniex markets"))?
        .iter()
        .filter(|m| m["state"] == "NORMAL")
        .filter_map(|m| {
            let native = m["symbol"].as_str()?;
            let t = stats.get(native);
            let decimals = m["symbolTradeLimit"]["priceScale"].as_u64().and_then(|d| u8::try_from(d).ok());
            let change = t.and_then(|t| num(t.get("dailyChange"))).map(|c| c * 100.0);
            product(Venue::PoloniexSpot, m["baseCurrencyName"].as_str()?, m["quoteCurrencyName"].as_str()?, native, decimals, t.and_then(|t| num(t.get("amount"))), t.and_then(|t| num(t.get("close"))), change)
        })
        .collect();
    Ok(unique(products))
}

/// Open USDT perpetuals, with the ticker table's close, turnover (`amt`) and change (`dC`, a fraction).
pub fn parse_perps(list: &str, tickers: Option<&str>) -> Result<Vec<Product>, VenueError> {
    let stats: HashMap<String, Value> = match tickers.map(data) {
        Some(Ok(rows)) => rows.into_iter().filter_map(|r| Some((r["s"].as_str()?.to_string(), r))).collect(),
        _ => HashMap::new(),
    };
    let products = data(list)?
        .iter()
        .filter(|c| c["status"] == "OPEN")
        .filter_map(|c| {
            let native = c["symbol"].as_str()?;
            let t = stats.get(native);
            let change = t.and_then(|t| num(t.get("dC"))).map(|c| c * 100.0);
            product(Venue::PoloniexPerp, c["bCcy"].as_str()?, c["qCcy"].as_str()?, native, num(c.get("tSz")).and_then(decimals_of), t.and_then(|t| num(t.get("amt"))), t.and_then(|t| num(t.get("c"))), change)
        })
        .collect();
    Ok(unique(products))
}

/// The coins in each perpetual's contract (`ctVal`), by its name.
pub fn contract_sizes(list: &str) -> HashMap<String, f64> {
    data(list).unwrap_or_default().iter().filter_map(|c| Some((c["symbol"].as_str()?.to_string(), num(c.get("ctVal"))?))).collect()
}

// ---------------------------------------------------------------- trades

pub use trades::TRADES;

/// Its public trade streams (see feed): addresses, frames, and the trade read from one.
mod trades {
    use serde_json::Value;

    use crate::feed::{no_reply, num, Print, TradeFeed};
    use crate::Venue;

    pub const TRADES: TradeFeed = TradeFeed { urls, subscribe, ping, reply: no_reply, gzipped: false, most_symbols: 100, read };

    fn urls(venue: Venue) -> &'static [&'static str] {
        if venue == Venue::PoloniexPerp { &["wss://ws.poloniex.com/ws/v3/public"] } else { &["wss://ws.poloniex.com/ws/public"] }
    }

    fn subscribe(_: Venue, symbols: &[String]) -> Vec<String> {
        vec![serde_json::json!({ "event": "subscribe", "channel": ["trades"], "symbols": symbols }).to_string()]
    }

    /// A socket quiet for a minute is closed; a ping keeps it.
    fn ping(_: Venue) -> Option<String> {
        Some("{\"event\":\"ping\"}".into())
    }

    /// Spot names the taker's side `takerSide` and its size `quantity`; the
    /// perpetuals `side` and `qty`, in contracts.
    fn read<'a>(_: Venue, frame: &'a Value, into: &mut Vec<Print<'a>>) {
        if frame["channel"] != "trades" {
            return;
        }
        for t in frame["data"].as_array().into_iter().flatten() {
            let Some(symbol) = t["symbol"].as_str().or_else(|| t["s"].as_str()) else { continue };
            let (Some(price), Some(qty)) = (num(&t["price"]).or_else(|| num(&t["px"])), num(&t["quantity"]).or_else(|| num(&t["qty"]))) else { continue };
            let buy = t["takerSide"] == "buy" || t["side"] == "buy";
            into.push(Print { symbol, price, qty, buy, at: t["createTime"].as_i64().or_else(|| t["cT"].as_i64()).unwrap_or_default() });
        }
    }
}

// ---------------------------------------------------------- liquidations

pub use liquidations::LIQUIDATIONS;

/// Its public liquidation stream (see feed): one subscription naming each
/// perpetual, sizes in contracts, so the sizes are fetched first.
mod liquidations {
    use serde_json::json;

    use crate::feed::{hit, int, number, secs, value, Hit, LiquidationFeed, Lookup, Prepare};

    pub const LIQUIDATIONS: LiquidationFeed = LiquidationFeed {
        ping: Some((|| "{\"event\":\"ping\"}".into(), secs(20))),
        silence: secs(90),
        prepare: Some(Prepare { url: "https://api.poloniex.com/v3/market/allInstruments", read: |v, lookup| lookup.sizes = sizes(v) }),
        ..LiquidationFeed::new("poloniex-perp", "wss://ws.poloniex.com/ws/v3/public", subscribe, parse)
    };

    /// Every perpetual it lists (it refuses `all`): the names the sizes were read for.
    fn subscribe(_: &[String], lookup: &Lookup) -> Vec<String> {
        let mut symbols: Vec<&String> = lookup.sizes.keys().collect();
        symbols.sort();
        vec![json!({ "event": "subscribe", "channel": ["liquidation_orders"], "symbols": symbols }).to_string()]
    }

    /// `liquidation_orders`: `side` is the forced order's, so a `SELL` closes a
    /// long; `bkPx` the bankruptcy price, `sz` contracts. Named by coin.
    pub fn parse(text: &str, lookup: &Lookup) -> Vec<Hit> {
        let v = value(text);
        if v["channel"] != "liquidation_orders" {
            return Vec::new();
        }
        let mut out = Vec::new();
        for d in v["data"].as_array().into_iter().flatten() {
            let Some(symbol) = d["symbol"].as_str() else { continue };
            let (Some(coin), Some(&size)) = (symbol.strip_suffix("_USDT_PERP"), lookup.sizes.get(symbol)) else { continue };
            let side = d["side"].as_str().unwrap_or_default();
            out.extend(hit("poloniex-perp", coin, int(&d["uTime"]).or_else(|| int(&d["ts"])), number(&d["bkPx"]), number(&d["sz"]).map(|c| c * size), side.eq_ignore_ascii_case("sell")));
        }
        out
    }

    fn sizes(v: &serde_json::Value) -> std::collections::HashMap<String, f64> {
        v["data"].as_array().into_iter().flatten().filter(|c| c["status"] == "OPEN").filter_map(|c| Some((c["symbol"].as_str()?.to_string(), number(&c["ctVal"])?))).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::feed::{Hit, Lookup, Print};

    // Captured 2026-12-08, trimmed.
    #[test]
    fn spot_markets_with_their_tickers() {
        let list = r#"[{"symbol":"BTC_USDT","baseCurrencyName":"BTC","quoteCurrencyName":"USDT","state":"NORMAL","symbolTradeLimit":{"symbol":"BTC_USDT","priceScale":2}},{"symbol":"OLD_USDT","baseCurrencyName":"OLD","quoteCurrencyName":"USDT","state":"PAUSE","symbolTradeLimit":{"priceScale":4}}]"#;
        let tickers = r#"[{"symbol":"BTC_USDT","close":"46651.94","amount":"364240263.68074587","dailyChange":"-0.0274"}]"#;
        let p = parse_spot(list, Some(tickers)).unwrap();
        assert_eq!(p.iter().map(|p| p.market.as_str()).collect::<Vec<_>>(), ["poloniex-spot:BTCUSDT"]);
        assert_eq!((p[0].native.as_deref(), p[0].price_decimals, p[0].last_price, p[0].change_pct), (Some("BTC_USDT"), Some(2), Some(46651.94), Some(-2.74)));
    }

    #[test]
    fn perpetuals_with_their_tickers() {
        let list = r#"{"code":200,"msg":"Success","data":[{"symbol":"BTC_USDT_PERP","bCcy":"BTC","qCcy":"USDT","tSz":"0.01","ctVal":"0.001","status":"OPEN"},{"symbol":"OLD_USDT_PERP","bCcy":"OLD","qCcy":"USDT","tSz":"0.1","ctVal":"1","status":"CLOSE"}]}"#;
        let tickers = r#"{"code":200,"msg":"Success","data":[{"s":"BTC_USDT_PERP","c":"46582.24","amt":"3497164.68202","dC":"-0.0291"}]}"#;
        let p = parse_perps(list, Some(tickers)).unwrap();
        assert_eq!(p.iter().map(|p| p.market.as_str()).collect::<Vec<_>>(), ["poloniex-perp:BTCUSDT"]);
        assert_eq!((p[0].native.as_deref(), p[0].price_decimals, p[0].last_price), (Some("BTC_USDT_PERP"), Some(2), Some(46582.24)));
        assert_eq!(contract_sizes(list).get("BTC_USDT_PERP"), Some(&0.001));
    }

    #[test]
    fn trades_on_spot_and_perpetuals() {
        let spot: Value = serde_json::from_str(r#"{"channel":"trades","data":[{"symbol":"BTC_USDT","amount":"2333.64","quantity":"0.050017","takerSide":"sell","createTime":1796744323971,"price":"46656.98","id":"261494788","ts":1796744323979}]}"#).unwrap();
        let perp: Value = serde_json::from_str(r#"{"channel":"trades","data":[{"id":111014992,"ts":1796744337400,"s":"BTC_USDT_PERP","px":"46613.97","qty":"1","amt":"46.61397","side":"buy","cT":1796744337394}]}"#).unwrap();
        let mut out = Vec::new();
        (TRADES.read)(Venue::PoloniexSpot, &spot, &mut out);
        (TRADES.read)(Venue::PoloniexPerp, &perp, &mut out);
        assert_eq!(out, [Print { symbol: "BTC_USDT", price: 46656.98, qty: 0.050017, buy: false, at: 1796744323971 }, Print { symbol: "BTC_USDT_PERP", price: 46613.97, qty: 1.0, buy: true, at: 1796744337394 }]);
    }

    // The REST list's shape (`/v3/market/liquidationOrder`), as the socket's documentation gives it.
    #[test]
    fn liquidations_in_coins_and_a_sell_is_a_long() {
        let lookup = Lookup { sizes: HashMap::from([("BTC_USDT_PERP".to_string(), 0.001)]), ..Lookup::default() };
        let frame = r#"{"channel":"liquidation_orders","data":[{"symbol":"BTC_USDT_PERP","posSide":"BOTH","side":"BUY","sz":"3","bkPx":"46770.5","uTime":"1796741106100"},{"symbol":"BTC_USDT_PERP","side":"SELL","sz":"1","bkPx":"46500","uTime":"1796741106200"}]}"#;
        let hits = (LIQUIDATIONS.parse)(frame, &lookup);
        assert_eq!(hits[0], Hit { venue: "poloniex-perp", symbol: "BTC".into(), time: 1796741106100, price: 46770.5, qty: 0.003, long: false });
        assert!(hits[1].long, "a forced sell closes a long");
        assert!((LIQUIDATIONS.parse)(r#"{"event":"pong"}"#, &lookup).is_empty());
        assert!((LIQUIDATIONS.subscribe)(&[], &lookup)[0].contains("\"BTC_USDT_PERP\""));
    }
}


// ---------------------------------------------------------------- candles

/// Bars one candle request returns at most.
pub const MAX_CANDLES: u32 = 500;

/// The bars of `symbol` (`BTC_USDT`, `BTC_USDT_PERP`) opening in `[from, to]`.
pub fn klines_url(venue: Venue, symbol: &str, interval: tradoor_core::Interval, from: i64, to: i64) -> Option<String> {
    use tradoor_core::Interval as I;
    let name = match interval {
        I::M1 => "MINUTE_1",
        I::M5 => "MINUTE_5",
        I::M15 => "MINUTE_15",
        I::M30 => "MINUTE_30",
        I::H1 => "HOUR_1",
        I::H4 => "HOUR_4",
        I::D1 => "DAY_1",
        _ => return None,
    };
    Some(if venue == Venue::PoloniexPerp {
        format!("https://api.poloniex.com/v3/market/candles?symbol={symbol}&interval={name}&limit={MAX_CANDLES}&sTime={from}&eTime={to}")
    } else {
        format!("https://api.poloniex.com/markets/{symbol}/candles?interval={name}&limit={MAX_CANDLES}&startTime={from}&endTime={to}")
    })
}

/// Spot `[[low, high, open, close, turnover, coins, .., start(12)]]`; perpetuals
/// `{code, data: [[low, high, open, close, turnover, contracts, trades, start, end]]}`,
/// whose coins are the turnover over the close.
pub fn parse_klines(venue: Venue, body: &str) -> Result<Vec<crate::OwnedKline>, VenueError> {
    use crate::kline::{bar, coins, coins_of, int, read_rows, refused};
    let v: Value = serde_json::from_str(body)?;
    if venue == Venue::PoloniexPerp {
        if v["code"].as_i64() != Some(200) {
            return Err(refused(v["msg"].as_str().unwrap_or("Poloniex refused the candle request")));
        }
        return read_rows(v["data"].as_array(), "poloniex futures candles", |k| bar(int(&k[7])?, &k[2], &k[1], &k[0], &k[3], coins_of(&k[4], &k[3])));
    }
    if !v.is_array() {
        return Err(refused(v["message"].as_str().unwrap_or("Poloniex refused the candle request")));
    }
    read_rows(v.as_array(), "poloniex candles", |k| bar(int(&k[12])?, &k[2], &k[1], &k[0], &k[3], coins(&k[5])))
}
