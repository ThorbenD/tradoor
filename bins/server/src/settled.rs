//! Footprint minutes, footprint hours and second bars once settled: in
//! compressed files rather than the database, which keeps only the last days
//! that are still written to. `{data}/{kind}/{venue}/{SYMBOL}/{period}.tdb.gz`:
//! a day a file for minutes, a month for hours. Each file is gzip of `TDB1`,
//! then per row the steps since the row before (varint), its length (varint)
//! and its bytes, as the table had them; the readers read files and database
//! together, the database winning where both hold a row.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use tradoor_codec::varint::{put_u, Reader};

use crate::archive::{period, DAY, HOUR, MINUTE};

const MAGIC: &[u8; 4] = b"TDB1";

pub struct Kind {
    root: PathBuf,
    step: i64,
}

/// One row: its time and its bytes.
pub type Row = (i64, Vec<u8>);

impl Kind {
    fn new(data_dir: &Path, name: &str, step: i64) -> Self {
        Self { root: data_dir.join(name), step }
    }

    /// `venue:SYMBOL` as two folders; anything else is not a market.
    fn dir(&self, market: &str) -> Option<PathBuf> {
        let (venue, symbol) = market.split_once(':')?;
        let fine = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        (fine(venue) && fine(symbol)).then(|| self.root.join(venue).join(symbol))
    }

    fn encode(&self, rows: &[Row]) -> Vec<u8> {
        let mut raw = MAGIC.to_vec();
        let mut last = rows.first().map_or(0, |r| r.0 / self.step);
        put_u(&mut raw, last as u64);
        for (t, bytes) in rows {
            let at = t / self.step;
            put_u(&mut raw, (at - last) as u64);
            put_u(&mut raw, bytes.len() as u64);
            raw.extend_from_slice(bytes);
            last = at;
        }
        let mut gz = flate2::write::GzEncoder::new(Vec::with_capacity(raw.len() / 2), flate2::Compression::default());
        gz.write_all(&raw).expect("writing to a Vec cannot fail");
        gz.finish().expect("writing to a Vec cannot fail")
    }

    fn decode(&self, gz: &[u8]) -> Option<Vec<Row>> {
        let mut raw = Vec::new();
        flate2::read::GzDecoder::new(gz).read_to_end(&mut raw).ok()?;
        let mut r = Reader::new(raw.strip_prefix(MAGIC)?);
        let mut at = r.u()? as i64;
        let mut out = Vec::new();
        while !r.is_empty() {
            at += r.u()? as i64;
            let len = r.u()? as usize;
            out.push((at * self.step, r.take(len)?.to_vec()));
        }
        Some(out)
    }

    fn read_file(&self, path: &Path) -> Vec<Row> {
        let Ok(bytes) = std::fs::read(path) else { return Vec::new() };
        self.decode(&bytes).unwrap_or_else(|| {
            tracing::warn!(path = %path.display(), "unreadable settled file left out");
            Vec::new()
        })
    }

    /// Rows into their files, merged with what is kept there: `wins(old, new)` says
    /// whether the new row replaces one at the same time.
    pub fn put(&self, market: &str, rows: &[Row], wins: impl Fn(&[u8], &[u8]) -> bool) -> anyhow::Result<()> {
        let dir = self.dir(market).ok_or_else(|| anyhow::anyhow!("not a market: {market}"))?;
        let mut i = 0;
        while i < rows.len() {
            let (name, _, end) = period(self.step, rows[i].0);
            let j = i + rows[i..].partition_point(|r| r.0 < end);
            let path = dir.join(format!("{name}.tdb.gz"));
            let mut merged: std::collections::BTreeMap<i64, Vec<u8>> = self.read_file(&path).into_iter().collect();
            for (t, bytes) in &rows[i..j] {
                match merged.get(t) {
                    Some(old) if !wins(old, bytes) => {}
                    _ => {
                        merged.insert(*t, bytes.clone());
                    }
                }
            }
            let merged: Vec<Row> = merged.into_iter().collect();
            std::fs::create_dir_all(&dir)?;
            let tmp = path.with_extension("gz.tmp");
            std::fs::write(&tmp, self.encode(&merged))?;
            std::fs::rename(&tmp, &path)?;
            i = j;
        }
        Ok(())
    }

    /// The rows kept from `from` to `to`, both included, oldest first.
    pub fn read(&self, market: &str, from: i64, to: i64) -> Vec<Row> {
        let Some(dir) = self.dir(market) else { return Vec::new() };
        let mut out = Vec::new();
        let mut t = period(self.step, from).1;
        while t <= to {
            let (name, _, end) = period(self.step, t);
            let path = dir.join(format!("{name}.tdb.gz"));
            if path.exists() {
                out.extend(self.read_file(&path).into_iter().filter(|r| (from..=to).contains(&r.0)));
            }
            t = end;
        }
        out
    }

    /// Files wholly before `before` removed.
    pub fn trim(&self, before: i64) {
        let Ok(venues) = std::fs::read_dir(&self.root) else { return };
        for symbol in venues.flatten().filter_map(|v| std::fs::read_dir(v.path()).ok()).flatten().flatten() {
            let Ok(files) = std::fs::read_dir(symbol.path()) else { continue };
            for file in files.flatten() {
                let name = file.file_name().to_string_lossy().to_string();
                let Some(stem) = name.strip_suffix(".tdb.gz") else { continue };
                let Some(start) = start_of(stem) else { continue };
                if period(self.step, start).2 <= before {
                    std::fs::remove_file(file.path()).ok();
                }
            }
        }
    }
}

/// A file's first moment from its name: `2026-12-09` or `2026-12`.
fn start_of(stem: &str) -> Option<i64> {
    let parts: Vec<i64> = stem.split('-').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let (y, m, d) = match parts[..] {
        [y, m, d] => (y, m, d),
        [y, m] => (y, m, 1),
        _ => return None,
    };
    // Days from 1970-01-01, as archive.rs counts them.
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146_097 + doe - 719_468) * DAY)
}

pub struct Settled {
    pub footprint_minutes: Kind,
    pub footprint_hours: Kind,
    pub seconds: Kind,
}

static SETTLED: OnceLock<Settled> = OnceLock::new();

/// The files, once the server has said where its data lives.
pub fn get() -> Option<&'static Settled> {
    SETTLED.get()
}

/// Days the database keeps before they go into the files: late minutes (a
/// restart's read-back) land in the last day or two.
const DB_DAYS: i64 = 2;
/// Hours are written later than minutes (the exchange's archive a day behind).
const DB_HOUR_DAYS: i64 = 3;

pub fn start(pool: deadpool_postgres::Pool, data_dir: &Path) {
    let _ = SETTLED.set(Settled {
        footprint_minutes: Kind::new(data_dir, "footprint-minutes", MINUTE),
        footprint_hours: Kind::new(data_dir, "footprint-hours", HOUR),
        seconds: Kind::new(data_dir, "second-bars", MINUTE),
    });
    tokio::spawn(async move {
        let mut every = tokio::time::interval(std::time::Duration::from_secs(3_600));
        loop {
            every.tick().await;
            if let Err(e) = file_settled(&pool).await {
                tracing::error!(error = %e, "filing settled footprint and seconds");
            }
        }
    });
}

/// One footprint minute's columns as a row's bytes, and back.
pub fn pack_minute(tick: f64, base: i64, trades: i64, levels: &[u8]) -> Vec<u8> {
    let mut out = tick.to_le_bytes().to_vec();
    out.extend_from_slice(&base.to_le_bytes());
    out.extend_from_slice(&trades.to_le_bytes());
    out.extend_from_slice(levels);
    out
}

/// `(tick, base, trades, levels)`.
pub fn unpack_minute(bytes: &[u8]) -> Option<(f64, i64, i64, &[u8])> {
    let mut r = Reader::new(bytes);
    let tick = f64::from_le_bytes(r.take(8)?.try_into().ok()?);
    Some((tick, r.i64_le()?, r.i64_le()?, bytes.get(24..)?))
}

/// A footprint hour's columns: tick, base, trades, the four swings, archived, levels.
#[derive(Clone, Debug, PartialEq)]
pub struct HourRow<'a> {
    pub tick: f64,
    pub base: i64,
    pub trades: i64,
    pub swing: [f64; 4],
    pub archived: bool,
    pub levels: &'a [u8],
}

pub fn pack_hour(h: &HourRow) -> Vec<u8> {
    let mut out = h.tick.to_le_bytes().to_vec();
    out.extend_from_slice(&h.base.to_le_bytes());
    out.extend_from_slice(&h.trades.to_le_bytes());
    for s in h.swing {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out.push(h.archived as u8);
    out.extend_from_slice(h.levels);
    out
}

pub fn unpack_hour(bytes: &[u8]) -> Option<HourRow<'_>> {
    let mut r = Reader::new(bytes);
    let tick = f64::from_le_bytes(r.take(8)?.try_into().ok()?);
    let base = r.i64_le()?;
    let trades = r.i64_le()?;
    let mut swing = [0.0; 4];
    for s in &mut swing {
        *s = f64::from_le_bytes(r.take(8)?.try_into().ok()?);
    }
    let archived = r.u8()? != 0;
    // Eight bytes each for tick, base, trades and the four swings, one for archived.
    Some(HourRow { tick, base, trades, swing, archived, levels: bytes.get(57..)? })
}

/// A row read from the archive is not replaced by one added up from minutes.
fn hour_wins(old: &[u8], new: &[u8]) -> bool {
    let archived = |b: &[u8]| unpack_hour(b).is_some_and(|h| h.archived);
    archived(new) || !archived(old)
}

/// The settled days out of the tables and into the files, a market at a time;
/// the files past the minutes' keeping removed.
async fn file_settled(pool: &deadpool_postgres::Pool) -> anyhow::Result<()> {
    let Some(s) = get() else { return Ok(()) };
    let client = pool.get().await?;
    let now = crate::liquidations::now_ms();
    let day = |days: i64| {
        let t = now - days * DAY;
        t - t.rem_euclid(DAY)
    };

    let before = day(DB_DAYS);
    let markets: Vec<String> = client.query("SELECT DISTINCT market FROM footprint_minute WHERE minute < $1", &[&before]).await?.iter().map(|r| r.get(0)).collect();
    for market in &markets {
        let rows = client.query("SELECT minute, tick, base, levels, trades FROM footprint_minute WHERE market = $1 AND minute < $2 ORDER BY minute", &[market, &before]).await?;
        let rows: Vec<Row> = rows.iter().map(|r| (r.get(0), pack_minute(r.get(1), r.get(2), r.get(4), r.get(3)))).collect();
        if s.footprint_minutes.put(market, &rows, |_, _| true).is_ok() {
            client.execute("DELETE FROM footprint_minute WHERE market = $1 AND minute < $2", &[market, &before]).await?;
        }
    }

    let markets: Vec<String> = client.query("SELECT DISTINCT market FROM second_bars WHERE minute < $1", &[&before]).await?.iter().map(|r| r.get(0)).collect();
    for market in &markets {
        let rows = client.query("SELECT minute, bars FROM second_bars WHERE market = $1 AND minute < $2 ORDER BY minute", &[market, &before]).await?;
        let rows: Vec<Row> = rows.iter().map(|r| (r.get(0), r.get(1))).collect();
        if s.seconds.put(market, &rows, |_, _| true).is_ok() {
            client.execute("DELETE FROM second_bars WHERE market = $1 AND minute < $2", &[market, &before]).await?;
        }
    }

    let before = day(DB_HOUR_DAYS);
    let markets: Vec<String> = client.query("SELECT DISTINCT market FROM footprint_hour WHERE hour < $1", &[&before]).await?.iter().map(|r| r.get(0)).collect();
    for market in &markets {
        let rows = client
            .query(
                "SELECT hour, tick, base, levels, trades, swing_up, swing_down, swing_up_usd, swing_down_usd, archived FROM footprint_hour WHERE market = $1 AND hour < $2 ORDER BY hour",
                &[market, &before],
            )
            .await?;
        let rows: Vec<Row> = rows
            .iter()
            .map(|r| (r.get(0), pack_hour(&HourRow { tick: r.get(1), base: r.get(2), trades: r.get(4), swing: [r.get(5), r.get(6), r.get(7), r.get(8)], archived: r.get(9), levels: r.get(3) })))
            .collect();
        if s.footprint_hours.put(market, &rows, hour_wins).is_ok() {
            client.execute("DELETE FROM footprint_hour WHERE market = $1 AND hour < $2", &[market, &before]).await?;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    s.footprint_minutes.trim(now - crate::footprint::KEPT_MS);
    s.seconds.trim(now - crate::seconds::KEPT_MS);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("tradoor-settled-{name}-{}", std::process::id()))
    }

    #[test]
    fn rows_go_into_day_files_and_read_back_merged() {
        let dir = temp("days");
        let k = Kind::new(&dir, "footprint-minutes", MINUTE);
        let day = 20_000 * DAY;
        let rows: Vec<Row> = vec![(day - MINUTE, vec![1]), (day, vec![2, 2]), (day + 5 * MINUTE, vec![])];
        k.put("binance-perp:BTCUSDT", &rows, |_, _| true).unwrap();
        assert_eq!(std::fs::read_dir(dir.join("footprint-minutes/binance-perp/BTCUSDT")).unwrap().count(), 2, "two days, two files");
        assert_eq!(k.read("binance-perp:BTCUSDT", day - MINUTE, day + 5 * MINUTE), rows);
        assert_eq!(k.read("binance-perp:BTCUSDT", day, day), vec![(day, vec![2, 2])]);

        // A later write merges: the old row stays unless the new one wins.
        k.put("binance-perp:BTCUSDT", &[(day, vec![9]), (day + MINUTE, vec![7])], |_, _| false).unwrap();
        assert_eq!(k.read("binance-perp:BTCUSDT", day, day + MINUTE), vec![(day, vec![2, 2]), (day + MINUTE, vec![7])]);

        k.trim(day);
        assert_eq!(k.read("binance-perp:BTCUSDT", day - DAY, day + DAY).len(), 3, "the day before went, the day itself stayed");
        assert!(k.put("not a market", &rows, |_, _| true).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn hours_go_into_month_files() {
        let dir = temp("hours");
        let k = Kind::new(&dir, "footprint-hours", HOUR);
        let t = start_of("2026-11-30").unwrap() + 23 * HOUR;
        k.put("okx-perp:BTC-USDT-SWAP", &[(t, vec![1]), (t + HOUR, vec![2])], |_, _| true).unwrap();
        let mut names: Vec<String> = std::fs::read_dir(dir.join("footprint-hours/okx-perp/BTC-USDT-SWAP")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["2026-11.tdb.gz", "2026-12.tdb.gz"]);
        assert_eq!(k.read("okx-perp:BTC-USDT-SWAP", t, t + HOUR).len(), 2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn names_are_the_days_archive_rs_counts() {
        for t in [0, 19_000 * DAY, 20_431 * DAY] {
            assert_eq!(start_of(&period(MINUTE, t).0), Some(t));
        }
        assert_eq!(start_of("2026-12"), Some(period(MINUTE, start_of("2026-12-01").unwrap()).1));
    }

    /// Old rows out of the three tables into their files, newer rows left; needs
    /// DATABASE_URL with the schema applied. `cargo test -p tradoor-server -- --ignored`.
    #[tokio::test]
    #[ignore = "needs a Postgres at DATABASE_URL"]
    async fn settled_rows_are_filed_then_dropped() {
        let url = std::env::var("DATABASE_URL").expect("DATABASE_URL");
        let pool = deadpool_postgres::Config { url: Some(url), ..Default::default() }.create_pool(Some(deadpool_postgres::Runtime::Tokio1), tokio_postgres::NoTls).unwrap();
        let client = pool.get().await.unwrap();
        const M: &str = "zztest-perp:ZZUSDT";
        let clear = || async {
            for t in ["footprint_minute", "second_bars"] {
                client.execute(&format!("DELETE FROM {t} WHERE market = $1"), &[&M]).await.unwrap();
            }
            client.execute("DELETE FROM footprint_hour WHERE market = $1", &[&M]).await.unwrap();
        };
        clear().await;
        let now = crate::liquidations::now_ms();
        let old = now - 5 * DAY - now.rem_euclid(HOUR);
        let new = now - HOUR - now.rem_euclid(MINUTE);
        for (t, trades) in [(old, 7i64), (new, 8)] {
            client.execute("INSERT INTO footprint_minute (market, minute, tick, base, levels, trades) VALUES ($1, $2, 0.1, 100, $3, $4)", &[&M, &t, &vec![1u8, 2, 3], &trades]).await.unwrap();
            client.execute("INSERT INTO second_bars (market, minute, bars) VALUES ($1, $2, $3)", &[&M, &t, &vec![9u8, trades as u8]]).await.unwrap();
        }
        client
            .execute(
                "INSERT INTO footprint_hour (market, hour, tick, base, levels, trades, swing_up, swing_down, swing_up_usd, swing_down_usd, archived) VALUES ($1, $2, 0.1, 5, $3, 9, 1, -1, 10, -10, true)",
                &[&M, &old, &vec![4u8]],
            )
            .await
            .unwrap();

        let dir = temp("db");
        let _ = SETTLED.set(Settled {
            footprint_minutes: Kind::new(&dir, "footprint-minutes", MINUTE),
            footprint_hours: Kind::new(&dir, "footprint-hours", HOUR),
            seconds: Kind::new(&dir, "second-bars", MINUTE),
        });
        let s = get().unwrap();
        file_settled(&pool).await.unwrap();

        let left = |t: &'static str, col: &'static str| {
            let client = &client;
            async move { client.query(&format!("SELECT {col} FROM {t} WHERE market = $1"), &[&M]).await.unwrap().iter().map(|r| r.get::<_, i64>(0)).collect::<Vec<_>>() }
        };
        let (minutes_left, seconds_left, hours_left) = (left("footprint_minute", "minute").await, left("second_bars", "minute").await, left("footprint_hour", "hour").await);
        let filed_minutes = s.footprint_minutes.read(M, 0, now);
        let filed_seconds = s.seconds.read(M, 0, now);
        let filed_hours = s.footprint_hours.read(M, 0, now);
        clear().await;
        std::fs::remove_dir_all(&dir).ok();

        assert_eq!((minutes_left, seconds_left, hours_left), (vec![new], vec![new], vec![]), "the recent rows stay in the tables");
        assert_eq!(filed_minutes.len(), 1);
        assert_eq!(unpack_minute(&filed_minutes[0].1), Some((0.1, 100, 7, &[1u8, 2, 3][..])));
        assert_eq!(filed_seconds, vec![(old, vec![9, 7])]);
        let h = unpack_hour(&filed_hours[0].1).unwrap();
        assert_eq!((filed_hours[0].0, h.base, h.trades, h.swing, h.archived, h.levels), (old, 5, 9, [1.0, -1.0, 10.0, -10.0], true, &[4u8][..]));
    }

    #[test]
    fn a_minute_and_an_hour_read_back_as_written() {
        let m = pack_minute(0.1, -42, 1234, &[5, 6, 7]);
        assert_eq!(unpack_minute(&m), Some((0.1, -42, 1234, &[5u8, 6, 7][..])));
        let h = HourRow { tick: 0.5, base: 9, trades: 3, swing: [1.0, -2.0, 3.5, -4.5], archived: true, levels: &[1, 2] };
        assert_eq!(unpack_hour(&pack_hour(&h)), Some(h.clone()));
        let summed = pack_hour(&HourRow { archived: false, ..h.clone() });
        assert!(!hour_wins(&pack_hour(&h), &summed), "an archived hour is not replaced by a summed one");
        assert!(hour_wins(&summed, &pack_hour(&h)));
    }
}
