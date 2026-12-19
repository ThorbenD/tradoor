//! Hyperliquid minutes from Hydromancer's Reservoir, the free copy on Hugging
//! Face (CC BY 4.0, credited on the page): one Parquet file of every market's
//! minute bars a UTC day, from 2025-11-18. Hyperliquid itself serves only its
//! last 5,000 bars, so these are the minutes from before the recorder began.
//!
//! Each day is fetched once and kept as day files of the markets asked for; a
//! day already stored is left as it is. The usual sync then folds the days into
//! months and rolls them up, as it does for the recorder's own days.

use anyhow::{Context, bail};
use bytes::Bytes;
use parquet::file::reader::{FileReader, SerializedFileReader};
use parquet::record::Field;
use std::collections::HashMap;
use tradoor_codec::{Period, RawCandle, TickCandles, Tier};
use tradoor_core::Interval;
use tradoor_store::DataDir;
use tradoor_venues::{MarketRef, Venue};

const DAY: i64 = 86_400_000;
const URL: &str = "https://huggingface.co/datasets/Hydromancer/hyperliquid-reservoir/resolve/main/candles_1m/candles_1m_";
/// The first day of the copy.
pub const FIRST: &str = "2025-11-18";

/// One minute bar as the file has it, prices and volume as decimal text.
struct Bar {
    open_time: i64,
    ohlcv: [String; 5],
}

/// A Parquet DECIMAL as plain decimal text, trailing zeros dropped (63.9230000000 → 63.923).
fn decimal(bytes: &[u8], scale: i32) -> String {
    let mut value: i128 = if bytes.first().is_some_and(|b| b & 0x80 != 0) { -1 } else { 0 };
    for b in bytes {
        value = (value << 8) | i128::from(*b);
    }
    let negative = value < 0;
    let digits = value.unsigned_abs().to_string();
    let scale = usize::try_from(scale).unwrap_or(0);
    let padded = format!("{digits:0>width$}", width = scale + 1);
    let (int, frac) = padded.split_at(padded.len() - scale);
    let frac = frac.trim_end_matches('0');
    let text = if frac.is_empty() { int.to_string() } else { format!("{int}.{frac}") };
    if negative { format!("-{text}") } else { text }
}

/// The perpetuals' bars of the coins wanted (`HYPE`, `xyz:GOLD`), by coin.
fn read_day(body: Bytes, wanted: &[&str]) -> anyhow::Result<HashMap<String, Vec<Bar>>> {
    let reader = SerializedFileReader::new(body).context("not a Parquet file")?;
    let mut out: HashMap<String, Vec<Bar>> = HashMap::new();
    for row in reader.get_row_iter(None)? {
        let row = row?;
        let (mut time, mut coin, mut class) = (None, None, None);
        let mut ohlcv: [Option<String>; 5] = Default::default();
        for (name, field) in row.get_column_iter() {
            match (name.as_str(), field) {
                ("minute", Field::TimestampMicros(us)) => time = Some(us / 1000),
                ("minute", Field::TimestampMillis(ms)) => time = Some(*ms),
                ("coin", Field::Str(s)) => coin = Some(s.as_str()),
                ("asset_class", Field::Str(s)) => class = Some(s.as_str()),
                (key @ ("open" | "high" | "low" | "close" | "volume"), Field::Decimal(d)) => {
                    let i = ["open", "high", "low", "close", "volume"].iter().position(|k| k == &key).unwrap_or(0);
                    ohlcv[i] = Some(decimal(d.data(), d.scale()));
                }
                _ => {}
            }
        }
        let (Some(coin), Some(time)) = (coin, time) else { continue };
        if class != Some("perp") || !wanted.contains(&coin) {
            continue;
        }
        let [Some(o), Some(h), Some(l), Some(c), Some(v)] = ohlcv else { bail!("a {coin} bar without prices") };
        out.entry(coin.to_string()).or_default().push(Bar { open_time: time, ohlcv: [o, h, l, c, v] });
    }
    for bars in out.values_mut() {
        bars.sort_by_key(|b| b.open_time);
    }
    Ok(out)
}

/// Day files for `markets` (Hyperliquid perpetuals) from `from` to `to`, UTC days.
/// Returns the days written.
pub async fn import(data: &DataDir, markets: &[MarketRef], from: i64, to: i64) -> anyhow::Result<usize> {
    if let Some(m) = markets.iter().find(|m| m.venue != Venue::HyperliquidPerp) {
        bail!("{m}: Hydromancer's copy is Hyperliquid's perpetuals only");
    }
    let coins: Vec<(MarketRef, String)> = markets.iter().map(|m| (m.clone(), tradoor_venues::source::native_name(m.venue, &m.symbol))).collect();
    let http = reqwest::Client::builder().user_agent("tradoor-backfill").build()?;
    let mut written = 0;
    let mut day = Interval::D1.align(from);
    while day <= to {
        let period = Period::containing(day, Tier::Day);
        let wanted: Vec<&str> = coins.iter().filter(|(m, _)| !data.exists(m, Interval::M1, period)).map(|(_, c)| c.as_str()).collect();
        if !wanted.is_empty() {
            let url = format!("{URL}{}.parquet", period.name());
            let resp = http.get(&url).send().await.with_context(|| url.clone())?;
            if resp.status() == reqwest::StatusCode::NOT_FOUND {
                tracing::warn!(day = %period.name(), "not in Hydromancer's copy");
            } else {
                let body = resp.error_for_status().with_context(|| url.clone())?.bytes().await?;
                let bars = read_day(body, &wanted)?;
                for (market, coin) in &coins {
                    let Some(bars) = bars.get(coin) else { continue };
                    let rows: Vec<RawCandle<'_>> = bars
                        .iter()
                        .map(|b| RawCandle { open_time: b.open_time, open: &b.ohlcv[0], high: &b.ohlcv[1], low: &b.ohlcv[2], close: &b.ohlcv[3], volume: &b.ohlcv[4], quote_volume: None, taker_buy_volume: None, trades: None })
                        .collect();
                    data.write(market, Interval::M1, period, &TickCandles::from_raw(Interval::M1, &rows)?)?;
                    written += 1;
                }
                tracing::info!(day = %period.name(), markets = bars.len(), "day kept");
            }
        }
        day += DAY;
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::decimal;

    #[test]
    fn parquet_decimals_read_as_plain_text() {
        // 63.923 at scale 10: 639230000000.
        assert_eq!(decimal(&639_230_000_000i128.to_be_bytes()[8..], 10), "63.923");
        assert_eq!(decimal(&[0x00, 0x64], 2), "1");
        assert_eq!(decimal(&5i128.to_be_bytes(), 10), "0.0000000005");
        assert_eq!(decimal(&(-150i128).to_be_bytes(), 2), "-1.5");
    }
}
