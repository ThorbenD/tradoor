//! What every exchange module lays out for its public trade stream, so the
//! server's readers (the alert watcher, the flow collector) speak to every
//! exchange the same way: `trades(venue)` hands back the exchange's `TRADES`.
//! An exchange's own file holds its addresses, frames and reader beside its
//! catalogue parser; adding one is a `TradeFeed` there and an arm in `trades`.
//! Liquidations go the same way: a `LiquidationFeed` in the exchange's file,
//! listed in `LIQUIDATION_FEEDS`, which the server's collector follows.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::Value;

use crate::{aster, binance, bingx, bitfinex, bitget, bithumb, bitstamp, bitunix, blofin, bybit, coinbase, cryptocom, deribit, gate, hashkey, htx, hyperliquid, kraken, kucoin, lighter, mexc, nado, okx, poloniex, upbit, woofi, Exchange, Venue};

/// One trade as both readers need it: what it cost, how much, and whether the
/// aggressor was buying — the taker's side, which is what flow counts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Print<'a> {
    pub symbol: &'a str,
    pub price: f64,
    pub qty: f64,
    pub buy: bool,
    pub at: i64,
}

/// An exchange's public trades: where they come from, how to ask, how to read one.
pub struct TradeFeed {
    /// The public streams a venue's trades come on, best first. A venue with
    /// more than one is tried in turn: an address that answers but then says
    /// nothing is as useless as one that refuses, and which is which moves with
    /// the network — the page carries the same lists for the same reason.
    pub urls: fn(Venue) -> &'static [&'static str],
    /// What to send to ask for these markets' trades, in the exchange's own names.
    pub subscribe: fn(Venue, &[String]) -> Vec<String>,
    /// What keeps a socket open where the exchange asks for it, or shows it is
    /// still answering where a market may say nothing for minutes.
    pub ping: fn(Venue) -> Option<String>,
    /// The answer to a frame of the exchange's own, such as its ping.
    pub reply: fn(Venue, &str) -> Option<String>,
    /// Whether its frames arrive gzipped, as binary.
    pub gzipped: bool,
    /// Markets one socket can follow; the rest of a longer list would be refused.
    pub most_symbols: usize,
    /// The trades in one frame into `into`. Anything else — a subscription
    /// answer, a heartbeat — carries no trade and is skipped.
    pub read: for<'a> fn(Venue, &'a Value, &mut Vec<Print<'a>>),
}

/// For a `TradeFeed` that sends no ping, or answers none.
pub fn no_ping(_: Venue) -> Option<String> {
    None
}

pub fn no_reply(_: Venue, _: &str) -> Option<String> {
    None
}

/// The trade feed of `venue`'s exchange; none for an index, which nothing trades on.
pub fn trades(venue: Venue) -> Option<&'static TradeFeed> {
    Some(match venue.exchange() {
        Exchange::Binance => &binance::TRADES,
        Exchange::Bybit => &bybit::TRADES,
        Exchange::Okx => &okx::TRADES,
        Exchange::Bitget => &bitget::TRADES,
        Exchange::Hyperliquid => &hyperliquid::TRADES,
        Exchange::Kraken => &kraken::TRADES,
        Exchange::Lighter => &lighter::TRADES,
        Exchange::Gate => &gate::TRADES,
        Exchange::Aster => &aster::TRADES,
        Exchange::Htx => &htx::TRADES,
        Exchange::Bitfinex => &bitfinex::TRADES,
        Exchange::Deribit => &deribit::TRADES,
        Exchange::Coinbase => &coinbase::TRADES,
        Exchange::Bitstamp => &bitstamp::TRADES,
        Exchange::Bingx => &bingx::TRADES,
        Exchange::Blofin => &blofin::TRADES,
        Exchange::Bitunix => &bitunix::TRADES,
        Exchange::Upbit => &upbit::TRADES,
        Exchange::Bithumb => &bithumb::TRADES,
        Exchange::Kucoin => &kucoin::TRADES,
        Exchange::Cryptocom => &cryptocom::TRADES,
        Exchange::Hashkey => &hashkey::TRADES,
        Exchange::Mexc => &mexc::TRADES,
        Exchange::Woofi => &woofi::TRADES,
        Exchange::Poloniex => &poloniex::TRADES,
        Exchange::Nado => &nado::TRADES,
        Exchange::Index => return None,
    })
}

/// A time an exchange writes as a string of milliseconds, which Gate takes to six decimals.
pub fn millis(v: &Value) -> i64 {
    v.as_str().and_then(|t| t.parse::<f64>().ok()).map(|t| t as i64).or_else(|| v.as_i64()).unwrap_or_default()
}

/// A price or a size, from a number or a string; none unless finite and above 0.
pub fn num(v: &Value) -> Option<f64> {
    match v {
        Value::String(s) => s.parse().ok(),
        _ => v.as_f64(),
    }
    .filter(|p: &f64| p.is_finite() && *p > 0.0)
}

/// `"A","B"` for a list of names inside a JSON frame.
pub fn quoted(symbols: &[String]) -> String {
    symbols.iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(",")
}

/// `{"op":"subscribe","args":[…]}`, which OKX, Bybit, Bitget, BloFin and Bitunix take.
pub fn op_subscribe(args: impl IntoIterator<Item = String>) -> String {
    format!("{{\"op\":\"subscribe\",\"args\":[{}]}}", args.into_iter().collect::<Vec<_>>().join(","))
}

/// An address to POST to for a socket's address, which KuCoin hands out with
/// a token: `bullet:https://…`. The server's socket connector asks it first.
pub const BULLET: &str = "bullet:";

/// An address to open compressed (permessage-deflate), which Nado's socket
/// insists on: `deflate:wss://…`. The server's socket connector reads it.
pub const DEFLATE: &str = "deflate:";

/// Seconds since 1970, for the exchanges that want the time in a frame.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default()
}

// ---------------------------------------------------------------- liquidations

/// One position closed out, as every exchange's liquidation reader hands it back.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub venue: &'static str,
    pub symbol: String,
    /// Epoch milliseconds, as the exchange stamped it.
    pub time: i64,
    pub price: f64,
    pub qty: f64,
    /// A long position was closed out.
    pub long: bool,
}

/// What an exchange's stream needs looked up before it is subscribed to:
/// contract sizes, where a liquidation is counted in contracts, and Lighter's
/// market numbers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lookup {
    /// Coins per contract, by the exchange's symbol.
    pub sizes: HashMap<String, f64>,
    /// Lighter's market id by coin, and back.
    pub markets: HashMap<String, u32>,
}

/// A REST answer fetched before every connection, so a new listing is picked
/// up on the next reconnect.
#[derive(Clone, Copy)]
pub struct Prepare {
    pub url: &'static str,
    pub read: fn(&Value, &mut Lookup),
}

/// An exchange's public liquidation stream: where it is and how it speaks.
/// One socket carries every followed ticker.
#[derive(Clone, Copy)]
pub struct LiquidationFeed {
    pub id: &'static str,
    pub url: &'static str,
    pub subscribe: fn(&[String], &Lookup) -> Vec<String>,
    pub parse: fn(&str, &Lookup) -> Vec<Hit>,
    /// An answer the exchange expects to a frame of its own — its ping.
    pub reply: fn(&str) -> Option<String>,
    /// A frame to send this often, for exchanges that close a socket nobody talks on.
    pub ping: Option<(fn() -> String, Duration)>,
    /// Reconnect when not a single frame has arrived for this long.
    pub silence: Duration,
    pub prepare: Option<Prepare>,
    /// Frames arrive gzipped, as binary.
    pub gzip: bool,
}

impl LiquidationFeed {
    /// A stream that needs nothing but asking: no ping, no lookup, ten quiet minutes.
    pub const fn new(id: &'static str, url: &'static str, subscribe: fn(&[String], &Lookup) -> Vec<String>, parse: fn(&str, &Lookup) -> Vec<Hit>) -> Self {
        Self { id, url, subscribe, parse, reply: |_| None, ping: None, silence: secs(600), prepare: None, gzip: false }
    }
}

/// Every exchange with a public feed of its liquidations, Deribit and Kraken
/// through trade feeds that mark them. Hyperliquid publishes none; the server
/// reads its liquidations from its accounts' fills (hl_liquidations). Where a
/// feed carries every market, the hits are matched to the followed tickers by coin.
pub const LIQUIDATION_FEEDS: [&LiquidationFeed; 13] = [
    &binance::LIQUIDATIONS,
    &bybit::LIQUIDATIONS,
    &okx::LIQUIDATIONS,
    &bitget::LIQUIDATIONS,
    &gate::LIQUIDATIONS,
    &htx::LIQUIDATIONS,
    &bitfinex::LIQUIDATIONS,
    &lighter::LIQUIDATIONS,
    &aster::LIQUIDATIONS,
    &deribit::LIQUIDATIONS,
    &kraken::LIQUIDATIONS,
    &poloniex::LIQUIDATIONS,
    &nado::LIQUIDATIONS,
];

pub const fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

/// A number from a number or a string, of either sign, when finite.
pub fn number(v: &Value) -> Option<f64> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_f64()).filter(|n: &f64| n.is_finite())
}

pub fn int(v: &Value) -> Option<i64> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_i64()).or_else(|| v.as_f64().map(|f| f as i64))
}

/// A frame as JSON, or null.
pub fn value(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}

/// A hit, when it has a price and a size.
pub fn hit(venue: &'static str, symbol: impl Into<String>, time: Option<i64>, price: Option<f64>, qty: Option<f64>, long: bool) -> Option<Hit> {
    match (time, price, qty) {
        (Some(time), Some(price), Some(qty)) if price > 0.0 && qty > 0.0 => Some(Hit { venue, symbol: symbol.into(), time, price, qty, long }),
        _ => None,
    }
}

/// The coin a ticker trades: `BTCUSDT` is BTC.
pub fn coin_of(ticker: &str) -> &str {
    ["USDT", "USDC", "USD"].iter().find_map(|q| ticker.strip_suffix(q)).filter(|c| !c.is_empty()).unwrap_or(ticker)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    //! Every liquidation reader on frames the exchanges sent.
    use std::collections::HashMap;

    use super::*;
    use crate::{binance, bitfinex, bitget, bybit, deribit, gate, htx, kraken, lighter, okx};

    // Captured from fstream.binance.com, 2026-09-16.
    const FORCE_ORDER: &str = r#"{"e":"forceOrder","E":1789531696996,"o":{"s":"BTCUSDT","S":"BUY","o":"LIMIT","f":"IOC","q":"0.706","p":"76781.0","ap":"75363.5","X":"FILLED","l":"0.193","z":"0.706","T":1789531695983}}"#;

    fn parse_binance(text: &str) -> Vec<Hit> {
        (binance::LIQUIDATIONS.parse)(text, &Lookup::default())
    }
    fn parse_bybit(text: &str) -> Vec<Hit> {
        (bybit::LIQUIDATIONS.parse)(text, &Lookup::default())
    }
    fn binance_subscribe(tickers: &[String], lookup: &Lookup) -> Vec<String> {
        (binance::LIQUIDATIONS.subscribe)(tickers, lookup)
    }
    fn bybit_subscribe(tickers: &[String], lookup: &Lookup) -> Vec<String> {
        (bybit::LIQUIDATIONS.subscribe)(tickers, lookup)
    }
    fn htx_reply(text: &str) -> Option<String> {
        (htx::LIQUIDATIONS.reply)(text)
    }

    #[test]
    fn binance_keeps_the_fill_price_and_a_forced_sell_is_a_long() {
        let hits = parse_binance(FORCE_ORDER);
        assert_eq!(hits, [Hit { venue: "binance-perp", symbol: "BTCUSDT".into(), time: 1789531695983, price: 75363.5, qty: 0.706, long: false }]);
        let sell = FORCE_ORDER.replace(r#""S":"BUY""#, r#""S":"SELL""#);
        assert!(parse_binance(&sell)[0].long, "a forced sell closes a long");
        // An order not filled yet has no average price; its limit stands in.
        let unfilled = FORCE_ORDER.replace(r#""ap":"75363.5""#, r#""ap":"0""#);
        assert_eq!(parse_binance(&unfilled)[0].price, 76781.0);
        assert!(parse_binance(r#"{"result":null,"id":1}"#).is_empty(), "a subscribe answer is not a hit");
    }

    #[test]
    fn bybit_reads_a_batch_and_buy_is_a_long() {
        let hits = parse_bybit(r#"{"topic":"allLiquidation.ETHUSDT","type":"snapshot","ts":1789532479754,"data":[{"T":1789532479393,"s":"ETHUSDT","S":"Buy","v":"8.5","p":"2401.3"},{"T":1789532479400,"s":"ETHUSDT","S":"Sell","v":"0","p":"2401.0"},{"T":1789532479500,"s":"ETHUSDT","S":"Sell","v":"1.25","p":"2400.9"}]}"#);
        assert_eq!(hits.len(), 2, "a zero-size row is not a hit");
        assert!(hits[0].long && !hits[1].long);
        assert_eq!((hits[1].price, hits[1].qty, hits[1].time), (2400.9, 1.25, 1789532479500));
        assert!(parse_bybit(r#"{"success":true,"ret_msg":"pong","op":"ping"}"#).is_empty());
    }

    #[test]
    fn subscriptions_ask_for_every_ticker() {
        let tickers = ["BTCUSDT".to_string(), "SOLUSDT".to_string()];
        let none = Lookup::default();
        assert_eq!(binance_subscribe(&tickers, &none), [r#"{"id":1,"method":"SUBSCRIBE","params":["btcusdt@forceOrder","solusdt@forceOrder"]}"#]);
        assert_eq!(bybit_subscribe(&tickers, &none).len(), 2, "one Bybit topic a frame");
        assert!(bybit_subscribe(&tickers, &none)[1].contains("allLiquidation.SOLUSDT"));
    }

    // Captured 2026-09-23 unless marked otherwise.
    #[test]
    fn okx_counts_contracts_in_coins_and_names_the_coin() {
        let text = r#"{"arg":{"channel":"liquidation-orders","instType":"SWAP"},"data":[{"details":[{"bkLoss":"0","bkPx":"0.068886","ccy":"","posSide":"long","side":"sell","sz":"22","ts":"1790139669517"}],"instFamily":"MUBARAK-USDT","instId":"MUBARAK-USDT-SWAP","instType":"SWAP","uly":"MUBARAK-USDT"}]}"#;
        let lookup = Lookup { sizes: HashMap::from([("MUBARAK-USDT-SWAP".to_string(), 10.0)]), ..Lookup::default() };
        assert_eq!((okx::LIQUIDATIONS.parse)(text, &lookup), [Hit { venue: "okx-perp", symbol: "MUBARAK".into(), time: 1790139669517, price: 0.068886, qty: 220.0, long: true }]);
        assert!((okx::LIQUIDATIONS.parse)(text, &Lookup::default()).is_empty(), "no contract size, no hit");
        let sizes = okx::contract_sizes(&serde_json::from_str(r#"{"data":[{"instId":"BTC-USDT-SWAP","ctType":"linear","ctVal":"0.01"},{"instId":"BTC-USD-SWAP","ctType":"inverse","ctVal":"100"}]}"#).unwrap());
        assert_eq!(sizes, HashMap::from([("BTC-USDT-SWAP".to_string(), 0.01)]));
    }

    #[test]
    fn bitget_amount_is_dollars() {
        let hits = (bitget::LIQUIDATIONS.parse)(r#"{"action":"update","arg":{"instType":"usdt-futures","topic":"liquidation"},"data":[{"symbol":"XAGUSDT","side":"buy","price":"66.04535931559","amount":"198.13607794677","ts":"1790141913473"}],"ts":1790141914550}"#, &Lookup::default());
        assert_eq!((hits[0].symbol.as_str(), hits[0].long, hits[0].time), ("XAGUSDT", true, 1790141913473));
        assert!((hits[0].qty * hits[0].price - 198.136).abs() < 0.001);
        assert!((bitget::LIQUIDATIONS.parse)("pong", &Lookup::default()).is_empty());
    }

    #[test]
    fn gate_sizes_are_signed_contracts() {
        // Shape from Gate's documentation.
        let lookup = Lookup { sizes: HashMap::from([("BTC_USDT".to_string(), 0.0001)]), ..Lookup::default() };
        let hits = (gate::LIQUIDATIONS.parse)(r#"{"channel":"futures.public_liquidates","event":"update","time":1790141905,"result":[{"price":86800.1,"size":-1200,"time_ms":1790141905119,"contract":"BTC_USDT"}]}"#, &lookup);
        assert_eq!((hits[0].symbol.as_str(), hits[0].time, hits[0].price, hits[0].long), ("BTC", 1790141905119, 86800.1, true));
        assert!((hits[0].qty - 0.12).abs() < 1e-12);
        assert!((gate::LIQUIDATIONS.ping.unwrap().0)().contains("futures.ping") && (gate::LIQUIDATIONS.ping.unwrap().0)().contains("time"));
    }

    #[test]
    fn htx_answers_its_ping_and_reads_coins() {
        assert_eq!(htx_reply(r#"{"op":"ping","ts":"1790141909985"}"#).as_deref(), Some(r#"{"op":"pong","ts":"1790141909985"}"#));
        assert_eq!(htx_reply(r#"{"op":"notify"}"#), None);
        // Shape from HTX's documentation.
        let hits = (htx::LIQUIDATIONS.parse)(r#"{"op":"notify","topic":"public.BTC-USDT.liquidation_orders","ts":1790141909985,"data":[{"contract_code":"BTC-USDT","symbol":"BTC","direction":"sell","offset":"close","volume":12,"amount":0.012,"trade_turnover":1041.6,"price":86800,"created_at":1790141909000}]}"#, &Lookup::default());
        assert_eq!(hits, [Hit { venue: "htx-perp", symbol: "BTC".into(), time: 1790141909000, price: 86800.0, qty: 0.012, long: true }]);
    }

    #[test]
    fn bitfinex_skips_the_old_snapshot_and_repeats() {
        let old = r#"[33170,[["pos",194168355,1790140803684,null,"tARBF0:USTF0",-550,0.243825454545,null,0,1,null,null]]]"#;
        assert!((bitfinex::LIQUIDATIONS.parse)(old, &Lookup::default()).is_empty(), "the snapshot is older than a minute");
        let now = now_ms();
        let fresh = format!(r#"[33170,["pos",194168356,{now},null,"tBTCF0:USTF0",0.5,86800,null,0,1,null,null]]"#);
        let hits = (bitfinex::LIQUIDATIONS.parse)(&fresh, &Lookup::default());
        assert_eq!((hits[0].symbol.as_str(), hits[0].qty, hits[0].long), ("BTC", 0.5, true));
        let matched = format!(r#"[33170,["pos",194168356,{now},null,"tBTCF0:USTF0",0.5,86800,null,1,1,null,86790]]"#);
        assert!((bitfinex::LIQUIDATIONS.parse)(&matched, &Lookup::default()).is_empty(), "the follow-up once it is matched");
        assert!((bitfinex::LIQUIDATIONS.parse)(r#"[33170,"hb"]"#, &Lookup::default()).is_empty());
    }

    #[test]
    fn lighter_reads_the_taker_position_before() {
        let text = r#"{"channel":"trade:1","liquidation_trades":[{"trade_id":31627652389,"type":"liquidation","market_id":1,"market_kind":"perps","size":"0.00521","price":"87249.8","usd_amount":"454.571458","is_maker_ask":true,"timestamp":1790138063949,"taker_position_size_before":"-0.00521"}],"trades":[],"type":"update/trade"}"#;
        let lookup = Lookup { markets: HashMap::from([("BTC".to_string(), 1)]), ..Lookup::default() };
        assert_eq!((lighter::LIQUIDATIONS.parse)(text, &lookup), [Hit { venue: "lighter-perp", symbol: "BTC".into(), time: 1790138063949, price: 87249.8, qty: 0.00521, long: false }]);
        assert!((lighter::LIQUIDATIONS.parse)(&text.replace("update/trade", "subscribed/trade"), &lookup).is_empty(), "the snapshot on subscribing");
        assert_eq!((lighter::LIQUIDATIONS.subscribe)(&["BTCUSDT".to_string(), "DOGEUSDT".to_string()], &lookup), [r#"{"channel":"trade/1","type":"subscribe"}"#]);
    }

    #[test]
    fn deribit_marks_the_liquidated_side() {
        let trade = |liq: &str, dir: &str| format!(r#"{{"jsonrpc":"2.0","method":"subscription","params":{{"channel":"trades.BTC-PERPETUAL.100ms","data":[{{"timestamp":1790141905728,"price":86800.0,"amount":8680.0,"direction":"{dir}","instrument_name":"BTC-PERPETUAL","liquidation":"{liq}"}}]}}}}"#);
        let taker_sold = (deribit::LIQUIDATIONS.parse)(&trade("T", "sell"), &Lookup::default());
        assert_eq!((taker_sold[0].symbol.as_str(), taker_sold[0].qty, taker_sold[0].long), ("BTC", 0.1, true));
        assert!(!(deribit::LIQUIDATIONS.parse)(&trade("M", "sell"), &Lookup::default())[0].long, "the maker bought: a short closed out");
        let plain = r#"{"jsonrpc":"2.0","method":"subscription","params":{"channel":"trades.BTC-PERPETUAL.100ms","data":[{"timestamp":1790141905728,"price":86819.0,"amount":10.0,"direction":"sell","instrument_name":"BTC-PERPETUAL"}]}}"#;
        assert!((deribit::LIQUIDATIONS.parse)(plain, &Lookup::default()).is_empty(), "an ordinary trade");
        assert!((deribit::LIQUIDATIONS.reply)(r#"{"jsonrpc":"2.0","method":"heartbeat","params":{"type":"test_request"}}"#).is_some());
    }

    #[test]
    fn kraken_keeps_only_liquidation_trades() {
        let fill = r#"{"feed":"trade","product_id":"PF_XBTUSD","uid":"x","side":"sell","type":"fill","time":1790141853843,"qty":0.02,"price":86800,"seq":1}"#;
        assert!((kraken::LIQUIDATIONS.parse)(fill, &Lookup::default()).is_empty());
        let hits = (kraken::LIQUIDATIONS.parse)(&fill.replace("\"fill\"", "\"liquidation\""), &Lookup::default());
        assert_eq!(hits, [Hit { venue: "kraken-perp", symbol: "BTC".into(), time: 1790141853843, price: 86800.0, qty: 0.02, long: true }]);
        assert!((kraken::LIQUIDATIONS.parse)(r#"{"feed":"trade_snapshot","product_id":"PF_SOLUSD","trades":[]}"#, &Lookup::default()).is_empty());
    }

    #[test]
    fn coins_of_tickers() {
        assert_eq!([coin_of("BTCUSDT"), coin_of("ETHUSDC"), coin_of("SOLUSD"), coin_of("USDT")], ["BTC", "ETH", "SOL", "USDT"]);
    }
}
