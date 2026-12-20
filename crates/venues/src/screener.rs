//! What a screener reads: every linear perpetual's price, day's change and
//! turnover, open interest and funding, from each exchange's own bulk lists, so
//! a whole exchange costs a request or two rather than one per market.
//!
//! Open interest is in coins and funding in percent per eight hours, whatever
//! each exchange's own unit or period. Binance alone has no list of open
//! interest: it is read a market at a time (`binance_open_interest`).

use std::collections::HashMap;

use serde_json::Value;

use tradoor_core::Interval;

use crate::catalog::{canonical, change, num};
use crate::hyperliquid::base_of;
use crate::{binance, bitget, bybit, hyperliquid, okx, shape, MarketRef, Venue, VenueError};

pub const BINANCE_TICKERS: &str = "https://fapi.binance.com/fapi/v1/ticker/24hr";
pub const BINANCE_PREMIUM: &str = "https://fapi.binance.com/fapi/v1/premiumIndex";
pub const BINANCE_FUNDING_INFO: &str = "https://fapi.binance.com/fapi/v1/fundingInfo";
pub const BYBIT_TICKERS: &str = "https://api.bybit.com/v5/market/tickers?category=linear";
pub const OKX_TICKERS: &str = "https://www.okx.com/api/v5/market/tickers?instType=SWAP";
pub const OKX_OPEN_INTEREST: &str = "https://www.okx.com/api/v5/public/open-interest?instType=SWAP";
pub const OKX_FUNDING: &str = "https://www.okx.com/api/v5/public/funding-rate?instId=ANY";
pub const BITGET_TICKERS: &str = "https://api.bitget.com/api/v2/mix/market/tickers?productType=USDT-FUTURES";
pub const BITGET_FUNDING: &str = "https://api.bitget.com/api/v2/mix/market/current-fund-rate?productType=USDT-FUTURES";
pub const HYPERLIQUID_INFO: &str = "https://api.hyperliquid.xyz/info";
pub const HYPERLIQUID_BODY: &str = r#"{"type":"metaAndAssetCtxs"}"#;

pub fn binance_open_interest_url(symbol: &str) -> String {
    format!("https://fapi.binance.com/fapi/v1/openInterest?symbol={symbol}")
}

/// One market as its exchange's lists have it now.
#[derive(Clone, Debug, PartialEq)]
pub struct Stat {
    /// This app's spelling: `BTCUSDT`, Hyperliquid's `BTCUSD`.
    pub symbol: String,
    pub last: f64,
    /// Over the last 24 hours, in percent.
    pub change_pct: Option<f64>,
    /// Quote turnover over the last 24 hours.
    pub turnover: Option<f64>,
    /// In coins.
    pub open_interest: Option<f64>,
    /// Percent per eight hours.
    pub funding: Option<f64>,
    /// The exchange's own name, where it is not `symbol`: OKX's `BTC-USDT-SWAP`, Hyperliquid's `kPEPE`.
    pub native: Option<String>,
}

/// A rate for `hours` hours, as a fraction, in percent per eight hours.
fn eight_hours(rate: Option<f64>, hours: f64) -> Option<f64> {
    rate.filter(|_| hours > 0.0).map(|r| r * 8.0 / hours * 100.0)
}

fn stat(symbol: String, last: Option<f64>, change_pct: Option<f64>, turnover: Option<f64>) -> Option<Stat> {
    let last = last.filter(|l| *l > 0.0)?;
    Some(Stat { symbol, last, change_pct, turnover, open_interest: None, funding: None, native: None })
}

fn list<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>, VenueError> {
    v.get(key).and_then(Value::as_array).ok_or_else(|| shape(format!("screener {key}")))
}

fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// Binance's perpetuals on USDT and USDC; dated contracts carry `_`. A market
/// whose day closed an hour before `now` is no longer trading.
pub fn binance_tickers(body: &str, now: i64) -> Result<Vec<Stat>, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    let rows = v.as_array().ok_or_else(|| shape("binance tickers"))?;
    Ok(rows
        .iter()
        .filter(|r| r.get("closeTime").and_then(Value::as_i64).is_some_and(|t| t > now - 3_600_000))
        .filter_map(|r| {
            let symbol = text(r, "symbol")?;
            if symbol.contains('_') || !(symbol.ends_with("USDT") || symbol.ends_with("USDC")) {
                return None;
            }
            stat(symbol.to_string(), num(r.get("lastPrice")), num(r.get("priceChangePercent")), num(r.get("quoteVolume")))
        })
        .collect())
}

/// Each market's funding period, where Binance set one other than eight hours.
pub fn binance_funding_hours(body: &str) -> Result<HashMap<String, f64>, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    let rows = v.as_array().ok_or_else(|| shape("binance funding info"))?;
    Ok(rows.iter().filter_map(|r| Some((text(r, "symbol")?.to_string(), num(r.get("fundingIntervalHours"))?))).collect())
}

/// The rate of the period now running, per eight hours.
pub fn binance_funding(body: &str, hours: &HashMap<String, f64>) -> Result<HashMap<String, f64>, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    let rows = v.as_array().ok_or_else(|| shape("binance premium index"))?;
    Ok(rows
        .iter()
        .filter_map(|r| {
            let symbol = text(r, "symbol")?;
            Some((symbol.to_string(), eight_hours(num(r.get("lastFundingRate")), hours.get(symbol).copied().unwrap_or(8.0))?))
        })
        .collect())
}

/// One market's open interest, in coins.
pub fn binance_open_interest(body: &str) -> Result<f64, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    num(v.get("openInterest")).ok_or_else(|| shape("binance open interest"))
}

/// Bybit's USDT perpetuals; its USDC ones are `…PERP`, dated ones carry `-`.
pub fn bybit_tickers(body: &str) -> Result<Vec<Stat>, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    let rows = v.get("result").map(|r| list(r, "list")).ok_or_else(|| shape("bybit result"))??;
    Ok(rows
        .iter()
        .filter_map(|r| {
            let symbol = text(r, "symbol")?;
            if symbol.contains('-') || !symbol.ends_with("USDT") {
                return None;
            }
            let mut s = stat(symbol.to_string(), num(r.get("lastPrice")), num(r.get("price24hPcnt")).map(|p| p * 100.0), num(r.get("turnover24h")))?;
            s.open_interest = num(r.get("openInterest"));
            s.funding = eight_hours(num(r.get("fundingRate")), num(r.get("fundingIntervalHour")).unwrap_or(8.0));
            Some(s)
        })
        .collect())
}

/// `BTC-USDT-SWAP` → `BTCUSDT`; inverse swaps (`-USD-`) are not this list's.
fn okx_symbol(inst: &str) -> Option<String> {
    let base = inst.strip_suffix("-USDT-SWAP").map(|b| (b, "USDT")).or_else(|| inst.strip_suffix("-USDC-SWAP").map(|b| (b, "USDC")))?;
    Some(canonical(base.0, base.1))
}

/// OKX's USDT and USDC swaps. Its day's volume is in coins.
pub fn okx_tickers(body: &str) -> Result<Vec<Stat>, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    Ok(list(&v, "data")?
        .iter()
        .filter_map(|r| {
            let inst = text(r, "instId")?;
            let last = num(r.get("last"));
            let mut s = stat(okx_symbol(inst)?, last, change(num(r.get("open24h")), last), num(r.get("volCcy24h")).zip(last).map(|(v, l)| v * l))?;
            s.native = Some(inst.to_string());
            Some(s)
        })
        .collect())
}

/// Every swap's open interest, in coins.
pub fn okx_open_interest(body: &str) -> Result<HashMap<String, f64>, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    Ok(list(&v, "data")?.iter().filter_map(|r| Some((okx_symbol(text(r, "instId")?)?, num(r.get("oiCcy"))?))).collect())
}

/// Every swap's rate for the period now running; the period is the time between
/// its settlements.
pub fn okx_funding(body: &str) -> Result<HashMap<String, f64>, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    Ok(list(&v, "data")?
        .iter()
        .filter_map(|r| {
            let hours = (num(r.get("fundingTime"))? - num(r.get("prevFundingTime"))?) / 3_600_000.0;
            Some((okx_symbol(text(r, "instId")?)?, eight_hours(num(r.get("fundingRate")), hours)?))
        })
        .collect())
}

/// Each market's funding period, in hours.
pub fn bitget_funding_hours(body: &str) -> Result<HashMap<String, f64>, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    Ok(list(&v, "data")?.iter().filter_map(|r| Some((text(r, "symbol")?.to_string(), num(r.get("fundingRateInterval"))?))).collect())
}

/// Bitget's USDT perpetuals; dated ones have a delivery time.
pub fn bitget_tickers(body: &str, hours: &HashMap<String, f64>) -> Result<Vec<Stat>, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    Ok(list(&v, "data")?
        .iter()
        .filter(|r| r.get("deliveryTime").is_none_or(Value::is_null))
        .filter_map(|r| {
            let symbol = text(r, "symbol")?;
            let mut s = stat(symbol.to_string(), num(r.get("lastPr")), num(r.get("change24h")).map(|c| c * 100.0), num(r.get("quoteVolume")))?;
            s.open_interest = num(r.get("holdingAmount"));
            s.funding = eight_hours(num(r.get("fundingRate")), hours.get(symbol).copied().unwrap_or(8.0));
            Some(s)
        })
        .collect())
}

/// Hyperliquid's own coins (not deployers' markets), funded hourly.
pub fn hyperliquid(body: &str) -> Result<Vec<Stat>, VenueError> {
    let v: Value = serde_json::from_str(body)?;
    let universe = v[0]["universe"].as_array().ok_or_else(|| shape("hyperliquid universe"))?;
    let ctxs = v[1].as_array().ok_or_else(|| shape("hyperliquid contexts"))?;
    Ok(universe
        .iter()
        .zip(ctxs)
        .filter(|(u, _)| u["isDelisted"] != true)
        .filter_map(|(u, c)| {
            let name = u["name"].as_str().filter(|n| !n.contains(':'))?;
            let last = num(c.get("midPx")).or_else(|| num(c.get("markPx")));
            let mut s = stat(canonical(&base_of(name), "USD"), last, change(num(c.get("prevDayPx")), last), num(c.get("dayNtlVlm")))?;
            s.open_interest = num(c.get("openInterest"));
            s.funding = eight_hours(num(c.get("funding")), 1.0);
            s.native = Some(name.to_string());
            Some(s)
        })
        .collect())
}

/// A day's half-hour candles of one market: its URL and, for Hyperliquid, the
/// body to post. `native` is the exchange's own name, where `Stat` gave one.
pub fn line_request(venue: &str, symbol: &str, native: Option<&str>, now: i64) -> Option<(String, Option<String>)> {
    const BARS: u32 = 48;
    let get = |url: String| Some((url, None));
    match venue {
        "binance-perp" => get(binance::klines_url(binance::default_rest(Venue::BinancePerp), &MarketRef::new(Venue::BinancePerp, symbol)?, Interval::M30, None, None, BARS)),
        "bybit-perp" => get(bybit::klines_url(bybit::REST, &MarketRef::new(Venue::BybitPerp, symbol)?, Interval::M30, None, None, BARS)),
        "okx-perp" => get(okx::klines_url(native?, Interval::M30, None, BARS)?),
        "bitget-perp" => get(bitget::klines_url(Venue::BitgetPerp, symbol, Interval::M30, None, BARS)?),
        "hyperliquid-perp" => Some((hyperliquid::INFO.to_string(), Some(hyperliquid::candles_body(native.unwrap_or(symbol.strip_suffix("USD")?), Interval::M30, now, BARS)?))),
        _ => None,
    }
}

/// The candles of `line_request`, as each half-hour's open time and close.
pub fn line_closes(venue: &str, body: &str) -> Result<Vec<(i64, f64)>, VenueError> {
    let bars = match venue {
        "binance-perp" => binance::parse_klines(body)?,
        "bybit-perp" => bybit::parse_klines(body)?,
        "okx-perp" => okx::parse_klines(Venue::OkxPerp, body)?,
        "bitget-perp" => bitget::parse_klines(body)?,
        "hyperliquid-perp" => hyperliquid::parse_klines(body)?,
        other => return Err(VenueError::Unsupported(other.to_string())),
    };
    Ok(bars.iter().filter_map(|k| Some((k.open_time, k.close.parse::<f64>().ok().filter(|c| c.is_finite() && *c > 0.0)?))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Option<f64>, b: f64) -> bool {
        a.is_some_and(|a| (a - b).abs() < 1e-9 * b.abs().max(1.0))
    }

    // Captured 2026-12-20, trimmed.
    #[test]
    fn binance_perpetuals_with_their_funding_period() {
        let now = 1_797_758_754_875;
        let tickers = r#"[
            {"closeTime":1797758754875,"lastPrice":"0.0160700","priceChangePercent":"-1.411","quoteVolume":"6644686.3308300","symbol":"1000FLOKIUSDT"},
            {"closeTime":1797758754875,"lastPrice":"46000","priceChangePercent":"1","quoteVolume":"5","symbol":"BTCUSDT_270326"},
            {"closeTime":1797600000000,"lastPrice":"1","priceChangePercent":"0","quoteVolume":"5","symbol":"GONEUSDT"},
            {"closeTime":1797758754875,"lastPrice":"46000","priceChangePercent":"0.5","quoteVolume":"9","symbol":"BTCUSDC"}]"#;
        let s = binance_tickers(tickers, now).unwrap();
        assert_eq!(s.iter().map(|s| s.symbol.as_str()).collect::<Vec<_>>(), ["1000FLOKIUSDT", "BTCUSDC"], "no dated contract, nothing that stopped trading");
        assert!(close(s[0].change_pct, -1.411) && close(s[0].turnover, 6644686.33083));
        let info = r#"[{"symbol":"GTCUSDT","adjustedFundingRateCap":"0.02","fundingIntervalHours":4,"disclaimer":false}]"#;
        let hours = binance_funding_hours(info).unwrap();
        let premium = r#"[{"symbol":"GTCUSDT","markPrice":"1","lastFundingRate":"0.00010000"},{"symbol":"BTCUSDT","lastFundingRate":"0.00010000"}]"#;
        let f = binance_funding(premium, &hours).unwrap();
        assert!(close(f.get("GTCUSDT").copied(), 0.02), "a 4-hour rate doubled to eight hours");
        assert!(close(f.get("BTCUSDT").copied(), 0.01));
        assert!(close(binance_open_interest(r#"{"symbol":"BTCUSDT","openInterest":"113021.831","time":1797758760612}"#).ok(), 113021.831));
    }

    #[test]
    fn bybit_usdt_perpetuals() {
        let body = r#"{"retCode":0,"result":{"category":"linear","list":[
            {"symbol":"XMRPERP","lastPrice":"371.68","price24hPcnt":"0.032673","openInterest":"587.82","turnover24h":"89123.6547","fundingRate":"0.00005","fundingIntervalHour":"4"},
            {"symbol":"MNTUSDT-29JAN27","lastPrice":"1","price24hPcnt":"0","turnover24h":"1"},
            {"symbol":"BTCUSDT","lastPrice":"46460.1","price24hPcnt":"-0.0112","openInterest":"52000.5","turnover24h":"2100000000.5","fundingRate":"0.00005","fundingIntervalHour":"4"}]}}"#;
        let s = bybit_tickers(body).unwrap();
        assert_eq!(s.len(), 1);
        assert!(close(s[0].change_pct, -1.12) && close(s[0].open_interest, 52000.5) && close(s[0].funding, 0.01));
    }

    #[test]
    fn okx_swaps_with_open_interest_and_funding_apart() {
        let tickers = r#"{"code":"0","data":[
            {"instType":"SWAP","instId":"BTC-USDT-SWAP","last":"46460","open24h":"47000","volCcy24h":"10000"},
            {"instType":"SWAP","instId":"BTC-USD-SWAP","last":"46460","open24h":"47000","volCcy24h":"10000"}]}"#;
        let s = okx_tickers(tickers).unwrap();
        assert_eq!(s.len(), 1, "an inverse swap is left out");
        assert_eq!(s[0].symbol, "BTCUSDT");
        assert!(close(s[0].turnover, 464_600_000.0), "coins times the price");
        let oi = okx_open_interest(r#"{"code":"0","data":[{"instId":"BTC-USDT-SWAP","instType":"SWAP","oi":"5022026.3","oiCcy":"10811.28","oiUsd":"502202629.9"}]}"#).unwrap();
        assert!(close(oi.get("BTCUSDT").copied(), 10811.28));
        let funding = r#"{"code":"0","data":[{"fundingRate":"0.00005","fundingTime":"1797768000000","instId":"CHIP-USDT-SWAP","prevFundingTime":"1797753600000"}]}"#;
        assert!(close(okx_funding(funding).unwrap().get("CHIPUSDT").copied(), 0.01), "settled every four hours");
    }

    #[test]
    fn bitget_usdt_perpetuals() {
        let tickers = r#"{"code":"00000","data":[
            {"symbol":"BTCUSDT","lastPr":"46459.6","change24h":"-0.01102","quoteVolume":"1391201768.99173","fundingRate":"0.0001","holdingAmount":"36049.7912","deliveryTime":null},
            {"symbol":"BTCUSDT0327","lastPr":"46900","change24h":"0","quoteVolume":"1","deliveryTime":"1806134400000"}]}"#;
        let hours = bitget_funding_hours(r#"{"code":"00000","data":[{"symbol":"BTCUSDT","fundingRate":"0.0001","fundingRateInterval":"8"}]}"#).unwrap();
        let s = bitget_tickers(tickers, &hours).unwrap();
        assert_eq!(s.len(), 1);
        assert!(close(s[0].change_pct, -1.102) && close(s[0].open_interest, 36049.7912) && close(s[0].funding, 0.01));
    }

    #[test]
    fn hyperliquid_coins_funded_hourly() {
        let body = r#"[{"universe":[{"szDecimals":5,"name":"BTC"},{"szDecimals":0,"name":"kPEPE"},{"szDecimals":0,"name":"OLD","isDelisted":true}]},[
            {"funding":"0.0000125","openInterest":"46885.55","prevDayPx":"47000.0","dayNtlVlm":"1321485781.96","markPx":"46464.0","midPx":"46464.5"},
            {"funding":"0.0000125","openInterest":"1000","prevDayPx":"0.01","dayNtlVlm":"10","markPx":"0.011","midPx":null},
            {"funding":"0","openInterest":"0","prevDayPx":"1","dayNtlVlm":"0","markPx":"1"}]]"#;
        let s = hyperliquid(body).unwrap();
        assert_eq!(s.iter().map(|s| s.symbol.as_str()).collect::<Vec<_>>(), ["BTCUSD", "1000PEPEUSD"]);
        assert_eq!(s[0].last, 46464.5);
        assert_eq!(s[1].last, 0.011, "the mark where there is no mid");
        assert_eq!((s[0].native.as_deref(), s[1].native.as_deref()), (Some("BTC"), Some("kPEPE")), "its own coin name, which candles are asked by");
        assert!(close(s[0].funding, 0.01));
    }

    #[test]
    fn a_day_of_half_hours_asked_of_each_exchange() {
        let now = 1_797_750_000_000;
        let url = |v: &str, s: &str, n: Option<&str>| line_request(v, s, n, now).map(|r| r.0);
        assert_eq!(url("binance-perp", "BTCUSDT", None).unwrap(), "https://fapi.binance.com/fapi/v1/klines?symbol=BTCUSDT&interval=30m&limit=48");
        assert!(url("bybit-perp", "BTCUSDT", None).unwrap().contains("category=linear&symbol=BTCUSDT&interval=30&limit=48"));
        assert!(url("okx-perp", "BTCUSDT", Some("BTC-USDT-SWAP")).unwrap().contains("instId=BTC-USDT-SWAP&bar=30m&limit=48"));
        assert_eq!(url("okx-perp", "BTCUSDT", None), None, "OKX is asked by its own name alone");
        assert!(url("bitget-perp", "BTCUSDT", None).unwrap().contains("symbol=BTCUSDT&granularity=30m&limit=48"));
        let (url, body) = line_request("hyperliquid-perp", "1000PEPEUSD", Some("kPEPE"), now).unwrap();
        assert_eq!(url, hyperliquid::INFO);
        assert!(body.unwrap().contains(r#""coin":"kPEPE""#));
        assert!(line_request("hyperliquid-perp", "BTCUSD", None, now).unwrap().1.unwrap().contains(r#""coin":"BTC""#));
        let closes = line_closes("binance-perp", r#"[[1797748200000,"1","2","0.5","1.5","10",1797749999999,"15",3,"5","7","0"]]"#).unwrap();
        assert_eq!(closes, [(1_797_748_200_000, 1.5)]);
    }

    #[test]
    fn a_broken_answer_is_an_error_not_an_empty_list() {
        assert!(bybit_tickers(r#"{"retCode":10001}"#).is_err());
        assert!(okx_tickers("not json").is_err());
        assert!(hyperliquid("[]").is_err());
    }
}
