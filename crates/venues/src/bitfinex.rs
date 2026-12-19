//! Bitfinex spot, named `tBTCUST` or `tAAVE:UST`, and perpetuals, `tBTCF0:USTF0`.
//! `UST` is its name for USDT, and it has a few short names of its own for coins.

use std::collections::HashMap;

use serde_json::Value;

use crate::catalog::{num, product, unique, Product};
use crate::{shape, Kind, Venue, VenueError};

pub const REST: &str = "https://api-pub.bitfinex.com/v2";

pub fn pairs_url(venue: Venue) -> String {
    format!("{REST}/conf/pub:list:pair:{}", if venue.kind() == Kind::Perp { "futures" } else { "exchange" })
}

pub fn tickers_url() -> String {
    format!("{REST}/tickers?symbols=ALL")
}

/// The coin's usual name, where Bitfinex's differs (its `pub:map:currency:sym`).
fn coin(name: &str) -> &str {
    match name {
        "ALG" => "ALGO",
        "ATO" => "ATOM",
        "DSH" => "DASH",
        "IOT" => "IOTA",
        "OPX" => "OP",
        "UDC" => "USDC",
        "UST" => "USDT",
        "WBT" => "WBTC",
        other => other,
    }
}

/// A pair's two sides: `AAVE:UST`, or six letters run together, `BTCUST`.
fn sides(pair: &str) -> Option<(&str, &str)> {
    pair.split_once(':').or_else(|| (pair.len() == 6).then(|| pair.split_at(3)))
}

/// Pairs in the dollar and USDT, and USDT perpetuals, with the day's stats from
/// the ticker table: `[symbol, bid, bidSize, ask, askSize, change, changeRelative,
/// last, volume, high, low]`, the volume in coins. Bitfinex publishes no tick:
/// it quotes five significant figures.
pub fn parse_products(venue: Venue, pairs: &str, tickers: Option<&str>) -> Result<Vec<Product>, VenueError> {
    let stats: HashMap<String, Value> = match tickers {
        Some(t) => serde_json::from_str::<Value>(t)?.as_array().map(|rows| rows.iter().filter_map(|r| Some((r[0].as_str()?.to_string(), r.clone()))).collect()).unwrap_or_default(),
        None => HashMap::new(),
    };
    let pairs: Value = serde_json::from_str(pairs)?;
    let list = pairs[0]
        .as_array()
        .ok_or_else(|| shape("bitfinex pairs"))?
        .iter()
        .filter_map(|p| {
            let pair = p.as_str()?;
            if pair.contains("TEST") {
                return None;
            }
            let (base, quote) = sides(pair)?;
            // A perpetual's sides end in F0: BTCF0:USTF0.
            let (base, quote) = if venue.kind() == Kind::Perp { (base.strip_suffix("F0")?, quote.strip_suffix("F0")?) } else { (base, quote) };
            let quote = coin(quote);
            if !matches!(quote, "USD" | "USDT") {
                return None;
            }
            let native = format!("t{pair}");
            let t = stats.get(&native);
            let last = t.and_then(|t| num(t.get(7)));
            let turnover = t.and_then(|t| num(t.get(8))).zip(last).map(|(v, l)| v * l);
            product(venue, coin(base), quote, &native, None, turnover, last, t.and_then(|t| num(t.get(6))).map(|c| c * 100.0))
        })
        .collect();
    Ok(unique(list))
}


// ---------------------------------------------------------------- trades

pub use trades::TRADES;

/// Its public trade stream (see feed): addresses, frames, and the trade read from one.
mod trades {
    use serde_json::Value;

    use crate::feed::{millis, no_ping, no_reply, num, Print, TradeFeed};
    use crate::Venue;

    /// Bitfinex allows 25 channels on a connection; a socket's frames are named
    /// back by the server's `Channels`, which leaves `{symbol, trade}`.
    pub const TRADES: TradeFeed = TradeFeed { urls, subscribe, ping: no_ping, reply: no_reply, gzipped: false, most_symbols: 25, read };

    fn urls(_: Venue) -> &'static [&'static str] {
        &["wss://api-pub.bitfinex.com/ws/2"]
    }

    fn subscribe(_: Venue, symbols: &[String]) -> Vec<String> {
        symbols.iter().map(|s| format!("{{\"event\":\"subscribe\",\"channel\":\"trades\",\"symbol\":\"{s}\"}}")).collect()
    }

    /// As `Channels` leaves it: `[id, time, amount, price]`, a negative amount a sale.
    fn read<'a>(_: Venue, frame: &'a Value, into: &mut Vec<Print<'a>>) {
        let t = &frame["trade"];
        let (Some(symbol), Some(price), Some(amount)) = (frame["symbol"].as_str(), num(&t[3]), t[2].as_f64()) else { return };
        into.push(Print { symbol, price, qty: amount.abs(), buy: amount > 0.0, at: millis(&t[1]) });
    }
}

// ---------------------------------------------------------- liquidations

pub use liquidations::LIQUIDATIONS;

/// Its public liquidation stream (see feed). One global feed for every market.
mod liquidations {
    use serde_json::{json, Value};

    use crate::feed::{Hit, Lookup, LiquidationFeed, number, int, value, hit, now_ms};

    pub const LIQUIDATIONS: LiquidationFeed = LiquidationFeed::new("bitfinex-perp", "wss://api-pub.bitfinex.com/ws/2", subscribe, parse);

    fn subscribe(_: &[String], _: &Lookup) -> Vec<String> {
        vec![json!({ "event": "subscribe", "channel": "status", "key": "liq:global" }).to_string()]
    }

    /// Bitfinex's global liquidation feed: `[chan, ["pos", id, mts, _, symbol,
    /// amount, basePrice, _, isMatch, isMarketSold, _, priceAcquired]]`, or a
    /// list of those. Only a position's first announcement counts; the snapshot
    /// sent on subscribing is older than a minute and left out. A positive amount
    /// was a long. Perpetuals are `tBTCF0:USTF0`.
    pub fn parse(text: &str, _: &Lookup) -> Vec<Hit> {
        let v = value(text);
        let Some(payload) = v.get(1) else { return Vec::new() };
        let rows: Vec<&Value> = match payload.get(0) {
            Some(Value::Array(_)) => payload.as_array().into_iter().flatten().collect(),
            Some(Value::String(_)) => vec![payload],
            _ => Vec::new(),
        };
        let now = now_ms();
        rows.into_iter()
            .filter(|a| a[0] == "pos" && !truthy(&a[8]) && !truthy(&a[10]) && !truthy(&a[11]))
            .filter_map(|a| {
                let coin = a[4].as_str()?.strip_prefix('t')?.strip_suffix("F0:USTF0")?;
                let amount = number(&a[5])?;
                let time = int(&a[2]).filter(|t| now - t < 60_000);
                hit("bitfinex-perp", coin, time, number(&a[6]), Some(amount.abs()), amount > 0.0)
            })
            .collect()
    }

    fn truthy(v: &Value) -> bool {
        !(v.is_null() || v == &json!(0) || v == &json!(false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Captured 2026-11-05, trimmed.
    const TICKERS: &str = r#"[["tBTCUST",80260,1.79,80272,3.48,1604,0.0203926,80260,1385.15,81522,78000],["tBTCF0:USTF0",80336,8.72,80350,5.9,1656,0.02104594,80341,648.86,81263,78054],["fUSD",0.0002,0.0002,120,19320535,0.0001,2,33853,0.00006,0.33,0.0002]]"#;

    #[test]
    fn spot_reads_both_spellings_and_usual_names() {
        let pairs = r#"[["AAVE:UST","ALGUSD","BTCUST","BTCEUR","ETHBTC","TESTBTC:TESTUSD","DOGE:BTC"]]"#;
        let p = parse_products(Venue::BitfinexSpot, pairs, Some(TICKERS)).unwrap();
        assert_eq!(p.iter().map(|p| p.market.as_str()).collect::<Vec<_>>(), ["bitfinex-spot:AAVEUSDT", "bitfinex-spot:ALGOUSD", "bitfinex-spot:BTCUSDT"]);
        assert_eq!((p[2].base.as_str(), p[2].quote.as_str(), p[2].native.as_deref(), p[2].last_price), ("BTC", "USDT", Some("tBTCUST"), Some(80260.0)));
        assert_eq!(p[0].native.as_deref(), Some("tAAVE:UST"));
        assert_eq!(p[2].quote_volume_24h, Some(1385.15 * 80260.0));
        assert!((p[2].change_pct.unwrap() - 2.03926).abs() < 1e-9);
    }

    #[test]
    fn perpetuals_lose_their_suffix_and_keep_usdt() {
        let pairs = r#"[["BTCF0:USTF0","ETHF0:BTCF0","ALGF0:USTF0","TESTBTCF0:TESTUSDTF0"]]"#;
        let p = parse_products(Venue::BitfinexPerp, pairs, Some(TICKERS)).unwrap();
        assert_eq!(p.iter().map(|p| p.market.as_str()).collect::<Vec<_>>(), ["bitfinex-perp:BTCUSDT", "bitfinex-perp:ALGOUSDT"]);
        assert_eq!((p[0].native.as_deref(), p[0].last_price), (Some("tBTCF0:USTF0"), Some(80341.0)));
        assert!(pairs_url(Venue::BitfinexPerp).ends_with("futures") && pairs_url(Venue::BitfinexSpot).ends_with("exchange"));
    }
}


// ---------------------------------------------------------------- candles

/// Bars one candle request returns at most.
pub const MAX_CANDLES: u32 = 10_000;

/// The bars of `native` (`tBTCUSD`, `tBTCF0:USTF0`) opening in `[from, to]`,
/// oldest first. Bitfinex has no 4-hour bars: those are rolled up from hours.
pub fn klines_url(native: &str, interval: tradoor_core::Interval, from: i64, to: i64) -> Option<String> {
    use tradoor_core::Interval as I;
    let name = match interval {
        I::M1 | I::M5 | I::M15 | I::M30 | I::H1 => interval.as_str(),
        I::D1 => "1D",
        _ => return None,
    };
    Some(format!("https://api-pub.bitfinex.com/v2/candles/trade:{name}:{native}/hist?limit={MAX_CANDLES}&start={from}&end={to}&sort=1"))
}

/// `[[mts, open, close, high, low, volume]]`; a minute nobody traded in has no row.
pub fn parse_klines(body: &str) -> Result<Vec<crate::OwnedKline>, VenueError> {
    use crate::kline::{bar, coins, int, read_rows, refused};
    let v: Value = serde_json::from_str(body)?;
    if v.get(0).and_then(Value::as_str) == Some("error") {
        return Err(refused(v.to_string()));
    }
    read_rows(v.as_array(), "bitfinex candles", |r| bar(int(&r[0])?, &r[1], &r[3], &r[4], &r[2], coins(&r[5])))
}
