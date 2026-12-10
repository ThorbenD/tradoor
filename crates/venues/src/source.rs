//! One way to read every exchange's past bars (docs/history-plan.md): what a
//! request for a window of them looks like, and how its answer reads. Ingest
//! knows nothing about any exchange; it asks here.
//!
//! A window is one page wide, `[from, to]`, so an exchange that is asked only by
//! where a page ends (OKX, Bitget, BingX's futures) returns exactly that window,
//! as one asked by both ends does.

use tradoor_core::Interval;

use crate::kline::OwnedKline;
use crate::{binance, bingx, bitget, bitstamp, bybit, coinbase, hyperliquid, kraken, okx, MarketRef, Venue, VenueError};

/// An exchange request: most are a GET, Hyperliquid's a POST.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Get(String),
    Post { url: String, body: String },
}

impl Request {
    pub fn url(&self) -> &str {
        match self {
            Self::Get(url) | Self::Post { url, .. } => url,
        }
    }
}

/// What an exchange that lets old bars go still serves of a length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keeps {
    /// Its last bars, so many of each length (Hyperliquid, 5,000).
    Bars(u32),
    /// Its last days, whatever the length (BingX spot, 7).
    Days(u32),
}

impl Keeps {
    /// How far back from now it serves bars `step` long.
    pub fn span(self, step: i64) -> i64 {
        match self {
            Self::Bars(n) => i64::from(n) * step,
            Self::Days(n) => i64::from(n) * 86_400_000,
        }
    }
}

/// How to read one exchange's past bars.
pub struct KlineSource {
    /// Bars one request returns at most: a window is this many bars wide.
    pub page: u32,
    /// How much of each length the exchange keeps, where it lets older bars
    /// go: what it no longer has is not asked for, and its minutes are
    /// recorded forward from what it still has.
    pub keeps: Option<Keeps>,
    /// The request for the bars opening in `[from, to]`, by the exchange's own
    /// name for the market (`native`); `None` for a length it does not serve.
    pub request: fn(market: &MarketRef, native: &str, interval: Interval, from: i64, to: i64, page: u32) -> Option<Request>,
    /// The answer as bars, oldest first, volumes in coins.
    pub parse: fn(venue: Venue, body: &str) -> Result<Vec<OwnedKline>, VenueError>,
}

fn binance_request(market: &MarketRef, _: &str, interval: Interval, from: i64, to: i64, page: u32) -> Option<Request> {
    Some(Request::Get(binance::klines_url(binance::default_rest(market.venue), market, interval, Some(from), Some(to), page)))
}

fn bybit_request(market: &MarketRef, _: &str, interval: Interval, from: i64, to: i64, page: u32) -> Option<Request> {
    Some(Request::Get(bybit::klines_url(bybit::REST, market, interval, Some(from), Some(to), page)))
}

fn okx_request(_: &MarketRef, native: &str, interval: Interval, _: i64, to: i64, page: u32) -> Option<Request> {
    okx::klines_url(native, interval, Some(to), page).map(Request::Get)
}

fn bitget_request(market: &MarketRef, native: &str, interval: Interval, _: i64, to: i64, page: u32) -> Option<Request> {
    bitget::klines_url(market.venue, native, interval, Some(to), page).map(Request::Get)
}

fn bingx_request(market: &MarketRef, native: &str, interval: Interval, _: i64, to: i64, page: u32) -> Option<Request> {
    bingx::klines_url(market.venue, native, interval, to, page).map(Request::Get)
}

fn coinbase_request(_: &MarketRef, native: &str, interval: Interval, from: i64, to: i64, _: u32) -> Option<Request> {
    coinbase::klines_url(native, interval, from, to).map(Request::Get)
}

fn kraken_request(_: &MarketRef, native: &str, interval: Interval, from: i64, to: i64, _: u32) -> Option<Request> {
    kraken::futures_klines_url(native, interval, from, to).map(Request::Get)
}

fn bitstamp_request(_: &MarketRef, native: &str, interval: Interval, from: i64, _: i64, page: u32) -> Option<Request> {
    bitstamp::klines_url(native, interval, from, page).map(Request::Get)
}

fn hyperliquid_request(_: &MarketRef, native: &str, interval: Interval, _: i64, to: i64, page: u32) -> Option<Request> {
    hyperliquid::candles_body(native, interval, to, page).map(|body| Request::Post { url: hyperliquid::INFO.to_string(), body })
}

/// The source of an exchange's past bars, where tradoor reads them on the server.
pub fn kline_source(venue: Venue) -> Option<KlineSource> {
    Some(match venue {
        Venue::BinanceSpot | Venue::BinancePerp => KlineSource { page: binance::max_klines(venue), keeps: None, request: binance_request, parse: |_, b| binance::parse_klines(b) },
        Venue::BybitSpot | Venue::BybitPerp => KlineSource { page: bybit::MAX_KLINES, keeps: None, request: bybit_request, parse: |_, b| bybit::parse_klines(b) },
        Venue::OkxSpot | Venue::OkxPerp => KlineSource { page: okx::MAX_CANDLES, keeps: None, request: okx_request, parse: okx::parse_klines },
        Venue::BitgetSpot | Venue::BitgetPerp => KlineSource { page: bitget::MAX_CANDLES, keeps: None, request: bitget_request, parse: |_, b| bitget::parse_klines(b) },
        Venue::BingxSpot | Venue::BingxPerp => KlineSource { page: bingx::max_candles(venue), keeps: (venue == Venue::BingxSpot).then_some(Keeps::Days(7)), request: bingx_request, parse: |_, b| bingx::parse_klines(b) },
        // Keeps its last 5,000 bars of each length: recorded forward, not filled back.
        Venue::HyperliquidPerp => KlineSource { page: hyperliquid::MAX_CANDLES, keeps: Some(Keeps::Bars(hyperliquid::MAX_CANDLES)), request: hyperliquid_request, parse: |_, b| hyperliquid::parse_klines(b) },
        Venue::CoinbaseSpot => KlineSource { page: coinbase::MAX_CANDLES, keeps: None, request: coinbase_request, parse: |_, b| coinbase::parse_klines(b) },
        // Not Kraken spot: it serves its latest 720 minutes, half a day, and a
        // day is written once it has closed, so half of each would be missing.
        Venue::KrakenPerp => KlineSource { page: kraken::FUTURES_CANDLES, keeps: None, request: kraken_request, parse: |_, b| kraken::parse_futures_klines(b) },
        Venue::BitstampSpot | Venue::BitstampPerp => KlineSource { page: bitstamp::MAX_CANDLES, keeps: None, request: bitstamp_request, parse: |_, b| bitstamp::parse_klines(b) },
        _ => return None,
    })
}

/// Markets whose exchange name no rule gives.
const NAMED: [(Venue, &str, &str); 1] = [(Venue::HyperliquidPerp, "GOLDUSD", "xyz:GOLD")];

/// The exchange's own name for one of its markets from tradoor's (`BTCUSDT`),
/// for the coin markets whose quote is plain: `BTC-USDT-SWAP` at OKX, `BTC-USDT`
/// at BingX, `BTC` at Hyperliquid. Others keep tradoor's; a market named
/// otherwise is given its name by hand (`tradoor-backfill --native`).
pub fn native_name(venue: Venue, symbol: &str) -> String {
    // A deployer's market at Hyperliquid is named with its deployer.
    if let Some((_, _, name)) = NAMED.iter().find(|(v, s, _)| *v == venue && *s == symbol) {
        return name.to_string();
    }
    let split = ["USDT", "USDC", "USD"].iter().find_map(|q| symbol.strip_suffix(q).filter(|b| !b.is_empty()).map(|b| (b, *q)));
    match (venue, split) {
        (Venue::OkxPerp, Some((base, quote))) => format!("{base}-{quote}-SWAP"),
        (Venue::OkxSpot | Venue::BingxSpot | Venue::BingxPerp | Venue::CoinbaseSpot, Some((base, quote))) => format!("{base}-{quote}"),
        (Venue::HyperliquidPerp, Some((base, _))) => base.to_string(),
        (Venue::BitstampSpot, _) => symbol.to_lowercase(),
        (Venue::BitstampPerp, _) => format!("{}-perp", symbol.to_lowercase()),
        // Kraken spells bitcoin XBT.
        (Venue::KrakenPerp, Some((base, "USD"))) => format!("PF_{}USD", if base == "BTC" { "XBT" } else { base }),
        _ => symbol.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn market(id: &str) -> MarketRef {
        MarketRef::parse(id).unwrap()
    }

    #[test]
    fn every_server_source_asks_one_page_for_one_window() {
        let (from, to) = (1_700_000_000_000, 1_700_000_000_000 + 99 * 60_000);
        let ask = |id: &str| {
            let m = market(id);
            let source = kline_source(m.venue).unwrap();
            (source.request)(&m, &native_name(m.venue, &m.symbol), Interval::M1, from, to, 100).unwrap()
        };
        assert_eq!(ask("binance-perp:BTCUSDT").url(), "https://fapi.binance.com/fapi/v1/klines?symbol=BTCUSDT&interval=1m&limit=100&startTime=1700000000000&endTime=1700005940000");
        assert_eq!(ask("okx-perp:BTCUSDT").url(), "https://www.okx.com/api/v5/market/history-candles?instId=BTC-USDT-SWAP&bar=1m&limit=100&after=1700005940001");
        assert!(ask("bitget-spot:BTCUSDT").url().contains("symbol=BTCUSDT&granularity=1min&limit=100&endTime=1700005940000"));
        assert!(ask("bingx-perp:BTCUSDT").url().contains("symbol=BTC-USDT&interval=1m&limit=100&endTime=1700005940000"));
        let Request::Post { body, .. } = ask("hyperliquid-perp:BTCUSD") else { panic!("Hyperliquid is asked by POST") };
        assert!(body.contains("\"coin\":\"BTC\""));
        assert!(kline_source(Venue::Index).is_none());
    }

    #[test]
    fn native_names_of_plain_coin_markets() {
        assert_eq!(native_name(Venue::OkxPerp, "ETHUSDC"), "ETH-USDC-SWAP");
        assert_eq!(native_name(Venue::OkxSpot, "SOLUSDT"), "SOL-USDT");
        assert_eq!(native_name(Venue::BitgetPerp, "BTCUSDT"), "BTCUSDT");
        assert_eq!(native_name(Venue::HyperliquidPerp, "HYPEUSD"), "HYPE");
        assert_eq!(native_name(Venue::HyperliquidPerp, "GOLDUSD"), "xyz:GOLD");
        assert_eq!(native_name(Venue::KrakenPerp, "BTCUSD"), "PF_XBTUSD");
        assert_eq!(native_name(Venue::BitstampPerp, "BTCUSD"), "btcusd-perp");
    }
}
