//! Hyperliquid perpetuals, priced in USD and settled in USDC.
//!
//! Coins are named alone — `BTC`, or `kPEPE` for a thousand PEPE — and are
//! `hyperliquid-perp:BTCUSD` and `hyperliquid-perp:1000PEPEUSD` here. Beside
//! them, the perpetuals trade.xyz deploys on Hyperliquid (HIP-3) — US stocks
//! and indices, commodities, currencies — named with their deployer's prefix,
//! `xyz:SP500`, and `hyperliquid-perp:SP500USD` here: the same API, candles
//! and streams, asked for by that name.

use serde_json::Value;

use tradoor_core::Interval;

use crate::catalog::{change, num, product, unique, Product};
use crate::kline::OwnedKline;
use crate::{shape, Venue, VenueError};

pub const INFO: &str = "https://api.hyperliquid.xyz/info";
/// The body `INFO` is POSTed for the perpetuals and their 24h figures.
pub const META_AND_CTXS: &str = r#"{"type":"metaAndAssetCtxs"}"#;
/// The same for trade.xyz's perpetuals.
pub const XYZ_META_AND_CTXS: &str = r#"{"type":"metaAndAssetCtxs","dex":"xyz"}"#;

/// What trade.xyz's index perpetuals follow, for the search to say.
fn xyz_name(base: &str) -> String {
    let what = match base {
        "SP500" => "S&P 500",
        "XYZ100" => "Nasdaq-100",
        "JP225" => "Nikkei 225",
        "KR200" => "KOSPI 200",
        "DXY" => "US Dollar Index",
        other => other,
    };
    format!("{what} · trade.xyz")
}

/// `kPEPE` → `1000PEPE`, the multiplier other exchanges put in front.
pub fn base_of(name: &str) -> String {
    match name.strip_prefix('k') {
        Some(rest) if rest.chars().next().is_some_and(|c| c.is_ascii_uppercase()) => format!("1000{rest}"),
        _ => name.to_string(),
    }
}

/// Listed perpetuals: the coins, then trade.xyz's where its answer came. Prices
/// carry up to six decimals less the size decimals.
pub fn parse_products(body: &str, xyz: Option<&str>) -> Result<Vec<Product>, VenueError> {
    let mut list = parse_universe(body)?;
    // trade.xyz's own list is a nicety: without it the coins still list.
    list.extend(xyz.and_then(|b| parse_universe(b).ok()).unwrap_or_default());
    Ok(unique(list))
}

fn parse_universe(body: &str) -> Result<Vec<Product>, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    let universe = v[0]["universe"].as_array().ok_or_else(|| shape("hyperliquid universe"))?;
    let ctxs = v[1].as_array().ok_or_else(|| shape("hyperliquid contexts"))?;
    Ok(universe
        .iter()
        .zip(ctxs)
        .filter(|(u, _)| u["isDelisted"] != true)
        .filter_map(|(u, c)| {
            let name = u["name"].as_str()?;
            let decimals = u["szDecimals"].as_u64().map(|s| 6u8.saturating_sub(s as u8));
            let (last, volume) = (num(c.get("markPx")), num(c.get("dayNtlVlm")));
            let Some((_, base)) = name.split_once(':') else {
                return product(Venue::HyperliquidPerp, &base_of(name), "USD", name, decimals, volume, last, change(num(c.get("prevDayPx")), last));
            };
            // A deployer's market nobody trades has no candles to draw: listed, it would chart nothing.
            volume.filter(|v| *v > 0.0)?;
            let mut p = product(Venue::HyperliquidPerp, base, "USD", name, decimals, volume, last, change(num(c.get("prevDayPx")), last))?;
            p.name = Some(xyz_name(base));
            p.class = Some(crate::catalog::tradfi_class(base, "USD", "stock"));
            Some(p)
        })
        .collect())
}

/// Bars one candle request returns at most.
pub const MAX_CANDLES: u32 = 5000;

/// Hyperliquid's name for a bar length, where it has one.
pub fn candle_interval(interval: Interval) -> Option<&'static str> {
    match interval {
        Interval::M1 | Interval::M5 | Interval::M15 | Interval::M30 | Interval::H1 | Interval::H2 | Interval::H4 | Interval::H12 | Interval::D1 | Interval::Mo1 => Some(interval.as_str()),
        Interval::H6 | Interval::W1 | Interval::S1 => None,
    }
}

/// The body to POST to `INFO` for `limit` bars of `coin` up to `end`.
pub fn candles_body(coin: &str, interval: Interval, end: i64, limit: u32) -> Option<String> {
    let name = candle_interval(interval)?;
    let start = end - i64::from(limit.min(MAX_CANDLES)) * interval.ms()?;
    Some(serde_json::json!({ "type": "candleSnapshot", "req": { "coin": coin, "interval": name, "startTime": start, "endTime": end } }).to_string())
}

/// Bars `{t, o, h, l, c, v, n, …}`, returned oldest first.
pub fn parse_klines(body: &str) -> Result<Vec<OwnedKline>, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    let list = v.as_array().ok_or_else(|| shape("hyperliquid candles"))?;
    let mut out = list
        .iter()
        .map(|k| {
            let s = |key: &str| k[key].as_str().map(str::to_string).ok_or_else(|| shape(format!("hyperliquid candle {key}")));
            Ok(OwnedKline { open_time: k["t"].as_i64().ok_or_else(|| shape("hyperliquid candle t"))?, open: s("o")?, high: s("h")?, low: s("l")?, close: s("c")?, volume: s("v")?, quote_volume: None, taker_buy_volume: None, trades: k["n"].as_u64() })
        })
        .collect::<Result<Vec<_>, VenueError>>()?;
    out.sort_by_key(|k| k.open_time);
    Ok(out)
}


// ---------------------------------------------------------------- trades

pub use trades::TRADES;

/// Its public trade stream (see feed): addresses, frames, and the trade read from one.
mod trades {
    use serde_json::Value;

    use crate::feed::{no_reply, num, Print, TradeFeed};
    use crate::Venue;

    pub const TRADES: TradeFeed = TradeFeed { urls, subscribe, ping, reply: no_reply, gzipped: false, most_symbols: usize::MAX, read };

    fn urls(_: Venue) -> &'static [&'static str] {
        &["wss://api.hyperliquid.xyz/ws"]
    }

    /// One subscription a market.
    fn subscribe(_: Venue, symbols: &[String]) -> Vec<String> {
        symbols.iter().map(|s| format!("{{\"method\":\"subscribe\",\"subscription\":{{\"type\":\"trades\",\"coin\":\"{s}\"}}}}")).collect()
    }

    fn ping(_: Venue) -> Option<String> {
        Some("{\"method\":\"ping\"}".to_string())
    }

    fn read<'a>(_: Venue, frame: &'a Value, into: &mut Vec<Print<'a>>) {
        if frame["channel"] != "trades" {
            return;
        }
        let Some(rows) = frame["data"].as_array() else { return };
        for r in rows {
            let (Some(symbol), Some(price), Some(qty)) = (r["coin"].as_str(), num(&r["px"]), num(&r["sz"])) else { continue };
            // `B` is the aggressor buying, `A` taking the ask away.
            into.push(Print { symbol, price, qty, buy: r["side"] == "B", at: r["time"].as_i64().unwrap_or_default() });
        }
    }
}

// ---------------------------------------------------------------- liquidations

pub use liquidations::{fills_at, liquidation_hits, liquidation_subscribe, taker_orders, TakerOrder, LIQUIDATION_VENUE, LIQUIDATOR};

/// Hyperliquid publishes no liquidation stream, but every account's fills are
/// public and a liquidation is marked on the fills it made. A position closed
/// on the book is a market order from the liquidated account, so it is the
/// taker of the trades: the large takers on the trade stream are asked after.
/// What the book cannot take, the liquidator vault takes over, and its fills
/// stream as they happen.
mod liquidations {
    use std::collections::HashMap;

    use serde_json::Value;

    use crate::feed::{num, Hit};

    pub const LIQUIDATION_VENUE: &str = "hyperliquid-perp";

    /// The liquidator vault, under HLP (its `childAddresses`).
    pub const LIQUIDATOR: &str = "0x2e3d94f0562703b25c83308a05046ddaf9a8dd14";

    /// The coins' trades and the vault's fills, on one socket.
    pub fn liquidation_subscribe(coins: &[&str]) -> Vec<String> {
        let mut frames: Vec<String> = coins.iter().map(|c| format!("{{\"method\":\"subscribe\",\"subscription\":{{\"type\":\"trades\",\"coin\":\"{c}\"}}}}")).collect();
        frames.push(format!("{{\"method\":\"subscribe\",\"subscription\":{{\"type\":\"userFills\",\"user\":\"{LIQUIDATOR}\"}}}}"));
        frames
    }

    /// One taker's order as the trade stream shows it: its fills share the
    /// coin, the taker and the time.
    #[derive(Debug, Clone, PartialEq)]
    pub struct TakerOrder {
        pub coin: String,
        pub taker: String,
        pub time: i64,
        pub usd: f64,
    }

    /// A trade frame's fills summed by order; `users` is buyer then seller.
    pub fn taker_orders(frame: &Value) -> Vec<TakerOrder> {
        let mut out: Vec<TakerOrder> = Vec::new();
        if frame["channel"] != "trades" {
            return out;
        }
        for r in frame["data"].as_array().into_iter().flatten() {
            let taker = &r["users"][if r["side"] == "B" { 0 } else { 1 }];
            let (Some(coin), Some(taker), Some(time), Some(px), Some(sz)) = (r["coin"].as_str(), taker.as_str(), r["time"].as_i64(), num(&r["px"]), num(&r["sz"])) else { continue };
            match out.iter_mut().find(|o| o.time == time && o.taker == taker && o.coin == coin) {
                Some(o) => o.usd += px * sz,
                None => out.push(TakerOrder { coin: coin.into(), taker: taker.into(), time, usd: px * sz }),
            }
        }
        out
    }

    /// The info request for one account's fills at one moment.
    pub fn fills_at(user: &str, time: i64) -> String {
        format!("{{\"type\":\"userFillsByTime\",\"user\":\"{user}\",\"startTime\":{time},\"endTime\":{time}}}")
    }

    /// The liquidations among fills, one hit per coin and moment: size summed,
    /// price averaged by size. `taker` keeps only fills that crossed the book
    /// (the account's own close-out); the vault's are not. A list of fills, or
    /// a `userFills` frame, whose first snapshot is history and passed over.
    pub fn liquidation_hits(body: &Value, taker: bool) -> Vec<Hit> {
        let fills = if body["channel"] == "userFills" {
            if body["data"]["isSnapshot"] == true {
                return Vec::new();
            }
            &body["data"]["fills"]
        } else {
            body
        };
        let mut sums: HashMap<(String, i64), (f64, f64, bool)> = HashMap::new();
        let mut order = Vec::new();
        for f in fills.as_array().into_iter().flatten() {
            if f["liquidation"].is_null() || (taker && f["crossed"] != true) {
                continue;
            }
            let (Some(coin), Some(time), Some(px), Some(sz)) = (f["coin"].as_str(), f["time"].as_i64(), num(&f["px"]), num(&f["sz"])) else { continue };
            // "Close Long", "Liquidated Isolated Long": a long closed out.
            let long = f["dir"].as_str().is_some_and(|d| d.ends_with("Long"));
            let key = (coin.to_string(), time);
            let e = sums.entry(key.clone()).or_insert_with(|| {
                order.push(key);
                (0.0, 0.0, long)
            });
            e.0 += sz;
            e.1 += px * sz;
        }
        order
            .into_iter()
            .filter_map(|key| {
                let (qty, cost, long) = sums[&key];
                (qty > 0.0).then(|| Hit { venue: LIQUIDATION_VENUE, symbol: key.0, time: key.1, price: cost / qty, qty, long })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Captured 2026-09-23, trimmed.
    #[test]
    fn coins_become_usd_markets() {
        let body = r#"[{"universe":[{"szDecimals":5,"name":"BTC","maxLeverage":40},{"szDecimals":0,"name":"kPEPE","maxLeverage":10},{"szDecimals":1,"name":"MATIC","isDelisted":true}]},
            [{"markPx":"86882.0","prevDayPx":"85262.0","dayNtlVlm":"2758297422.27"},{"markPx":"0.009","prevDayPx":"0.009","dayNtlVlm":"1"},{"markPx":"0.3"}]]"#;
        let p = parse_products(body, None).unwrap();
        assert_eq!(p.iter().map(|p| p.market.as_str()).collect::<Vec<_>>(), ["hyperliquid-perp:BTCUSD", "hyperliquid-perp:1000PEPEUSD"]);
        assert_eq!((p[0].native.as_deref(), p[0].price_decimals), (Some("BTC"), Some(1)));
        assert_eq!(p[1].native.as_deref(), Some("kPEPE"));
        assert_eq!(base_of("kSHIB"), "1000SHIB");
        assert_eq!(base_of("kas"), "kas");
    }

    #[test]
    fn trade_xyz_s_markets_list_after_the_coins() {
        let coins = r#"[{"universe":[{"szDecimals":5,"name":"BTC"}]},[{"markPx":"86882.0","prevDayPx":"85262.0","dayNtlVlm":"2758297422.27"}]]"#;
        let xyz = r#"[{"universe":[{"szDecimals":4,"name":"xyz:SP500"},{"szDecimals":2,"name":"xyz:VIX"}]},
            [{"markPx":"7660.7","prevDayPx":"7755.3","dayNtlVlm":"253422410.2"},{"markPx":"20.0","prevDayPx":"20.0","dayNtlVlm":"0.0"}]]"#;
        let p = parse_products(coins, Some(xyz)).unwrap();
        assert_eq!(p.iter().map(|p| p.market.as_str()).collect::<Vec<_>>(), ["hyperliquid-perp:BTCUSD", "hyperliquid-perp:SP500USD"], "a market nobody trades is left out");
        assert_eq!((p[1].native.as_deref(), p[1].base.as_str(), p[1].name.as_deref()), (Some("xyz:SP500"), "SP500", Some("S&P 500 · trade.xyz")));
        assert_eq!(parse_products(coins, Some("not json")).unwrap().len(), 1, "the coins without trade.xyz");
    }
    #[test]
    fn candles_read_oldest_first() {
        let body = r#"[{"t":1796368500000,"T":1796369399999,"s":"BTC","i":"15m","o":"51047.0","c":"51385.0","h":"51486.0","l":"51047.0","v":"1155.90219","n":8247},{"t":1796367600000,"T":1796368499999,"s":"BTC","i":"15m","o":"51464.0","c":"51045.0","h":"51464.0","l":"51000.0","v":"2036.56253","n":13856}]"#;
        let k = parse_klines(body).unwrap();
        assert_eq!(k.iter().map(|k| k.open_time).collect::<Vec<_>>(), [1796367600000, 1796368500000]);
        assert_eq!((k[1].close.as_str(), k[1].volume.as_str(), k[1].trades), ("51385.0", "1155.90219", Some(8247)));
        assert!(parse_klines(r#"{"error":"bad"}"#).is_err());
        let body: serde_json::Value = serde_json::from_str(&candles_body("BTC", Interval::M15, 1_800_000, 2).unwrap()).unwrap();
        assert_eq!(body["req"]["startTime"], 0);
        assert_eq!(candle_interval(Interval::W1), None);
    }


    // Captured 2026-12-09, trimmed: a long closed on the book in one order, and the vault's fills.
    #[test]
    fn liquidations_are_read_from_fills() {
        let fills: Value = serde_json::from_str(r#"[
            {"coin":"PURR","px":"0.04","sz":"100.0","side":"A","time":5,"dir":"Close Long","crossed":true,"liquidation":{"liquidatedUser":"0xdf","markPx":"0.056","method":"market"}},
            {"coin":"PURR","px":"0.05","sz":"300.0","side":"A","time":5,"dir":"Close Long","crossed":true,"liquidation":{"liquidatedUser":"0xdf","markPx":"0.056","method":"market"}},
            {"coin":"PURR","px":"0.05","sz":"9.0","side":"A","time":5,"dir":"Close Long","crossed":true},
            {"coin":"PURR","px":"0.05","sz":"7.0","side":"A","time":5,"dir":"Liquidated Isolated Long","crossed":false,"liquidation":{"method":"backstop","markPx":"0.05"}}]"#).unwrap();
        let hits = liquidation_hits(&fills, true);
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].symbol.as_str(), hits[0].time, hits[0].qty, hits[0].long), ("PURR", 5, 400.0, true));
        assert!((hits[0].price - 0.0475).abs() < 1e-12);

        let snapshot: Value = serde_json::from_str(r#"{"channel":"userFills","data":{"isSnapshot":true,"user":"0x2e","fills":[{"coin":"ZETA","px":"0.04","sz":"1","time":1,"dir":"Liquidated Isolated Long","crossed":false,"liquidation":{"method":"backstop"}}]}}"#).unwrap();
        assert!(liquidation_hits(&snapshot, false).is_empty());
        let vault: Value = serde_json::from_str(r#"{"channel":"userFills","data":{"user":"0x2e","fills":[{"coin":"SOL","px":"60.0","sz":"10","time":2,"dir":"Liquidated Isolated Short","crossed":false,"liquidation":{"method":"backstop"}}]}}"#).unwrap();
        let hits = liquidation_hits(&vault, false);
        assert_eq!((hits[0].symbol.as_str(), hits[0].price, hits[0].qty, hits[0].long), ("SOL", 60.0, 10.0, false));
    }

    #[test]
    fn a_trade_frame_sums_by_taker_order() {
        let frame: Value = serde_json::from_str(r#"{"channel":"trades","data":[
            {"coin":"BTC","side":"A","px":"100.0","sz":"1","time":9,"users":["0xbuyer1","0xseller"]},
            {"coin":"BTC","side":"A","px":"99.0","sz":"2","time":9,"users":["0xbuyer2","0xseller"]},
            {"coin":"BTC","side":"B","px":"101.0","sz":"1","time":9,"users":["0xtaker","0xmaker"]}]}"#).unwrap();
        let orders = taker_orders(&frame);
        assert_eq!(orders, [TakerOrder { coin: "BTC".into(), taker: "0xseller".into(), time: 9, usd: 298.0 }, TakerOrder { coin: "BTC".into(), taker: "0xtaker".into(), time: 9, usd: 101.0 }]);
        assert_eq!(fills_at("0xa", 9), r#"{"type":"userFillsByTime","user":"0xa","startTime":9,"endTime":9}"#);
        assert_eq!(liquidation_subscribe(&["BTC"]).len(), 2);
    }
}
