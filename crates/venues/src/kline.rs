//! A kline as an exchange sent it, before parsing into ticks.

use tradoor_codec::{CodecError, RawCandle, TickCandles};
use tradoor_core::Interval;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnedKline {
    pub open_time: i64,
    pub open: String,
    pub high: String,
    pub low: String,
    pub close: String,
    pub volume: String,
    pub quote_volume: Option<String>,
    pub taker_buy_volume: Option<String>,
    pub trades: Option<u64>,
}

impl OwnedKline {
    pub fn as_raw(&self) -> RawCandle<'_> {
        RawCandle {
            open_time: self.open_time,
            open: &self.open,
            high: &self.high,
            low: &self.low,
            close: &self.close,
            volume: &self.volume,
            quote_volume: self.quote_volume.as_deref(),
            taker_buy_volume: self.taker_buy_volume.as_deref(),
            trades: self.trades,
        }
    }
}

/// A number an exchange sent as a JSON number, as the decimal text a kline
/// keeps: never in exponent form (`1e-5`), which the codec does not read.
pub fn decimal(v: &serde_json::Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        return Some(s.to_string());
    }
    let f = v.as_f64()?;
    let text = f.to_string();
    if !text.contains(['e', 'E']) {
        return Some(text);
    }
    let fixed = format!("{f:.12}");
    Some(fixed.trim_end_matches('0').trim_end_matches('.').to_string())
}

/// Decimal text an exchange computed in floats (`3.372300000000001`), to eight
/// decimals: its noise would otherwise set the file's scale fifteen places deep.
pub fn rounded(text: &str) -> Option<String> {
    let f: f64 = text.trim().parse().ok()?;
    let fixed = format!("{f:.8}");
    Some(fixed.trim_end_matches('0').trim_end_matches('.').to_string())
}

pub fn to_ticks(interval: Interval, klines: &[OwnedKline]) -> Result<TickCandles, CodecError> {
    let raw: Vec<RawCandle<'_>> = klines.iter().map(OwnedKline::as_raw).collect();
    TickCandles::from_raw(interval, &raw)
}
