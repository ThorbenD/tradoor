//! The Fed's target range and the two-year Treasury yield, as two daily series
//! of the `index` venue: `DFEDTARU` and `US02Y`, the names TradingView shows as
//! `FRED:DFEDTARU` and `TVC:US02Y`. A script reads both and takes the one from
//! the other (`close("index:DFEDTARU") - close("index:US02Y")`).
//!
//! Neither is read from FRED: its terms forbid keeping what its API gives, and
//! it wants a key. The numbers are the Fed's and the Treasury's own.
//!
//! - `DFEDTARU`, the upper limit of the federal funds target range: the New York
//!   Fed's effective federal funds rate answer names the range in force on each
//!   day it was published (`targetRateTo`), from 16 December 2008, when the FOMC
//!   began to set a range. FRED's series of that name is the same range.
//! - `US02Y`, the two-year yield: the "2 Yr" column of the Treasury's daily par
//!   yield curve, the figures the Fed's H.15 and FRED's `DGS2` repeat. A close, not
//!   TradingView's live quote.
//!
//! Both are on business days only, and final once published. Kept as IHSG's are
//! (`ihsg`): in partition files, a year to a file, under `{data}/series/`, all of
//! it in memory and folded into weeks and months when asked for. A bar of one
//! value has it for open, high, low and close.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::RwLock;
use std::time::Duration;

use anyhow::{anyhow, bail};
use serde_json::Value;
use tradoor_codec::{Period, RawCandle, Tier, TickCandles};
use tradoor_core::time::{iso_date, parse_iso, year_of, DAY, HOUR};
use tradoor_core::{Candle, Interval};
use tradoor_store::{now_ms, DataDir};
use tradoor_venues::{MarketRef, Venue};

/// The federal funds target range's upper limit, in percent.
pub const TARGET: &str = "DFEDTARU";
/// The two-year Treasury yield, in percent.
pub const TWO_YEAR: &str = "US02Y";

const TREASURY: &str = "https://home.treasury.gov/resource-center/data-chart-center/interest-rates/daily-treasury-rates.csv";
const NEW_YORK_FED: &str = "https://markets.newyorkfed.org/api/rates/unsecured/effr/search.json";
/// Neither is known to refuse a client that does not look like a browser, but the
/// Treasury's site is behind a firewall that sometimes does.
const BROWSER: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36";

/// The Treasury's curve starts in 1990, the Fed's range in December 2008.
const FIRST_TREASURY_YEAR: i64 = 1990;
const FIRST_TARGET_YEAR: i64 = 2008;
/// Read again this long after the last read that worked: both publish once a day.
const EVERY: i64 = 6 * HOUR;
/// What a read that adds to the files covers, back from today: holidays and a
/// late correction fall well inside it.
const RECENT_DAYS: i64 = 45;
/// A series whose newest bar is older than this is read whole, as `RECENT_DAYS` would not reach it.
const STALE: i64 = 40 * DAY;
/// Between the years of a whole read, so the first start asks politely.
const PAUSE: Duration = Duration::from_millis(300);

/// One series' bars: all in memory, written to files a year at a time.
struct Daily {
    dir: DataDir,
    market: MarketRef,
    days: RwLock<TickCandles>,
}

impl Daily {
    /// What the files hold; one that cannot be read is left out until it is next read whole.
    fn open(data_dir: &Path, symbol: &str) -> anyhow::Result<Self> {
        let dir = DataDir::new(data_dir.join("series"));
        let market = MarketRef::new(Venue::Index, symbol).ok_or_else(|| anyhow!("{symbol} is no symbol"))?;
        let days = load(&dir, &market);
        Ok(Self { dir, market, days: RwLock::new(days) })
    }

    /// The opening of the newest day kept.
    fn newest(&self) -> Option<i64> {
        self.days.read().unwrap_or_else(|e| e.into_inner()).open_time.last().copied()
    }

    /// Merge the values of `rows` (by the opening of their day) in, writing the years whose bars moved.
    fn keep(&self, rows: &BTreeMap<i64, f64>) -> anyhow::Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let prices: Vec<(i64, String)> = rows.iter().map(|(t, v)| (*t, format!("{v:.2}"))).collect();
        let raw: Vec<RawCandle<'_>> = prices
            .iter()
            .map(|(t, p)| RawCandle { open_time: *t, open: p, high: p, low: p, close: p, volume: "0", quote_volume: None, taker_buy_volume: None, trades: None })
            .collect();
        let fresh = TickCandles::from_raw(Interval::D1, &raw)?;
        let old = self.days.read().unwrap_or_else(|e| e.into_inner()).clone();
        let all = TickCandles::merge(&[old.clone(), fresh.clone()])?.ok_or_else(|| anyhow!("nothing to merge"))?;
        let mut years: Vec<Period> = fresh.open_time.iter().map(|&t| Period::containing(t, Tier::Year)).collect();
        years.dedup();
        for year in years {
            let part = all.slice(year.start(), year.end());
            if part != old.slice(year.start(), year.end()) {
                self.dir.write(&self.market, Interval::D1, year, &part)?;
            }
        }
        *self.days.write().unwrap_or_else(|e| e.into_inner()) = all;
        Ok(())
    }

    /// The bars of a length opening from `start` to `end`: the first `limit` of
    /// them when `start` is given, else the last. Counted in bars rather than
    /// time, so a holiday leaves no answer empty. None shorter than a day.
    fn bars(&self, interval: Interval, start: Option<i64>, end: Option<i64>, limit: usize) -> Vec<Candle> {
        let days = self.days.read().unwrap_or_else(|e| e.into_inner());
        let folded = match interval {
            Interval::D1 => days.to_candles(),
            Interval::W1 | Interval::Mo1 => days.aggregate(interval).to_candles(),
            _ => return Vec::new(),
        };
        let from = start.map_or(0, |s| folded.partition_point(|c| c.open_time < s));
        let to = end.map_or(folded.len(), |e| folded.partition_point(|c| c.open_time <= e)).max(from);
        let range = &folded[from..to];
        let cut = range.len().saturating_sub(limit);
        if start.is_some() { range[..range.len() - cut].to_vec() } else { range[cut..].to_vec() }
    }
}

fn load(dir: &DataDir, market: &MarketRef) -> TickCandles {
    let parts: Vec<TickCandles> = dir
        .periods(market, Interval::D1)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|year| match dir.read(market, Interval::D1, year) {
            Ok(part) => part,
            Err(e) => {
                tracing::warn!(error = %e, year = year.name(), "reading a rates partition");
                None
            }
        })
        .collect();
    TickCandles::merge(&parts).ok().flatten().unwrap_or_else(|| TickCandles::empty(Interval::D1))
}

/// Both series, and when they were last read.
pub struct Rates {
    target: Daily,
    two_year: Daily,
    /// When this process last read both without trouble; 0 before it has.
    read: AtomicI64,
}

impl Rates {
    pub fn open(data_dir: &Path) -> anyhow::Result<Self> {
        Ok(Self { target: Daily::open(data_dir, TARGET)?, two_year: Daily::open(data_dir, TWO_YEAR)?, read: AtomicI64::new(0) })
    }

    /// Whether a read has come due since the last one that worked.
    pub fn due(&self, now: i64) -> bool {
        let read = self.read.load(Ordering::Relaxed);
        read == 0 || now - read >= EVERY
    }

    /// Read both sources and keep the days that are new or corrected. Each
    /// keeps what it read, so one source's trouble costs the other nothing.
    pub async fn refresh(&self, http: &reqwest::Client) -> anyhow::Result<()> {
        let now = now_ms();
        let (target, two_year) = tokio::join!(self.read_target(http, now), self.read_two_year(http, now));
        target.and(two_year)?;
        self.read.store(now, Ordering::Relaxed);
        Ok(())
    }

    /// The newest bars of a series by symbol, of a length (see `Daily::bars`); none for a symbol that is neither.
    pub fn bars(&self, symbol: &str, interval: Interval, start: Option<i64>, end: Option<i64>, limit: usize) -> Vec<Candle> {
        match symbol {
            TARGET => self.target.bars(interval, start, end, limit),
            TWO_YEAR => self.two_year.bars(interval, start, end, limit),
            _ => Vec::new(),
        }
    }

    async fn read_target(&self, http: &reqwest::Client, now: i64) -> anyhow::Result<()> {
        let year = year_of(now);
        if stale(&self.target, now) {
            for y in FIRST_TARGET_YEAR..=year {
                let end = if y == year { iso_date(now) } else { format!("{y}-12-31") };
                self.keep_target(http, &format!("{y}-01-01"), &end).await?;
                if y < year {
                    tokio::time::sleep(PAUSE).await;
                }
            }
            return Ok(());
        }
        self.keep_target(http, &iso_date(now - RECENT_DAYS * DAY), &iso_date(now)).await
    }

    async fn keep_target(&self, http: &reqwest::Client, from: &str, to: &str) -> anyhow::Result<()> {
        let body = fetch(http, &format!("{NEW_YORK_FED}?startDate={from}&endDate={to}")).await?;
        let answer: Value = serde_json::from_str(&body)?;
        self.target.keep(&target_days(&answer)?)
    }

    async fn read_two_year(&self, http: &reqwest::Client, now: i64) -> anyhow::Result<()> {
        let year = year_of(now);
        let first = if stale(&self.two_year, now) { FIRST_TREASURY_YEAR } else { year_of(now - RECENT_DAYS * DAY) };
        for y in first..=year {
            let body = fetch(http, &format!("{TREASURY}/{y}/all?type=daily_treasury_yield_curve&field_tdr_date_value={y}&page&_format=csv")).await?;
            self.two_year.keep(&treasury_days(&body)?)?;
            if y < year {
                tokio::time::sleep(PAUSE).await;
            }
        }
        Ok(())
    }
}

/// Whether a series is empty or too old for a recent read to reach it.
fn stale(series: &Daily, now: i64) -> bool {
    series.newest().is_none_or(|newest| now - newest > STALE)
}

async fn fetch(http: &reqwest::Client, url: &str) -> anyhow::Result<String> {
    let resp = http.get(url).header(reqwest::header::USER_AGENT, BROWSER).send().await?;
    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        bail!("{status} from {url}");
    }
    Ok(body)
}

/// The two-year yield by the opening of its day, from one year's CSV of the
/// Treasury's par yield curve: a header (`Date,1 Mo,…,2 Yr,…`) and a row a day,
/// its date written `MM/DD/YYYY`. An answer with no `2 Yr` column is not the
/// curve (an error page, say) and is refused.
fn treasury_days(csv: &str) -> anyhow::Result<BTreeMap<i64, f64>> {
    let mut lines = csv.lines();
    let header = lines.next().ok_or_else(|| anyhow!("an empty answer from the Treasury"))?;
    let column = header
        .trim_start_matches('\u{feff}')
        .split(',')
        .position(|cell| cell.trim().trim_matches('"') == "2 Yr")
        .ok_or_else(|| anyhow!("no 2 Yr column in the Treasury's answer"))?;
    let mut days = BTreeMap::new();
    for line in lines {
        let cells: Vec<&str> = line.split(',').map(|cell| cell.trim().trim_matches('"')).collect();
        let (Some(day), Some(value)) = (cells.first().and_then(|date| us_date(date)), cells.get(column).and_then(|v| v.parse::<f64>().ok())) else { continue };
        if value.is_finite() && value > 0.0 {
            days.insert(day, value);
        }
    }
    Ok(days)
}

/// `01/06/2026` as the opening of that day.
fn us_date(date: &str) -> Option<i64> {
    let mut parts = date.split('/');
    let (month, day, year) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || year.len() != 4 {
        return None;
    }
    parse_iso(&format!("{year}-{month:0>2}-{day:0>2}"))
}

/// The target range's upper limit by the opening of its day, from the New York
/// Fed's rates answer. A day before the Fed set a range names `targetRateFrom`
/// alone, and is left out.
fn target_days(answer: &Value) -> anyhow::Result<BTreeMap<i64, f64>> {
    let rows = answer["refRates"].as_array().or_else(|| answer.as_array()).ok_or_else(|| anyhow!("no rates in the New York Fed's answer"))?;
    let mut days = BTreeMap::new();
    for row in rows {
        let (Some(day), Some(upper)) = (row["effectiveDate"].as_str().and_then(parse_iso), row["targetRateTo"].as_f64()) else { continue };
        if upper.is_finite() && upper > 0.0 {
            days.insert(day, upper);
        }
    }
    Ok(days)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Midnight UTC of Tuesday 6 January 2026, and of the days before it.
    const TUESDAY: i64 = 1_767_657_600_000;

    const CSV: &str = "Date,1 Mo,1.5 Month,2 Mo,3 Mo,4 Mo,6 Mo,1 Yr,2 Yr,3 Yr,5 Yr,7 Yr,10 Yr,20 Yr,30 Yr\n\
        01/06/2026,3.70,3.70,3.61,3.63,3.58,3.56,3.48,3.47,3.54,3.72,3.93,4.18,4.80,4.86\n\
        01/05/2026,3.71,3.68,3.64,3.64,3.61,3.57,3.47,3.46,3.53,3.71,3.92,4.17,4.79,4.85\n\
        01/02/2026,3.72,3.71,3.66,3.65,3.62,3.58,3.47,3.47,3.55,3.74,3.95,4.19,4.81,4.86\n";

    #[test]
    fn the_two_year_column_is_read_by_name() {
        let days = treasury_days(CSV).unwrap();
        assert_eq!(days.len(), 3);
        assert_eq!(days.get(&TUESDAY), Some(&3.47));
        assert_eq!(days.get(&(TUESDAY - DAY)), Some(&3.46));
        // An older year has fewer columns, and the two-year one has moved.
        let old = "Date,1 Mo,3 Mo,6 Mo,1 Yr,2 Yr,3 Yr\n01/06/2020,1.54,1.55,1.56,1.56,1.52,1.54\n";
        assert_eq!(treasury_days(old).unwrap().get(&(TUESDAY - 2192 * DAY)), Some(&1.52));
    }

    #[test]
    fn what_is_not_the_curve_is_refused() {
        assert!(treasury_days("<html><body>Access denied</body></html>").is_err());
        assert!(treasury_days("").is_err());
        // A day without a value, or with a bad date, is left out.
        let days = treasury_days("Date,2 Yr\n01/06/2026,\n01/05/2026,N/A\nsoon,3.4\n01/02/2026,3.47\n").unwrap();
        assert_eq!(days.keys().copied().collect::<Vec<_>>(), [TUESDAY - 4 * DAY]);
    }

    #[test]
    fn the_range_is_read_from_its_upper_limit() {
        let answer = serde_json::json!({ "refRates": [
            { "effectiveDate": "2026-01-06", "type": "EFFR", "percentRate": 3.64, "targetRateFrom": 3.50, "targetRateTo": 3.75 },
            { "effectiveDate": "2008-12-16", "type": "EFFR", "percentRate": 0.17, "targetRateFrom": 0.00, "targetRateTo": 0.25 },
            { "effectiveDate": "2008-12-15", "type": "EFFR", "percentRate": 0.18, "targetRateFrom": 1.00 },
        ] });
        let days = target_days(&answer).unwrap();
        assert_eq!(days.len(), 2, "no range before 16 December 2008");
        assert_eq!(days.get(&TUESDAY), Some(&3.75));
        assert!(target_days(&serde_json::json!({ "error": "no" })).is_err());
        assert_eq!(target_days(&serde_json::json!([{ "effectiveDate": "2026-01-06", "targetRateTo": 3.75 }])).unwrap().len(), 1);
    }

    #[test]
    fn days_are_kept_in_files_and_folded() {
        let root = std::env::temp_dir().join(format!("tradoor-rates-{}", std::process::id()));
        let rates = Rates::open(&root).unwrap();
        // 31 December 2025, then Monday and Tuesday of the week above.
        let rows = BTreeMap::from([(TUESDAY - 6 * DAY, 3.5), (TUESDAY - DAY, 3.46), (TUESDAY, 3.47)]);
        rates.two_year.keep(&rows).unwrap();
        // A correction of Tuesday.
        rates.two_year.keep(&BTreeMap::from([(TUESDAY, 3.48)])).unwrap();
        let again = Rates::open(&root).unwrap();
        assert_eq!(again.bars(TWO_YEAR, Interval::D1, None, None, 10).iter().map(|c| c.close).collect::<Vec<_>>(), [3.5, 3.46, 3.48]);
        assert_eq!(again.bars(TWO_YEAR, Interval::W1, None, None, 1).iter().map(|c| (c.open, c.close)).collect::<Vec<_>>(), [(3.46, 3.48)]);
        assert!(again.bars(TARGET, Interval::D1, None, None, 10).is_empty(), "the other series is its own");
        assert!(again.bars("NO", Interval::D1, None, None, 10).is_empty() && again.bars(TWO_YEAR, Interval::H1, None, None, 10).is_empty());
        assert_eq!(std::fs::read_dir(root.join("series/index/US02Y/1d")).unwrap().count(), 2, "a file a year");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_read_comes_due_after_its_hours() {
        let rates = Rates::open(&std::env::temp_dir().join(format!("tradoor-rates-due-{}", std::process::id()))).unwrap();
        assert!(rates.due(TUESDAY), "never read");
        rates.read.store(TUESDAY, Ordering::Relaxed);
        assert!(!rates.due(TUESDAY + EVERY - 1) && rates.due(TUESDAY + EVERY));
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("tradoor-rates-due-{}", std::process::id())));
    }
}
