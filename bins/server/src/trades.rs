//! The exchanges' public trades, for the two readers that listen — the alert
//! watcher for the price, the flow collector for which side was the aggressor.
//! What each exchange's stream looks like lives with that exchange, in
//! `tradoor_venues` (its `TRADES`, see `feed`); this asks it, so both readers
//! see the same trade.

use std::collections::HashMap;

use serde_json::{json, Value};
use tradoor_venues::feed::{self, TradeFeed};
use tradoor_venues::Venue;

pub use tradoor_venues::feed::Print;

fn feed(venue: Venue) -> Option<&'static TradeFeed> {
    feed::trades(venue)
}

/// The public streams each venue's trades come on, best first; none for an index.
pub fn stream_urls(venue: Venue) -> &'static [&'static str] {
    feed(venue).map_or(&[], |f| (f.urls)(venue))
}

/// Whether a venue calls its markets something other than we do, so the names
/// asked for and the names answered with have to be translated. Binance and
/// Bybit use ours; the rest have their own — `BTC-USDT-SWAP`, `BTC`, `BTC/USD`,
/// `PI_XBTUSD`, or a market number.
pub fn renames(venue: Venue) -> bool {
    !matches!(venue, Venue::BinanceSpot | Venue::BinancePerp | Venue::BybitSpot | Venue::BybitPerp)
}

/// What to send to ask for these markets' trades, in the exchange's own names.
pub fn subscribe(venue: Venue, symbols: &[String]) -> Vec<String> {
    feed(venue).map_or_else(Vec::new, |f| (f.subscribe)(venue, symbols))
}

/// What keeps a socket open where the exchange asks for it.
pub fn ping(venue: Venue) -> Option<String> {
    feed(venue).and_then(|f| (f.ping)(venue))
}

/// Whether a venue's frames arrive gzipped, as binary.
pub fn gzipped(venue: Venue) -> bool {
    feed(venue).is_some_and(|f| f.gzipped)
}

/// The answer to a frame of the exchange's own, such as its ping.
pub fn reply(venue: Venue, text: &str) -> Option<String> {
    feed(venue).and_then(|f| (f.reply)(venue, text))
}

/// Markets one socket can follow.
pub fn most_symbols(venue: Venue) -> usize {
    feed(venue).map_or(usize::MAX, |f| f.most_symbols)
}

/// Bitfinex numbers a subscription when it answers, and sends only that number
/// after, so this keeps which is which and puts the name back. Every trade comes
/// twice, `te` and then `tu`, and the last few on subscribing; only `te` passes,
/// so a price is heard once and an old one not at all.
#[derive(Default)]
pub struct Channels(HashMap<i64, String>);

impl Channels {
    pub fn named(&mut self, venue: Venue, text: String) -> String {
        if !matches!(venue, Venue::BitfinexSpot | Venue::BitfinexPerp) {
            return text;
        }
        let Ok(frame) = serde_json::from_str::<Value>(&text) else { return text };
        if frame["event"] == "subscribed" {
            if let (Some(id), Some(symbol)) = (frame["chanId"].as_i64(), frame["symbol"].as_str()) {
                self.0.insert(id, symbol.to_string());
            }
        } else if frame[1] == "te" {
            if let Some(symbol) = frame[0].as_i64().and_then(|id| self.0.get(&id)) {
                return json!({ "symbol": symbol, "trade": frame[2] }).to_string();
            }
        }
        String::new()
    }
}

/// The trades in one frame. Anything else — a subscription answer, a heartbeat
/// — carries no trade and is skipped. The frame is parsed into `into` so the
/// borrowed symbols stay alive as long as the caller needs them.
pub fn read_prints<'a>(venue: Venue, frame: &'a Value, into: &mut Vec<Print<'a>>) {
    into.clear();
    if let Some(f) = feed(venue) {
        (f.read)(venue, frame, into);
    }
}

/// The trades in one frame, allocated — for a caller with no buffer to lend.
pub fn prints(venue: Venue, text: &str) -> Vec<(String, f64, f64, bool)> {
    timed_prints(venue, text).into_iter().map(|(symbol, price, qty, buy, _)| (symbol, price, qty, buy)).collect()
}

/// The same with each trade's time, 0 where the frame's is not read.
pub fn timed_prints(venue: Venue, text: &str) -> Vec<(String, f64, f64, bool, i64)> {
    let Ok(frame) = serde_json::from_str::<Value>(text) else { return Vec::new() };
    let mut buffer = Vec::new();
    read_prints(venue, &frame, &mut buffer);
    buffer.iter().map(|p| (p.symbol.to_string(), p.price, p.qty, p.buy, p.at)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trade_says_its_size_and_which_side_took_it() {
        let binance = r#"{"e":"aggTrade","E":1,"s":"BTCUSDT","p":"84250.10","q":"0.5","m":false,"T":7}"#;
        assert_eq!(prints(Venue::BinancePerp, binance), [("BTCUSDT".to_string(), 84_250.10, 0.5, true)], "the buyer took it");
        let sold = binance.replace("\"m\":false", "\"m\":true");
        assert_eq!(prints(Venue::BinancePerp, &sold)[0].3, false, "the buyer made it, so the seller took it");
        assert!(prints(Venue::BinancePerp, r#"{"result":null,"id":1}"#).is_empty());

        let bybit = r#"{"topic":"publicTrade.BTCUSDT","data":[{"s":"BTCUSDT","p":"84251.5","v":"0.2","S":"Buy","T":9},{"s":"BTCUSDT","p":"84252","v":"0.1","S":"Sell","T":9}]}"#;
        let read = prints(Venue::BybitSpot, bybit);
        assert_eq!(read.len(), 2);
        assert_eq!((read[0].2, read[0].3), (0.2, true));
        assert_eq!((read[1].2, read[1].3), (0.1, false));
        assert!(prints(Venue::BybitSpot, r#"{"success":true}"#).is_empty());
    }

    #[test]
    fn a_trade_carries_its_price_and_size() {
        let frame: Value = serde_json::from_str(r#"{"e":"aggTrade","s":"BTCUSDT","p":"80000","q":"0.25","m":false}"#).unwrap();
        let mut into = Vec::new();
        read_prints(Venue::BinancePerp, &frame, &mut into);
        assert_eq!((into[0].price, into[0].qty, into[0].buy), (80_000.0, 0.25, true));
    }

    #[test]
    fn okx_and_hyperliquid_are_read_in_their_own_names() {
        let okx = r#"{"arg":{"channel":"trades","instId":"BTC-USDT-SWAP"},"data":[{"instId":"BTC-USDT-SWAP","px":"84100.5","sz":"3","side":"buy","ts":"1790000000000"}]}"#;
        assert_eq!(prints(Venue::OkxPerp, okx), [("BTC-USDT-SWAP".to_string(), 84_100.5, 3.0, true)]);
        assert_eq!(prints(Venue::OkxPerp, &okx.replace("\"side\":\"buy\"", "\"side\":\"sell\""))[0].3, false);
        assert!(prints(Venue::OkxPerp, r#"{"event":"subscribe","arg":{"channel":"trades","instId":"BTC-USDT-SWAP"}}"#).is_empty());
        assert!(prints(Venue::OkxPerp, "pong").is_empty(), "the answer to a ping is not a trade");

        let hl = r#"{"channel":"trades","data":[{"coin":"BTC","side":"B","px":"84120.0","sz":"0.5","time":1790000000000},{"coin":"BTC","side":"A","px":"84119.0","sz":"0.1","time":1790000000001}]}"#;
        let read = prints(Venue::HyperliquidPerp, hl);
        assert_eq!(read.len(), 2);
        assert_eq!((read[0].0.as_str(), read[0].3), ("BTC", true), "B is the aggressor buying");
        assert_eq!(read[1].3, false);
        assert!(prints(Venue::HyperliquidPerp, r#"{"channel":"subscriptionResponse","data":{}}"#).is_empty());
    }

    #[test]
    fn the_smaller_exchanges_are_read_too() {
        let bitget = r#"{"action":"snapshot","arg":{"instType":"USDT-FUTURES","channel":"trade","instId":"BTCUSDT"},"data":[{"ts":"1790000000000","price":"84100","size":"0.3","side":"buy"}]}"#;
        assert_eq!(prints(Venue::BitgetPerp, bitget), [("BTCUSDT".to_string(), 84_100.0, 0.3, true)]);
        assert!(prints(Venue::BitgetPerp, r#"{"event":"subscribe","arg":{"channel":"trade"}}"#).is_empty());

        let kraken = r#"{"channel":"trade","data":[{"symbol":"BTC/USD","side":"sell","price":84090.1,"qty":0.02,"timestamp":"2026-09-25T08:10:49.1Z"}]}"#;
        let read = prints(Venue::KrakenSpot, kraken);
        assert_eq!((read[0].0.as_str(), read[0].1, read[0].3), ("BTC/USD", 84_090.1, false));

        let futures = r#"{"feed":"trade","product_id":"PI_XBTUSD","side":"buy","price":84080.0,"qty":100,"time":1790000000000}"#;
        assert_eq!(prints(Venue::KrakenPerp, futures), [("PI_XBTUSD".to_string(), 84_080.0, 100.0, true)]);
        let snapshot = r#"{"feed":"trade_snapshot","product_id":"PI_XBTUSD","trades":[{"price":84070.0,"qty":5,"side":"sell","time":1}]}"#;
        assert_eq!(prints(Venue::KrakenPerp, snapshot).len(), 1, "the trades it opens with are trades too");
        assert!(prints(Venue::KrakenPerp, r#"{"feed":"heartbeat","time":1}"#).is_empty());

        // Lighter gives the market, not each trade: the last price is the alert's.
        let lighter = r#"{"type":"update/market_stats","channel":"market_stats:1","market_stats":{"last_trade_price":"84050.5"}}"#;
        let read = prints(Venue::LighterPerp, lighter);
        assert_eq!((read[0].0.as_str(), read[0].1), ("1", 84_050.5));
        assert!(prints(Venue::LighterPerp, r#"{"type":"connected"}"#).is_empty());
    }

    #[test]
    fn each_exchange_is_asked_in_its_own_words() {
        let symbols = ["BTCUSDT".to_string(), "ETHUSDT".to_string()];
        assert_eq!(subscribe(Venue::BinanceSpot, &symbols), [r#"{"method":"SUBSCRIBE","params":["btcusdt@aggTrade","ethusdt@aggTrade"],"id":1}"#]);
        assert_eq!(subscribe(Venue::BybitPerp, &symbols), [r#"{"op":"subscribe","args":["publicTrade.BTCUSDT","publicTrade.ETHUSDT"]}"#]);
        let okx = ["BTC-USDT-SWAP".to_string()];
        assert_eq!(subscribe(Venue::OkxPerp, &okx), [r#"{"op":"subscribe","args":[{"channel":"trades","instId":"BTC-USDT-SWAP"}]}"#]);
        let coins = ["BTC".to_string(), "kPEPE".to_string()];
        assert_eq!(
            subscribe(Venue::HyperliquidPerp, &coins),
            [r#"{"method":"subscribe","subscription":{"type":"trades","coin":"BTC"}}"#, r#"{"method":"subscribe","subscription":{"type":"trades","coin":"kPEPE"}}"#],
            "Hyperliquid takes one subscription at a time"
        );

        assert_eq!(subscribe(Venue::KrakenSpot, &["BTC/USD".to_string()]), [r#"{"method":"subscribe","params":{"channel":"trade","symbol":["BTC/USD"]}}"#]);
        assert_eq!(subscribe(Venue::KrakenPerp, &["PI_XBTUSD".to_string()]), [r#"{"event":"subscribe","feed":"trade","product_ids":["PI_XBTUSD"]}"#]);
        assert_eq!(subscribe(Venue::BitgetSpot, &["BTCUSDT".to_string()]), [r#"{"op":"subscribe","args":[{"instType":"SPOT","channel":"trade","instId":"BTCUSDT"}]}"#]);
        assert!(subscribe(Venue::BitgetPerp, &["BTCUSDT".to_string()])[0].contains("USDT-FUTURES"), "a perpetual is another instrument type there");
        assert_eq!(subscribe(Venue::LighterPerp, &["1".to_string()]), [r#"{"type":"subscribe","channel":"market_stats/1"}"#], "asked with a slash, answered with a colon");
        assert!(stream_urls(Venue::BinancePerp).len() > 1, "an address that goes quiet is retried on the next one");
        assert!(ping(Venue::BybitSpot).is_some() && ping(Venue::BinanceSpot).is_none());
        assert_eq!(ping(Venue::OkxPerp).as_deref(), Some("ping"), "OKX wants the bare word");
        assert!(renames(Venue::OkxPerp) && renames(Venue::HyperliquidPerp) && !renames(Venue::BinancePerp));
    }

    // Captured 2026-11-05, trimmed.
    #[test]
    fn gate_says_a_sale_two_ways() {
        let spot = r#"{"time":1793894074,"channel":"spot.trades","event":"update","result":{"id":227221453,"create_time_ms":"1793894074848.662000","side":"sell","currency_pair":"BTC_USDT","amount":"0.380575","price":"75588.6"}}"#;
        assert_eq!(timed_prints(Venue::GateSpot, spot), [("BTC_USDT".to_string(), 75_588.6, 0.380575, false, 1_793_894_074_848)]);
        let perp = r#"{"time":1793894074,"channel":"futures.trades","event":"update","result":[{"id":869573784,"size":6881,"create_time_ms":1793893971399,"price":"75651.6","contract":"BTC_USDT"},{"id":869573785,"size":-20,"create_time_ms":1793893971400,"price":"75651.5","contract":"BTC_USDT"}]}"#;
        let read = prints(Venue::GatePerp, perp);
        assert_eq!((read[0].2, read[0].3), (6881.0, true));
        assert_eq!((read[1].2, read[1].3), (20.0, false), "a negative size is a sale");
        assert!(prints(Venue::GateSpot, r#"{"channel":"spot.trades","event":"subscribe","result":{"status":"success"}}"#).is_empty());
        assert!(prints(Venue::GatePerp, r#"{"channel":"futures.pong","event":"","result":null}"#).is_empty());
        let ask = subscribe(Venue::GatePerp, &["BTC_USDT".to_string()]);
        assert!(ask[0].contains(r#""channel":"futures.trades","event":"subscribe","payload":["BTC_USDT"]"#), "{ask:?}");
        assert!(ping(Venue::GateSpot).unwrap().contains("\"time\":17"), "a ping without the time goes unanswered");
    }

    #[test]
    fn htx_is_answered_and_read_by_its_channel() {
        let spot = r#"{"ch":"market.btcusdt.trade.detail","ts":1,"tick":{"id":9,"ts":1,"data":[{"id":1,"ts":1793894074053,"tradeId":103668665080,"amount":6.75E-4,"price":75595.79,"direction":"buy"}]}}"#;
        assert_eq!(timed_prints(Venue::HtxSpot, spot), [("btcusdt".to_string(), 75_595.79, 6.75e-4, true, 1_793_894_074_053)]);
        let perp = r#"{"ch":"market.BTC-USDT.trade.detail","ts":1,"tick":{"id":9,"ts":1,"data":[{"amount":132,"quantity":0.132,"ts":1,"id":1,"price":75578.5,"direction":"sell"}]}}"#;
        assert_eq!(prints(Venue::HtxPerp, perp), [("BTC-USDT".to_string(), 75_578.5, 132.0, false)]);
        assert!(prints(Venue::HtxPerp, r#"{"ch":"market.BTC-USDT.depth.step0","tick":{"bids":[]}}"#).is_empty());
        assert_eq!(reply(Venue::HtxPerp, r#"{"ping":1793894075239}"#).as_deref(), Some(r#"{"pong":1793894075239}"#));
        assert_eq!(reply(Venue::HtxPerp, r#"{"id":"a","status":"ok"}"#), None);
        assert_eq!(reply(Venue::BinancePerp, r#"{"ping":1}"#), None);
        assert_eq!(subscribe(Venue::HtxSpot, &["btcusdt".to_string()]), [r#"{"sub":"market.btcusdt.trade.detail","id":"btcusdt"}"#]);
        assert!(gzipped(Venue::HtxSpot) && !gzipped(Venue::GateSpot));
    }

    // Captured 2026-11-18.
    #[test]
    fn bingx_trades_and_pings() {
        let perp = r#"{"code":0,"dataType":"BTC-USDT@trade","data":[{"t":"763380908","q":"0.0008","p":"64053.8","T":1795006913084,"m":true,"s":"BTC-USDT"}]}"#;
        assert_eq!(timed_prints(Venue::BingxPerp, perp), [("BTC-USDT".to_string(), 64_053.8, 0.0008, false, 1_795_006_913_084)]);
        let spot = r#"{"code":0,"data":{"E":1795007347321,"T":1795007347307,"e":"trade","m":false,"p":"64047.03","q":"0.109742","s":"BTC-USDT","t":"248479918"},"dataType":"BTC-USDT@trade","success":true}"#;
        assert_eq!(timed_prints(Venue::BingxSpot, spot), [("BTC-USDT".to_string(), 64_047.03, 0.109742, true, 1_795_007_347_307)]);
        assert!(prints(Venue::BingxPerp, r#"{"code":0,"dataType":"BTC-USDT@depth20@500ms","data":{"bids":[]}}"#).is_empty());
        assert_eq!(reply(Venue::BingxPerp, "Ping").as_deref(), Some("Pong"));
        assert_eq!(reply(Venue::BingxSpot, r#"{"ping":"21cdde74","time":"2026-11-18T21:09:56.293+0800"}"#).as_deref(), Some(r#"{"pong":"21cdde74","time":"2026-11-18T21:09:56.293+0800"}"#));
        assert_eq!(subscribe(Venue::BingxPerp, &["BTC-USDT".to_string()]), [r#"{"id":"BTC-USDT","reqType":"sub","dataType":"BTC-USDT@trade"}"#]);
        assert!(gzipped(Venue::BingxSpot) && gzipped(Venue::BingxPerp));
    }

    // Captured 2026-11-27.
    // Captured 2026-12-02.
    #[test]
    fn bitunix_trades_and_pings() {
        let frame = r#"{"ch":"trade","symbol":"BTCUSDT","ts":1796219858159,"data":[{"t":"2026-12-02T13:57:37Z","p":"59855","v":"0.0073","s":"sell"},{"t":"2026-12-02T13:57:37Z","p":"59855.1","v":"0.0375","s":"buy"}]}"#;
        assert_eq!(timed_prints(Venue::BitunixPerp, frame), [("BTCUSDT".to_string(), 59_855.0, 0.0073, false, 1_796_219_858_159), ("BTCUSDT".to_string(), 59_855.1, 0.0375, true, 1_796_219_858_159)]);
        assert!(prints(Venue::BitunixPerp, r#"{"op":"ping","ts":1796220063015,"pong":1796220063,"ping":1}"#).is_empty());
        assert_eq!(subscribe(Venue::BitunixPerp, &["BTCUSDT".to_string()]), [r#"{"op":"subscribe","args":[{"symbol":"BTCUSDT","ch":"trade"}]}"#]);
        assert_eq!(ping(Venue::BitunixPerp).as_deref(), Some(r#"{"op":"ping","ping":1}"#));
    }

    #[test]
    fn blofin_trades_and_pings() {
        let frame = r#"{"arg":{"channel":"trades","instId":"BTC-USDT"},"data":[{"instId":"BTC-USDT","tradeId":"51792032918","price":"60493.5","size":"7","side":"buy","ts":"1795714410337"}]}"#;
        assert_eq!(timed_prints(Venue::BlofinPerp, frame), [("BTC-USDT".to_string(), 60_493.5, 7.0, true, 1_795_714_410_337)]);
        assert!(prints(Venue::BlofinPerp, r#"{"event":"subscribe","arg":{"channel":"trades","instId":"BTC-USDT"}}"#).is_empty());
        assert!(prints(Venue::BlofinPerp, "pong").is_empty());
        assert_eq!(subscribe(Venue::BlofinPerp, &["BTC-USDT".to_string()]), [r#"{"op":"subscribe","args":[{"channel":"trades","instId":"BTC-USDT"}]}"#]);
        assert_eq!(ping(Venue::BlofinPerp).as_deref(), Some("ping"));
    }

    #[test]
    fn bitfinex_gets_its_names_back_and_each_trade_once() {
        let mut channels = Channels::default();
        let venue = Venue::BitfinexSpot;
        assert_eq!(channels.named(venue, r#"{"event":"subscribed","channel":"trades","chanId":118,"symbol":"tBTCUSD","pair":"BTCUSD"}"#.to_string()), "");
        assert_eq!(channels.named(venue, "[118,[[2006727740,1793894074662,0.1,70000]]]".to_string()), "", "the last few on subscribing are old");
        assert_eq!(channels.named(venue, "[118,\"hb\"]".to_string()), "");
        assert_eq!(channels.named(venue, "[118,\"tu\",[2006727741,1793894076402,0.03,75620]]".to_string()), "", "the second telling of a trade");
        assert_eq!(channels.named(venue, "[999,\"te\",[1,2,3,4]]".to_string()), "", "a channel never named");
        let trade = channels.named(venue, "[118,\"te\",[2006727741,1793894076402,-0.03,75620]]".to_string());
        assert_eq!(timed_prints(venue, &trade), [("tBTCUSD".to_string(), 75_620.0, 0.03, false, 1_793_894_076_402)]);
        assert_eq!(channels.named(Venue::OkxSpot, "pong".to_string()), "pong", "everyone else passes through");
        assert_eq!(most_symbols(venue), 25);
    }

    #[test]
    fn deribit_coinbase_bitstamp_and_aster_are_read_too() {
        let deribit = r#"{"jsonrpc":"2.0","method":"subscription","params":{"channel":"trades.BTC-PERPETUAL.100ms","data":[{"timestamp":1793894074575,"price":75502.5,"direction":"buy","instrument_name":"BTC-PERPETUAL","amount":1320.0}]}}"#;
        assert_eq!(timed_prints(Venue::DeribitPerp, deribit), [("BTC-PERPETUAL".to_string(), 75_502.5, 1320.0, true, 1_793_894_074_575)]);
        assert!(prints(Venue::DeribitPerp, r#"{"jsonrpc":"2.0","id":0,"result":{"version":"1"}}"#).is_empty());

        let coinbase = r#"{"type":"match","trade_id":1,"side":"sell","size":"0.0008","price":"75479","product_id":"BTC-USD","time":"2026-11-05T15:54:35.753678Z"}"#;
        assert_eq!(prints(Venue::CoinbaseSpot, coinbase), [("BTC-USD".to_string(), 75_479.0, 0.0008, true)], "a maker selling is a taker buying");
        assert!(prints(Venue::CoinbaseSpot, &coinbase.replace("\"match\"", "\"last_match\"")).is_empty(), "the one it opens with is old");
        assert!(prints(Venue::CoinbaseSpot, r#"{"type":"heartbeat","product_id":"BTC-USD"}"#).is_empty());

        let spot = r#"{"data":{"id":667973520,"timestamp":"1793894075","amount":0.007044,"price":75482.9,"type":1,"microtimestamp":"1793894075583000"},"channel":"live_trades_btcusd","event":"trade"}"#;
        assert_eq!(timed_prints(Venue::BitstampSpot, spot), [("btcusd".to_string(), 75_482.9, 0.007044, false, 1_793_894_075_583)]);
        let perp = r#"{"data":{"id":2020552592496541696,"type":0,"amount":0.00026,"price":75537,"microtimestamp":"1793894078103000","timestamp":"1793894078103"},"channel":"live_trades_btcusd-perp","event":"trade"}"#;
        assert_eq!(timed_prints(Venue::BitstampPerp, perp), [("btcusd-perp".to_string(), 75_537.0, 0.00026, true, 1_793_894_078_103)]);
        assert!(prints(Venue::BitstampSpot, r#"{"event":"bts:heartbeat","channel":"","data":{"status":"success"}}"#).is_empty());

        let aster = r#"{"e":"aggTrade","E":1,"a":1,"s":"BTCUSDT","p":"75568.1","q":"0.331","T":1793894074800,"m":false}"#;
        assert_eq!(prints(Venue::AsterPerp, aster), [("BTCUSDT".to_string(), 75_568.1, 0.331, true)]);
        assert_eq!(subscribe(Venue::AsterSpot, &["BTCUSDT".to_string()]), [r#"{"method":"SUBSCRIBE","params":["btcusdt@aggTrade"],"id":1}"#]);
    }

    #[test]
    fn every_venue_but_the_index_and_nado_has_somewhere_to_listen() {
        // Nado sends compressed frames alone, which this server cannot read (see tradoor_venues::nado).
        for venue in Venue::ALL {
            assert_eq!(stream_urls(venue).is_empty(), matches!(venue, Venue::Index | Venue::NadoPerp), "{}", venue.id());
        }
    }
}
