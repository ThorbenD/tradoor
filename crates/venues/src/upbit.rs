//! Upbit spot, and Bithumb's, which speaks the same API: markets named
//! `KRW-BTC`, quote first, in won, bitcoin and USDT. Its REST answers a page
//! and its socket sends trades and the book with the `SIMPLE` field names.

use std::collections::HashMap;

use serde_json::Value;

use crate::catalog::{num, product, unique, Product};
use crate::{shape, Venue, VenueError};

pub fn markets_url() -> String {
    "https://api.upbit.com/v1/market/all".into()
}

pub fn tickers_url() -> String {
    "https://api.upbit.com/v1/ticker/all?quote_currencies=KRW,BTC,USDT".into()
}

/// Upbit's and Bithumb's market list: `[{"market":"KRW-BTC",…}]`.
pub(crate) fn markets(body: &str) -> Result<Vec<(String, String, String)>, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    let list = v.as_array().ok_or_else(|| shape("upbit markets"))?;
    Ok(list
        .iter()
        .filter_map(|m| {
            let native = m["market"].as_str()?;
            let (quote, base) = native.split_once('-')?;
            Some((base.to_string(), quote.to_string(), native.to_string()))
        })
        .collect())
}

/// Every market, with the ticker table's last price, signed 24h change (a
/// fraction) and 24h turnover in the quote.
pub fn parse_spot(list: &str, tickers: Option<&str>) -> Result<Vec<Product>, VenueError> {
    let stats: HashMap<String, Value> = match tickers.map(serde_json::from_str::<Value>) {
        Some(Ok(Value::Array(rows))) => rows.into_iter().filter_map(|r| Some((r["market"].as_str()?.to_string(), r))).collect(),
        _ => HashMap::new(),
    };
    let products = markets(list)?
        .iter()
        .filter_map(|(base, quote, native)| {
            let t = stats.get(native);
            let change = t.and_then(|t| num(t.get("signed_change_rate"))).map(|r| r * 100.0);
            product(Venue::UpbitSpot, base, quote, native, None, t.and_then(|t| num(t.get("acc_trade_price_24h"))), t.and_then(|t| num(t.get("trade_price"))), change)
        })
        .collect();
    Ok(unique(products))
}

// ---------------------------------------------------------------- trades

pub use trades::TRADES;
/// What Bithumb, which speaks as Upbit does, borrows.
pub(crate) use trades as trades_as_upbit;

/// Its public trade stream (see feed): addresses, frames, and the trade read from one.
pub(crate) mod trades {
    use serde_json::Value;

    use crate::feed::{no_reply, num, quoted, Print, TradeFeed};
    use crate::Venue;

    pub const TRADES: TradeFeed = TradeFeed { urls, subscribe, ping, reply: no_reply, gzipped: false, most_symbols: usize::MAX, read };

    fn urls(_: Venue) -> &'static [&'static str] {
        &["wss://api.upbit.com/websocket/v1"]
    }

    /// One frame names every market; the ticket is any name.
    pub fn subscribe(_: Venue, symbols: &[String]) -> Vec<String> {
        vec![format!("[{{\"ticket\":\"tradoor\"}},{{\"type\":\"trade\",\"codes\":[{}]}},{{\"format\":\"SIMPLE\"}}]", quoted(symbols))]
    }

    /// A socket quiet for two minutes is closed; the text `PING` is answered.
    pub fn ping(_: Venue) -> Option<String> {
        Some("PING".into())
    }

    /// `ab` is the taker's side: `BID` bought.
    pub fn read<'a>(_: Venue, frame: &'a Value, into: &mut Vec<Print<'a>>) {
        if frame["ty"] != "trade" {
            return;
        }
        let (Some(symbol), Some(price), Some(qty)) = (frame["cd"].as_str(), num(&frame["tp"]), num(&frame["tv"])) else { return };
        into.push(Print { symbol, price, qty, buy: frame["ab"] == "BID", at: frame["ttms"].as_i64().unwrap_or_default() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::Print;

    // Captured 2026-12-08, trimmed.
    #[test]
    fn markets_quote_first_with_the_ticker_table() {
        let list = r#"[{"market":"KRW-BTC","korean_name":"비트코인","english_name":"Bitcoin"},{"market":"BTC-ETH","english_name":"Ethereum"},{"market":"USDT-BTC","english_name":"Bitcoin"}]"#;
        let tickers = r#"[{"market":"KRW-BTC","trade_price":64101000.00000000,"signed_change_rate":-0.0016820072,"acc_trade_price_24h":211999466633.83325,"opening_price":64251000.00000000}]"#;
        let p = parse_spot(list, Some(tickers)).unwrap();
        assert_eq!(p.iter().map(|p| p.market.as_str()).collect::<Vec<_>>(), ["upbit-spot:BTCKRW", "upbit-spot:ETHBTC", "upbit-spot:BTCUSDT"]);
        assert_eq!((p[0].native.as_deref(), p[0].last_price, p[0].quote_volume_24h), (Some("KRW-BTC"), Some(64101000.0), Some(211999466633.83325)));
        assert!((p[0].change_pct.unwrap() + 0.1682).abs() < 1e-3);
        assert!(parse_spot("{}", None).is_err());
    }

    #[test]
    fn a_bid_is_a_buy() {
        let frame: Value = serde_json::from_str(r#"{"ty":"trade","cd":"KRW-BTC","tms":1796727562796,"ttms":1796727562757,"tp":64180000.00000000,"tv":0.00155777,"ab":"BID","st":"REALTIME"}"#).unwrap();
        let mut out = Vec::new();
        (TRADES.read)(Venue::UpbitSpot, &frame, &mut out);
        assert_eq!(out, [Print { symbol: "KRW-BTC", price: 64180000.0, qty: 0.00155777, buy: true, at: 1796727562757 }]);
        assert_eq!((TRADES.subscribe)(Venue::UpbitSpot, &["KRW-BTC".into()]), [r#"[{"ticket":"tradoor"},{"type":"trade","codes":["KRW-BTC"]},{"format":"SIMPLE"}]"#]);
    }
}


// ---------------------------------------------------------------- candles

/// Bars one candle request returns at most.
pub const MAX_CANDLES: u32 = 200;

/// The bars of `market` (`KRW-BTC`) up to `to`, newest first, at Upbit
/// (`api.upbit.com`) or Bithumb (`api.bithumb.com`), which asks in Korean time.
/// Bithumb's days and four hours open at midnight in Seoul, off tradoor's UTC
/// bars, so there they are rolled up from minutes instead.
pub fn klines_url(host: &str, market: &str, interval: tradoor_core::Interval, to: i64) -> Option<String> {
    use tradoor_core::Interval as I;
    let korean = host == "api.bithumb.com";
    let name = match interval {
        I::M1 => "minutes/1",
        I::M5 => "minutes/5",
        I::M15 => "minutes/15",
        I::M30 => "minutes/30",
        I::H1 => "minutes/60",
        I::H4 if !korean => "minutes/240",
        I::D1 if !korean => "days",
        _ => return None,
    };
    // A second past the last bar wanted: `to` is where the page stops, not included.
    let at = to + if korean { 9 * 3_600_000 } else { 0 };
    let stamp = format!("{}:01", tradoor_core::time::iso_minute(at).replace(' ', "T"));
    Some(format!("https://{host}/v1/candles/{name}?market={market}&count={MAX_CANDLES}&to={stamp}"))
}

/// `[{candle_date_time_utc, opening_price, high_price, low_price, trade_price, candle_acc_trade_volume}]`.
pub fn parse_klines(body: &str) -> Result<Vec<crate::OwnedKline>, VenueError> {
    use crate::kline::{bar, coins, read_rows, refused};
    let v: Value = serde_json::from_str(body)?;
    if let Some(e) = v.get("error") {
        return Err(refused(e["message"].as_str().unwrap_or("the exchange refused the candle request").to_string()));
    }
    read_rows(v.as_array(), "upbit candles", |k| bar(tradoor_core::time::parse_iso(k["candle_date_time_utc"].as_str()?)?, &k["opening_price"], &k["high_price"], &k["low_price"], &k["trade_price"], coins(&k["candle_acc_trade_volume"])))
}
