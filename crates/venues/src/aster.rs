//! Aster spot and perpetuals: Binance's API down to the shapes, on its own hosts
//! and with spot under `/api/v1`. `binance::parse_products` reads its lists.

use crate::{Kind, Venue};

pub const SPOT_REST: &str = "https://sapi.asterdex.com";
pub const PERP_REST: &str = "https://fapi.asterdex.com";

pub fn exchange_info_url(venue: Venue) -> String {
    match venue.kind() {
        Kind::Spot => format!("{SPOT_REST}/api/v1/exchangeInfo"),
        Kind::Perp => format!("{PERP_REST}/fapi/v1/exchangeInfo"),
    }
}

pub fn tickers_url(venue: Venue) -> String {
    match venue.kind() {
        Kind::Spot => format!("{SPOT_REST}/api/v1/ticker/24hr"),
        Kind::Perp => format!("{PERP_REST}/fapi/v1/ticker/24hr"),
    }
}


// ---------------------------------------------------------------- trades

pub use trades::TRADES;

/// Its public trade stream (see feed): addresses, frames, and the trade read from one.
mod trades {
    use serde_json::Value;

    use crate::binance::trades_as_binance as binance;
    use crate::feed::{no_reply, Print, TradeFeed};
    use crate::Venue;

    /// Binance's stream, except that nothing is pushed for a quiet market, so the
    /// subscriptions are asked for to show the socket is up.
    pub const TRADES: TradeFeed = TradeFeed { urls, subscribe: binance::subscribe, ping, reply: no_reply, gzipped: false, most_symbols: usize::MAX, read };

    fn urls(venue: Venue) -> &'static [&'static str] {
        if venue == Venue::AsterPerp { &["wss://fstream.asterdex.com/ws"] } else { &["wss://sstream.asterdex.com/ws"] }
    }

    fn ping(_: Venue) -> Option<String> {
        Some("{\"method\":\"LIST_SUBSCRIPTIONS\",\"id\":0}".to_string())
    }

    fn read<'a>(venue: Venue, frame: &'a Value, into: &mut Vec<Print<'a>>) {
        binance::read(venue, frame, into)
    }
}

// ---------------------------------------------------------- liquidations

pub use liquidations::LIQUIDATIONS;

/// Its public liquidation stream (see feed). Asked for as Binance is.
mod liquidations {
    use crate::binance::liquidations::{force_order, subscribe};
    use crate::feed::{Hit, Lookup, LiquidationFeed};

    pub const LIQUIDATIONS: LiquidationFeed = LiquidationFeed::new("aster-perp", "wss://fstream.asterdex.com/ws", subscribe, parse);

    /// Aster is a Binance clone down to the stream.
    fn parse(text: &str, _: &Lookup) -> Vec<Hit> {
        force_order(text, "aster-perp")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binance::parse_products;

    // Captured 2026-11-05, trimmed.
    #[test]
    fn binances_parser_reads_asters_lists() {
        let info = r#"{"symbols":[
            {"symbol":"BTCUSDT","status":"TRADING","contractType":"PERPETUAL","baseAsset":"BTC","quoteAsset":"USDT","filters":[{"filterType":"PRICE_FILTER","tickSize":"0.1"}]},
            {"symbol":"SOONUSDT","status":"PENDING_TRADING","contractType":"","baseAsset":"SOON","quoteAsset":"USDT","filters":[]},
            {"symbol":"OLDUSDT","status":"SETTLING","contractType":"PERPETUAL","baseAsset":"OLD","quoteAsset":"USDT","filters":[]}]}"#;
        let tickers = r#"[{"symbol":"BTCUSDT","priceChangePercent":"2.147","lastPrice":"80271.0","quoteVolume":"576038035.56"}]"#;
        let p = parse_products(Venue::AsterPerp, info, Some(tickers)).unwrap();
        assert_eq!(p.iter().map(|p| p.market.as_str()).collect::<Vec<_>>(), ["aster-perp:BTCUSDT"]);
        assert_eq!((p[0].native.as_deref(), p[0].price_decimals, p[0].last_price, p[0].change_pct), (None, Some(1), Some(80271.0), Some(2.147)), "spelled as this app spells it");
        let spot = r#"{"symbols":[{"symbol":"BTCUSDT","status":"TRADING","baseAsset":"BTC","quoteAsset":"USDT","filters":[{"filterType":"PRICE_FILTER","tickSize":"0.01"}]}]}"#;
        assert_eq!(parse_products(Venue::AsterSpot, spot, None).unwrap()[0].market, "aster-spot:BTCUSDT");
        assert!(exchange_info_url(Venue::AsterSpot).contains("/api/v1/") && tickers_url(Venue::AsterPerp).contains("/fapi/v1/"));
    }
}


// ---------------------------------------------------------------- candles

/// Bars one candle request returns at most: Binance's rows, Binance's limits.
pub fn max_candles(venue: Venue) -> u32 {
    if venue == Venue::AsterPerp { 1500 } else { 1000 }
}

/// The bars of `symbol` opening in `[from, to]`.
pub fn klines_url(venue: Venue, symbol: &str, interval: tradoor_core::Interval, from: i64, to: i64, limit: u32) -> Option<String> {
    use tradoor_core::Interval as I;
    if !matches!(interval, I::M1 | I::M5 | I::M15 | I::M30 | I::H1 | I::H4 | I::D1) {
        return None;
    }
    let base = if venue == Venue::AsterPerp { "https://fapi.asterdex.com/fapi/v1" } else { "https://sapi.asterdex.com/api/v1" };
    Some(format!("{base}/klines?symbol={symbol}&interval={}&startTime={from}&endTime={to}&limit={limit}", interval.as_str()))
}
