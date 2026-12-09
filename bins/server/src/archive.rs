//! The recorded metrics kept for good, in compressed files rather than the
//! database: `{data}/metrics/{kind}/{COIN}/{step}/{period}.tds.gz` (TDS1, see
//! docs/format.md). The finest step goes in day files, hours in month files,
//! days in year files. The database holds only what is not yet a closed day;
//! each day, once closed, is written here and rolled up into its hour and day.
//! History from before the recording (a one-time backfill) sits in the hour
//! and day files too, under what was recorded.

use std::path::{Path, PathBuf};

use tradoor_codec::Series;

pub const MINUTE: i64 = 60_000;
pub const HOUR: i64 = 3_600_000;
pub const DAY: i64 = 86_400_000;

/// How a column folds into a longer step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    Sum,
    Mean,
    Last,
}

pub struct Kind {
    pub name: &'static str,
    /// The step it is recorded at.
    pub step: i64,
    pub scales: &'static [u8],
    pub fold: Fold,
}

/// Coins long, coins short, then the same in dollars, summed over the exchanges.
pub const LIQUIDATIONS: Kind = Kind { name: "liquidations", step: MINUTE, scales: &[4, 4, 2, 2], fold: Fold::Sum };
/// The percentage of accounts long on Binance, Bybit and OKX.
pub const LONG_SHORT: Kind = Kind { name: "long-short", step: 5 * MINUTE, scales: &[4, 4, 4], fold: Fold::Mean };
/// The open-interest-weighted funding rate, percent per eight hours.
pub const FUNDING: Kind = Kind { name: "funding", step: HOUR, scales: &[6], fold: Fold::Mean };
/// Each venue's open interest in coins, in `open_interest::OiVenue::ALL` order.
pub const OPEN_INTEREST: Kind = Kind { name: "open-interest", step: HOUR, scales: &[4; 15], fold: Fold::Last };

pub fn step_name(step: i64) -> String {
    match step {
        s if s % DAY == 0 => format!("{}d", s / DAY),
        s if s % HOUR == 0 => format!("{}h", s / HOUR),
        s => format!("{}m", s / MINUTE),
    }
}

/// Days from 1970-01-01 to a civil date, and back (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The file period holding `time` at `step`: its name, start and end.
pub fn period(step: i64, time: i64) -> (String, i64, i64) {
    let (y, m, d) = civil(time.div_euclid(DAY));
    if step < HOUR {
        let start = days_from_civil(y, m, d) * DAY;
        (format!("{y:04}-{m:02}-{d:02}"), start, start + DAY)
    } else if step < DAY {
        let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
        (format!("{y:04}-{m:02}"), days_from_civil(y, m, 1) * DAY, days_from_civil(ny, nm, 1) * DAY)
    } else {
        (format!("{y:04}"), days_from_civil(y, 1, 1) * DAY, days_from_civil(y + 1, 1, 1) * DAY)
    }
}

/// `rows` folded into steps of `step`: each row lands in the step holding it.
pub fn fold(rows: &Series, step: i64, how: Fold) -> Series {
    let mut out = Series::empty(step, &rows.scales);
    let width = rows.cols.len();
    let mut i = 0;
    while i < rows.len() {
        let b = rows.time[i] - rows.time[i].rem_euclid(step);
        let mut acc = vec![f64::NAN; width];
        let mut count = vec![0u32; width];
        while i < rows.len() && rows.time[i] - rows.time[i].rem_euclid(step) == b {
            for c in 0..width {
                let v = rows.cols[c][i];
                if !v.is_finite() {
                    continue;
                }
                acc[c] = match how {
                    Fold::Last => v,
                    _ if acc[c].is_finite() => acc[c] + v,
                    _ => v,
                };
                count[c] += 1;
            }
            i += 1;
        }
        if how == Fold::Mean {
            for c in 0..width {
                if count[c] > 0 {
                    acc[c] /= count[c] as f64;
                }
            }
        }
        out.push(b, &acc);
    }
    out
}

pub struct Archive {
    root: PathBuf,
}

impl Archive {
    pub fn new(data_dir: &Path) -> Self {
        Self { root: data_dir.join("metrics") }
    }

    fn dir(&self, kind: &Kind, coin: &str, step: i64) -> PathBuf {
        self.root.join(kind.name).join(coin).join(step_name(step))
    }

    fn path(&self, kind: &Kind, coin: &str, step: i64, name: &str) -> PathBuf {
        self.dir(kind, coin, step).join(format!("{name}.tds.gz"))
    }

    /// The steps kept for a kind: its own, then hours and days.
    pub fn levels(kind: &Kind) -> Vec<i64> {
        let mut out = vec![kind.step];
        for s in [HOUR, DAY] {
            if s > kind.step {
                out.push(s);
            }
        }
        out
    }

    fn marker(&self, kind: &Kind) -> PathBuf {
        self.root.join(kind.name).join("closed")
    }

    /// The end of the last day closed into the files, every coin's: the
    /// database holds what follows.
    pub fn closed(&self, kind: &Kind) -> Option<i64> {
        std::fs::read_to_string(self.marker(kind)).ok()?.trim().parse().ok()
    }

    pub fn mark_closed(&self, kind: &Kind, end: i64) -> anyhow::Result<()> {
        let marker = self.marker(kind);
        if let Some(dir) = marker.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = marker.with_extension("tmp");
        std::fs::write(&tmp, end.to_string())?;
        std::fs::rename(&tmp, &marker)?;
        Ok(())
    }

    fn read_file(path: &Path) -> Option<Series> {
        let bytes = std::fs::read(path).ok()?;
        match Series::decode_gz(&bytes) {
            Ok(s) => Some(s),
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "unreadable metric file left out");
                None
            }
        }
    }

    fn write_file(path: &Path, rows: &Series) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("gz.tmp");
        std::fs::write(&tmp, rows.encode_gz()?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    /// `rows` (all at `step`) merged into their files. Where a file has a row
    /// at the same time, `over` decides which wins: the new rows, or the kept.
    pub fn put(&self, kind: &Kind, coin: &str, step: i64, rows: &Series, over: bool) -> anyhow::Result<()> {
        let mut i = 0;
        while i < rows.len() {
            let (name, start, end) = period(step, rows.time[i]);
            let j = rows.time.partition_point(|&t| t < end);
            let part = rows.slice(start, end);
            let path = self.path(kind, coin, step, &name);
            let merged = match Self::read_file(&path) {
                Some(old) if over => part.merge(&old),
                Some(old) => old.merge(&part),
                None => part,
            };
            Self::write_file(&path, &merged)?;
            i = j.max(i + 1);
        }
        Ok(())
    }

    /// A closed day as recorded (rows at the kind's own step, all within the
    /// day): into its files over anything kept there, rolled into its hours
    /// and its day. The day is marked closed once every coin's is in.
    pub fn close_day(&self, kind: &Kind, coin: &str, day: i64, rows: &Series) -> anyhow::Result<()> {
        let rows = rows.slice(day, day + DAY);
        if !rows.is_empty() {
            if kind.step < HOUR {
                let (name, _, _) = period(kind.step, day);
                Self::write_file(&self.path(kind, coin, kind.step, &name), &rows)?;
            } else {
                self.put(kind, coin, kind.step, &rows, true)?;
            }
            for step in Self::levels(kind).into_iter().skip(1) {
                self.put(kind, coin, step, &fold(&rows, step, kind.fold), true)?;
            }
        }
        Ok(())
    }

    /// History from before the recording (a backfill): rows at `step` under
    /// anything kept, folded into the longer levels under what is kept there.
    pub fn add(&self, kind: &Kind, coin: &str, step: i64, rows: &Series) -> anyhow::Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        self.put(kind, coin, step, rows, false)?;
        for level in Self::levels(kind).into_iter().filter(|&l| l > step) {
            self.put(kind, coin, level, &fold(rows, level, kind.fold), false)?;
        }
        Ok(())
    }

    fn read_level(&self, kind: &Kind, coin: &str, step: i64, from: i64, to: i64) -> Series {
        let mut out = Series::empty(step, kind.scales);
        let Ok(entries) = std::fs::read_dir(self.dir(kind, coin, step)) else { return out };
        let mut names: Vec<String> = entries.filter_map(|e| e.ok()?.file_name().into_string().ok()).filter_map(|n| n.strip_suffix(".tds.gz").map(str::to_string)).collect();
        names.sort();
        for name in names {
            // A period's start from its name; files wholly outside the range are not opened.
            let start = match name.split('-').map(|p| p.parse::<i64>().ok()).collect::<Option<Vec<_>>>().as_deref() {
                Some([y]) => days_from_civil(*y, 1, 1) * DAY,
                Some([y, m]) => days_from_civil(*y, *m, 1) * DAY,
                Some([y, m, d]) => days_from_civil(*y, *m, *d) * DAY,
                _ => continue,
            };
            let (_, s, end) = period(step, start);
            if s != start || end <= from || start >= to {
                continue;
            }
            if let Some(part) = Self::read_file(&self.dir(kind, coin, step).join(format!("{name}.tds.gz"))) {
                out = out.merge(&part.slice(from, to));
            }
        }
        out
    }

    /// The kept rows from `from` to `to`, for reading in steps of `want`: the
    /// longest level not longer than it, and where that level has not begun
    /// yet, the longer ones. Each row comes with the step it covers.
    pub fn read(&self, kind: &Kind, coin: &str, from: i64, to: i64, want: i64) -> Vec<(i64, i64, Vec<f64>)> {
        let levels = Self::levels(kind);
        let first = levels.iter().rposition(|&s| s <= want).unwrap_or(0);
        let mut out: Vec<(i64, i64, Vec<f64>)> = Vec::new();
        let mut begins = to;
        for &step in &levels[first..] {
            let rows = self.read_level(kind, coin, step, from, begins);
            // A longer row is used only where it lies wholly before the shorter level begins.
            let mut earliest = begins;
            for r in 0..rows.len() {
                let t = rows.time[r];
                if t + step <= begins {
                    out.push((t, step, rows.row(r)));
                    earliest = earliest.min(t);
                }
            }
            begins = earliest;
        }
        out.sort_by_key(|r| r.0);
        out
    }

    /// When the kept history begins, if any is kept.
    pub fn since(&self, kind: &Kind, coin: &str) -> Option<i64> {
        Self::levels(kind)
            .into_iter()
            .filter_map(|step| {
                let mut names: Vec<String> = std::fs::read_dir(self.dir(kind, coin, step)).ok()?.filter_map(|e| e.ok()?.file_name().into_string().ok()).filter(|n| n.ends_with(".tds.gz")).collect();
                names.sort();
                names.iter().find_map(|n| Self::read_file(&self.dir(kind, coin, step).join(n)).and_then(|s| s.time.first().copied()))
            })
            .min()
    }
}

/// Where a kind's not-yet-closed rows live in the database, and how a day of
/// them is read: `(coin, time, columns…)` ordered by coin and time, or for
/// open interest `(coin, hour, venue, oi)` to be spread over the venues.
pub struct Source {
    pub kind: &'static Kind,
    pub day: &'static str,
    pub venues: bool,
    /// The table whose closed rows go once they are in the files.
    pub drop: Option<&'static str>,
}

pub const SOURCES: [Source; 4] = [
    Source {
        kind: &LIQUIDATIONS,
        day: "SELECT coin, time, long_qty, short_qty, long_usd, short_usd FROM liquidation_minute WHERE time >= $1 AND time < $2 ORDER BY coin, time",
        venues: false,
        drop: Some("liquidation_minute"),
    },
    Source {
        kind: &LONG_SHORT,
        day: "SELECT coin, time, binance, bybit, okx FROM long_short WHERE time >= $1 AND time < $2 ORDER BY coin, time",
        venues: false,
        drop: Some("long_short"),
    },
    Source {
        kind: &FUNDING,
        day: "SELECT coin, (time / 3600000) * 3600000 AS h, AVG(rate) FROM funding WHERE time >= $1 AND time < $2 GROUP BY coin, h ORDER BY coin, h",
        venues: false,
        drop: None,
    },
    Source {
        kind: &OPEN_INTEREST,
        day: "SELECT DISTINCT ON (coin, venue, h) coin, (time / 3600000) * 3600000 AS h, venue, oi FROM open_interest WHERE time >= $1 AND time < $2 ORDER BY coin, venue, h, time DESC",
        venues: true,
        drop: None,
    },
];

/// Late hits are still being added this long after a minute ends.
const SETTLE_MS: i64 = 20 * MINUTE;

/// Each kind's days, once closed, into the files, oldest first; checked hourly.
pub fn start(pool: deadpool_postgres::Pool, archive: std::sync::Arc<Archive>) {
    tokio::spawn(async move {
        let mut every = tokio::time::interval(std::time::Duration::from_secs(3_600));
        loop {
            every.tick().await;
            for source in &SOURCES {
                if let Err(e) = close(&pool, &archive, source).await {
                    tracing::error!(kind = source.kind.name, error = %e, "closing days into the metric files");
                }
            }
            if let Err(e) = file_old_open_interest(&pool, &archive).await {
                tracing::error!(error = %e, "filing old open interest");
            }
        }
    });
}

/// Open interest's hourly rows past the database's five weeks, into the files and out of
/// the table: a day recorded here is in them already, a backfilled one goes in under it.
/// The chart reads the files before a venue's first row, the liquidation map the table.
async fn file_old_open_interest(pool: &deadpool_postgres::Pool, archive: &Archive) -> anyhow::Result<()> {
    let client = pool.get().await?;
    let before = crate::liquidations::now_ms() - crate::open_interest::KEEP_MS;
    let before = before - before.rem_euclid(DAY);
    // A coin at a time: the first run carries a year of every coin's hours.
    let coins: Vec<String> = client.query("SELECT DISTINCT coin FROM open_interest WHERE time < $1", &[&before]).await?.iter().map(|r| r.get(0)).collect();
    let width = OPEN_INTEREST.scales.len();
    let mut moved = 0;
    for coin in &coins {
        let rows = client.query("SELECT time, venue, oi FROM open_interest WHERE coin = $1 AND time < $2 AND time % 3600000 = 0 ORDER BY time", &[coin, &before]).await?;
        let mut series = Series::empty(HOUR, OPEN_INTEREST.scales);
        for r in &rows {
            let time: i64 = r.get(0);
            let venue: String = r.get(1);
            let Some(col) = crate::open_interest::OiVenue::ALL.iter().position(|v| v.id() == venue) else { continue };
            if series.time.last() != Some(&time) {
                series.push(time, &vec![f64::NAN; width]);
            }
            let at = series.len() - 1;
            series.cols[col][at] = r.get(2);
        }
        archive.add(&OPEN_INTEREST, coin, HOUR, &series)?;
        moved += client.execute("DELETE FROM open_interest WHERE coin = $1 AND time < $2", &[coin, &before]).await?;
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    if moved > 0 {
        tracing::info!(rows = moved, coins = coins.len(), "open interest past five weeks moved into the metric files");
    }
    Ok(())
}

async fn close(pool: &deadpool_postgres::Pool, archive: &Archive, source: &Source) -> anyhow::Result<()> {
    let kind = source.kind;
    let client = pool.get().await?;
    let table = source.drop.unwrap_or(if source.venues { "open_interest" } else { "funding" });
    let mut day = match archive.closed(kind) {
        Some(end) => end,
        None => match client.query_one(&format!("SELECT MIN(time) FROM {table}"), &[]).await?.get::<_, Option<i64>>(0) {
            Some(t) => t - t.rem_euclid(DAY),
            None => return Ok(()),
        },
    };
    let now = crate::liquidations::now_ms();
    let mut closed = 0;
    while day + DAY + SETTLE_MS <= now {
        let rows = client.query(source.day, &[&day, &(day + DAY)]).await?;
        let width = kind.scales.len();
        let mut per_coin: Vec<(String, Series)> = Vec::new();
        for r in &rows {
            let coin: String = r.get(0);
            let time: i64 = r.get(1);
            if per_coin.last().is_none_or(|(c, _)| *c != coin) {
                per_coin.push((coin, Series::empty(kind.step, kind.scales)));
            }
            let series = &mut per_coin.last_mut().expect("just pushed").1;
            let row: Vec<f64> = if source.venues {
                let mut row = vec![f64::NAN; width];
                let venue: String = r.get(2);
                if let Some(i) = crate::open_interest::OiVenue::ALL.iter().position(|v| v.id() == venue) {
                    row[i] = r.get(3);
                }
                row
            } else {
                (0..width).map(|c| r.get::<_, Option<f64>>(c + 2).unwrap_or(f64::NAN)).collect()
            };
            let t = time - time.rem_euclid(kind.step);
            // Venue rows come venue by venue: a time already there takes the venue in.
            match series.time.iter().position(|&x| x == t) {
                Some(at) => {
                    for (c, v) in row.into_iter().enumerate() {
                        if v.is_finite() {
                            series.cols[c][at] = v;
                        }
                    }
                }
                None => series.push(t, &row),
            }
        }
        for (coin, mut series) in per_coin {
            if source.venues {
                let mut order: Vec<usize> = (0..series.len()).collect();
                order.sort_by_key(|&i| series.time[i]);
                series = Series { step: series.step, scales: series.scales.clone(), time: order.iter().map(|&i| series.time[i]).collect(), cols: series.cols.iter().map(|c| order.iter().map(|&i| c[i]).collect()).collect() };
            }
            archive.close_day(kind, &coin, day, &series)?;
        }
        day += DAY;
        archive.mark_closed(kind, day)?;
        closed += 1;
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    if let Some(table) = source.drop {
        client.execute(&format!("DELETE FROM {table} WHERE time < $1"), &[&day]).await?;
    }
    if closed > 0 {
        tracing::info!(kind = kind.name, days = closed, "days closed into the metric files");
    }
    Ok(())
}

/// Rows read back, folded into `step`: per column, `how` over the rows in each
/// step. Rows longer than `step` stand in the step they open.
pub fn buckets(rows: &[(i64, i64, Vec<f64>)], step: i64, width: usize, how: Fold) -> Vec<(i64, Vec<f64>)> {
    let mut s = Series::empty(1, &vec![0; width]);
    for (t, _, row) in rows {
        s.push(*t, row);
    }
    let folded = fold(&s, step, how);
    (0..folded.len()).map(|r| (folded.time[r], folded.row(r))).collect()
}

/// One column of rows read back as candles of `step`: open, high, low, close
/// and the mean, for rates and open interest.
pub fn candles(rows: &[(i64, i64, Vec<f64>)], col: usize, step: i64) -> Vec<(i64, [f64; 5])> {
    let mut out: Vec<(i64, [f64; 5])> = Vec::new();
    let mut count = 0.0;
    for (t, _, row) in rows {
        let v = row[col];
        if !v.is_finite() {
            continue;
        }
        let b = t - t.rem_euclid(step);
        match out.last_mut() {
            Some((at, c)) if *at == b => {
                c[1] = c[1].max(v);
                c[2] = c[2].min(v);
                c[3] = v;
                c[4] += v;
                count += 1.0;
            }
            _ => {
                if let Some((_, c)) = out.last_mut() {
                    c[4] /= count;
                }
                out.push((b, [v, v, v, v, v]));
                count = 1.0;
            }
        }
    }
    if let Some((_, c)) = out.last_mut() {
        c[4] /= count;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Old hourly open interest into the files and out of the table, newer rows left; needs
    /// DATABASE_URL with the schema applied. `cargo test -p tradoor-server -- --ignored`.
    #[tokio::test]
    #[ignore = "needs a Postgres at DATABASE_URL"]
    async fn old_open_interest_is_filed_then_dropped() {
        let url = std::env::var("DATABASE_URL").expect("DATABASE_URL");
        let pool = deadpool_postgres::Config { url: Some(url), ..Default::default() }.create_pool(Some(deadpool_postgres::Runtime::Tokio1), tokio_postgres::NoTls).unwrap();
        let client = pool.get().await.unwrap();
        const C: &str = "ZZTEST";
        client.execute("DELETE FROM open_interest WHERE coin = $1", &[&C]).await.unwrap();
        let now = crate::liquidations::now_ms();
        let hour = |ago_days: i64| { let t = now - ago_days * DAY; t - t.rem_euclid(HOUR) };
        for (t, venue, oi) in [(hour(60), "binance-usdt", 10.0), (hour(60), "bybit-usdt", 20.0), (hour(50), "binance-usdt", 11.0), (hour(3), "binance-usdt", 12.0)] {
            client.execute("INSERT INTO open_interest (coin, venue, time, oi) VALUES ($1, $2, $3, $4)", &[&C, &venue, &t, &oi]).await.unwrap();
        }
        let dir = std::env::temp_dir().join(format!("tradoor-oi-files-{}", std::process::id()));
        let archive = Archive::new(&dir);
        file_old_open_interest(&pool, &archive).await.unwrap();

        let left: Vec<i64> = client.query("SELECT time FROM open_interest WHERE coin = $1", &[&C]).await.unwrap().iter().map(|r| r.get(0)).collect();
        client.execute("DELETE FROM open_interest WHERE coin = $1", &[&C]).await.unwrap();
        let filed = archive.read(&OPEN_INTEREST, C, 0, i64::MAX, HOUR);
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(left, [hour(3)], "the recent row stays in the table");
        let at = |t: i64| filed.iter().find(|r| r.0 == t && r.1 == HOUR).map(|r| r.2.clone()).expect("filed");
        let (binance, bybit) = (0, crate::open_interest::OiVenue::ALL.iter().position(|v| *v == crate::open_interest::OiVenue::BybitUsdt).unwrap());
        assert_eq!((at(hour(60))[binance], at(hour(60))[bybit]), (10.0, 20.0));
        assert_eq!(at(hour(50))[binance], 11.0);
    }

    #[test]
    fn periods_are_days_months_and_years() {
        // 2026-12-08 10:41 UTC.
        let t = 1_796_726_460_000;
        assert_eq!(period(MINUTE, t), ("2026-12-08".into(), 1_796_688_000_000, 1_796_774_400_000));
        assert_eq!(period(HOUR, t).0, "2026-12");
        assert_eq!(period(HOUR, t).2, days_from_civil(2027, 1, 1) * DAY);
        assert_eq!(period(DAY, t).0, "2026");
        assert_eq!(civil(days_from_civil(2024, 2, 29)), (2024, 2, 29));
        assert_eq!([step_name(MINUTE), step_name(5 * MINUTE), step_name(HOUR), step_name(DAY)], ["1m", "5m", "1h", "1d"]);
    }

    #[test]
    fn folding_sums_averages_or_keeps_the_last() {
        let mut s = Series::empty(MINUTE, &[2]);
        s.push(0, &[1.0]);
        s.push(MINUTE, &[f64::NAN]);
        s.push(2 * MINUTE, &[3.0]);
        s.push(HOUR, &[5.0]);
        assert_eq!(fold(&s, HOUR, Fold::Sum).cols[0], [4.0, 5.0]);
        assert_eq!(fold(&s, HOUR, Fold::Mean).cols[0], [2.0, 5.0]);
        assert_eq!(fold(&s, HOUR, Fold::Last).cols[0], [3.0, 5.0]);
    }

    #[test]
    fn closed_days_roll_up_and_older_history_fills_in_behind_them() {
        let dir = std::env::temp_dir().join(format!("tradoor-archive-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let a = Archive::new(&dir);
        let day = 20 * DAY;
        // A backfilled day before the recording, and hours that the recording will overwrite.
        let mut old = Series::empty(DAY, LIQUIDATIONS.scales);
        old.push(19 * DAY, &[10.0, 20.0, 1000.0, 2000.0]);
        a.put(&LIQUIDATIONS, "BTC", DAY, &old, false).unwrap();
        let mut hours = Series::empty(HOUR, LIQUIDATIONS.scales);
        hours.push(day, &[99.0, 99.0, 99.0, 99.0]);
        a.put(&LIQUIDATIONS, "BTC", HOUR, &hours, false).unwrap();

        let mut minutes = Series::empty(MINUTE, LIQUIDATIONS.scales);
        minutes.push(day + MINUTE, &[1.0, 0.0, 100.0, 0.0]);
        minutes.push(day + 2 * MINUTE, &[0.5, 2.0, 50.0, 200.0]);
        a.close_day(&LIQUIDATIONS, "BTC", day, &minutes).unwrap();
        assert_eq!(a.closed(&LIQUIDATIONS), None);
        a.mark_closed(&LIQUIDATIONS, day + DAY).unwrap();
        assert_eq!(a.closed(&LIQUIDATIONS), Some(day + DAY));
        // An hourly kind's day goes into its month file beside the days already there.
        let mut f = Series::empty(HOUR, FUNDING.scales);
        f.push(day + HOUR, &[0.01]);
        a.close_day(&FUNDING, "BTC", day, &f).unwrap();
        let mut f = Series::empty(HOUR, FUNDING.scales);
        f.push(day + DAY + HOUR, &[0.02]);
        a.close_day(&FUNDING, "BTC", day + DAY, &f).unwrap();
        assert_eq!(a.read(&FUNDING, "BTC", 0, 30 * DAY, HOUR).iter().map(|r| r.2[0]).collect::<Vec<_>>(), [0.01, 0.02]);

        // Hours: the recorded hour replaced the kept one; the backfilled day stands before it.
        let read = a.read(&LIQUIDATIONS, "BTC", 0, 30 * DAY, HOUR);
        assert_eq!(read.iter().map(|r| (r.0, r.1)).collect::<Vec<_>>(), [(19 * DAY, DAY), (day, HOUR)]);
        assert_eq!(read[1].2, [1.5, 2.0, 150.0, 200.0]);
        // Minutes where recorded; the day before them from its day file.
        let read = a.read(&LIQUIDATIONS, "BTC", 0, 30 * DAY, MINUTE);
        assert_eq!(read.iter().map(|r| r.0).collect::<Vec<_>>(), [19 * DAY, day + MINUTE, day + 2 * MINUTE]);
        assert_eq!(buckets(&read, DAY, 4, Fold::Sum), [(19 * DAY, vec![10.0, 20.0, 1000.0, 2000.0]), (day, vec![1.5, 2.0, 150.0, 200.0])]);
        assert_eq!(a.since(&LIQUIDATIONS, "BTC"), Some(19 * DAY));
        let rows = [(0, HOUR, vec![2.0]), (HOUR, HOUR, vec![f64::NAN]), (2 * HOUR, HOUR, vec![4.0]), (DAY, DAY, vec![1.0])];
        assert_eq!(candles(&rows, 0, DAY), [(0, [2.0, 4.0, 2.0, 4.0, 3.0]), (DAY, [1.0, 1.0, 1.0, 1.0, 1.0])]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
