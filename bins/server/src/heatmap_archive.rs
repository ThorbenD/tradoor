//! An append-only day file for each market and resolution. A frame's time range
//! and length let readers skip unneeded blocks. Each payload is an independent
//! Zstandard frame containing the same heatmap columns used by the legacy store.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result, ensure};
use tradoor_codec::heat::{self, Column};

use crate::archive::DAY;

const MAGIC: &[u8; 4] = b"THZ1";
const HEADER_BYTES: usize = 24;
const MAX_FRAME: usize = 2 * 1024 * 1024;

pub(crate) struct Archive {
    root: PathBuf,
    _writer_lock: File,
    tails: Mutex<HashMap<(&'static str, i64), Tail>>,
}

#[derive(Clone, Copy)]
struct Tail {
    day: i64,
    end: u64,
    last: i64,
}

impl Archive {
    pub(crate) fn open(root: &Path) -> Result<Self> {
        fs::create_dir_all(root)?;
        let root = root.canonicalize()?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(root.join("writer.lock"))?;
        lock.try_lock()
            .context("the heatmap archive already has a writer")?;
        if let Some(parent) = root.parent() {
            File::open(parent)?.sync_all()?;
        }
        Ok(Self {
            root,
            _writer_lock: lock,
            tails: Mutex::new(HashMap::new()),
        })
    }

    fn path(&self, market: &str, ms: i64, day: i64) -> PathBuf {
        let name = market.replace(['/', ':'], "-");
        self.root.join(format!("{day}.{ms}.{name}.thz"))
    }

    /// Keep a durable prefix. A retry or restart skips samples already written.
    pub(crate) fn append(
        &self,
        market: &'static str,
        ms: i64,
        mut columns: &[Column],
    ) -> Result<()> {
        let per_day = DAY / ms;
        ensure!(
            columns.windows(2).all(|p| p[0].k < p[1].k),
            "heatmap samples must be in time order"
        );
        while let Some(first) = columns.first() {
            let day = first.k.div_euclid(per_day);
            let count = columns.partition_point(|c| c.k.div_euclid(per_day) == day);
            self.append_day(market, ms, day, &columns[..count])?;
            columns = &columns[count..];
        }
        Ok(())
    }

    fn append_day(
        &self,
        market: &'static str,
        ms: i64,
        day: i64,
        columns: &[Column],
    ) -> Result<()> {
        let mut tails = self
            .tails
            .lock()
            .map_err(|_| anyhow::anyhow!("heatmap writer lock poisoned"))?;
        let path = self.path(market, ms, day);
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)?;
        let len = file.metadata()?.len();
        // After any failed write, recheck disk before trusting our previous cursor.
        let cached = tails
            .remove(&(market, ms))
            .filter(|tail| tail.day == day && tail.end == len);
        let tail = match cached {
            Some(tail) => tail,
            _ => recover_tail(&mut file, day, len)?,
        };
        let columns = &columns[columns.partition_point(|c| c.k <= tail.last)..];
        let next = if columns.is_empty() {
            // A previous attempt may have returned an I/O error during sync, after the bytes were written.
            file.sync_all()?;
            tail
        } else {
            let first = columns[0].k;
            let last = columns.last().unwrap().k;
            let raw = heat::encode(columns);
            ensure!(raw.len() <= MAX_FRAME, "heatmap frame too large");
            let mut encoder = zstd::stream::Encoder::new(Vec::new(), 1)?;
            encoder.include_checksum(true)?;
            encoder.set_pledged_src_size(Some(raw.len() as u64))?;
            encoder.write_all(&raw)?;
            let data = encoder.finish()?;
            ensure!(
                data.len() <= MAX_FRAME,
                "compressed heatmap frame too large"
            );
            let mut bytes = Vec::with_capacity(HEADER_BYTES + data.len());
            bytes.extend_from_slice(MAGIC);
            bytes.extend_from_slice(&first.to_le_bytes());
            bytes.extend_from_slice(&last.to_le_bytes());
            bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&data);
            file.seek(SeekFrom::Start(tail.end))?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            Tail {
                day,
                end: tail.end + bytes.len() as u64,
                last,
            }
        };
        if cached.is_none() {
            File::open(&self.root)?.sync_all()?;
        }
        tails.insert((market, ms), next);
        Ok(())
    }

    pub(crate) fn read(
        &self,
        market: &str,
        ms: i64,
        from: i64,
        to: i64,
        emit: impl FnMut(Column),
    ) -> Result<()> {
        self.read_frames(market, ms, from, to, heat::decode, emit)
    }

    pub(crate) fn read_legacy(
        &self,
        market: &str,
        ms: i64,
        from: i64,
        to: i64,
        emit: impl FnMut(Column),
    ) -> Result<()> {
        self.read_frames(market, ms, from, to, heat::decode_legacy, emit)
    }

    fn read_frames(
        &self,
        market: &str,
        ms: i64,
        from: i64,
        to: i64,
        decode: fn(&[u8]) -> Option<Vec<Column>>,
        mut emit: impl FnMut(Column),
    ) -> Result<()> {
        let per_day = DAY / ms;
        for day in from.div_euclid(per_day)..=to.div_euclid(per_day) {
            let path = self.path(market, ms, day);
            let file = match File::open(&path) {
                Ok(file) => file,
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(e) => return Err(e).with_context(|| format!("opening {}", path.display())),
            };
            let limit = file.metadata()?.len();
            let mut reader = BufReader::new(file);
            let mut at = 0;
            while let Some(frame) = Frame::read(&mut reader, at, limit)? {
                if frame.first > to {
                    break;
                }
                at = frame.end;
                if frame.last < from {
                    reader.seek_relative(frame.len as i64)?;
                    continue;
                }
                for column in frame
                    .decode(&mut reader, decode)?
                    .into_iter()
                    .filter(|c| (from..=to).contains(&c.k))
                {
                    emit(column);
                }
            }
        }
        Ok(())
    }

    /// The latest complete sample header in the requested days, without inflating the payloads.
    pub(crate) fn last(
        &self,
        market: &str,
        ms: i64,
        from_ms: i64,
        to_ms: i64,
    ) -> Result<Option<i64>> {
        for day in (from_ms.div_euclid(DAY)..=to_ms.div_euclid(DAY)).rev() {
            let file = match File::open(self.path(market, ms, day)) {
                Ok(file) => file,
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            let limit = file.metadata()?.len();
            let mut reader = BufReader::new(file);
            let (tail, _) = scan(&mut reader, day, limit)?;
            if tail.last >= 0 {
                return Ok(Some(tail.last));
            }
        }
        Ok(None)
    }

    pub(crate) fn trim(&self, ms: i64, before: i64) -> Result<()> {
        for file in fs::read_dir(&self.root)? {
            let file = file?;
            let name = file.file_name();
            let Some(name) = name.to_str().and_then(|f| f.strip_suffix(".thz")) else {
                continue;
            };
            let mut fields = name.splitn(3, '.');
            if fields
                .next()
                .and_then(|f| f.parse::<i64>().ok())
                .is_some_and(|day| day < before.div_euclid(DAY))
                && fields.next().and_then(|f| f.parse::<i64>().ok()) == Some(ms)
            {
                fs::remove_file(file.path())?;
            }
        }
        Ok(())
    }
}

struct Frame {
    first: i64,
    last: i64,
    len: usize,
    end: u64,
}

impl Frame {
    fn read(reader: &mut impl Read, at: u64, limit: u64) -> Result<Option<Self>> {
        if limit - at < HEADER_BYTES as u64 {
            return Ok(None);
        }
        let mut bytes = [0; HEADER_BYTES];
        reader.read_exact(&mut bytes)?;
        ensure!(&bytes[..4] == MAGIC, "invalid heatmap frame header at {at}");
        let first = i64::from_le_bytes(bytes[4..12].try_into().unwrap());
        let last = i64::from_le_bytes(bytes[12..20].try_into().unwrap());
        let len = u32::from_le_bytes(bytes[20..24].try_into().unwrap()) as usize;
        ensure!(
            first >= 0 && last >= first && (1..=MAX_FRAME).contains(&len),
            "invalid heatmap frame at {at}"
        );
        let end = at + HEADER_BYTES as u64 + len as u64;
        Ok((end <= limit).then_some(Self {
            first,
            last,
            len,
            end,
        }))
    }

    fn decode(&self, reader: &mut impl Read, decode: fn(&[u8]) -> Option<Vec<Column>>) -> Result<Vec<Column>> {
        let mut data = vec![0; self.len];
        reader.read_exact(&mut data)?;
        let size = zstd::zstd_safe::get_frame_content_size(&data)
            .ok()
            .flatten()
            .filter(|&size| size <= MAX_FRAME as u64)
            .context("invalid heatmap frame content size")?;
        let raw = zstd::bulk::decompress(&data, size as usize)?;
        let columns = decode(&raw).context("invalid heatmap columns")?;
        ensure!(
            columns.first().map(|c| c.k) == Some(self.first)
                && columns.last().map(|c| c.k) == Some(self.last),
            "incorrect heatmap column range"
        );
        Ok(columns)
    }
}

fn scan(
    reader: &mut BufReader<impl Read + Seek>,
    day: i64,
    limit: u64,
) -> Result<(Tail, Option<Frame>)> {
    let mut tail = Tail {
        day,
        end: 0,
        last: -1,
    };
    let mut latest = None;
    while let Some(frame) = Frame::read(reader, tail.end, limit)? {
        ensure!(frame.first > tail.last, "out-of-order heatmap frame");
        tail.end = frame.end;
        tail.last = frame.last;
        reader.seek_relative(frame.len as i64)?;
        latest = Some(frame);
    }
    Ok((tail, latest))
}

fn recover_tail(file: &mut File, day: i64, limit: u64) -> Result<Tail> {
    let (tail, latest) = scan(&mut BufReader::new(&mut *file), day, limit)?;
    if let Some(frame) = latest {
        file.seek(SeekFrom::Start(frame.end - frame.len as u64))?;
        frame.decode(file, heat::decode)?;
    }
    if tail.end < limit {
        file.set_len(tail.end)?;
    }
    Ok(tail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_and_hd_files_keep_separate_frames_for_the_same_sample() {
        use tradoor_codec::varint::{put_i, put_u};

        let scratch = Scratch::new();
        let archive = Archive::open(&scratch.0).unwrap();
        let market = "binance-perp:BTCUSDT";
        let hd = "binance-perp:BTCUSDT~hd";
        let k = 20i64;
        let mut raw = vec![0, 1, 1];
        put_u(&mut raw, k as u64);
        put_i(&mut raw, 2_272);
        put_u(&mut raw, 256);
        put_i(&mut raw, 0);
        let data = zstd::bulk::compress(&raw, 1).unwrap();
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&k.to_le_bytes());
        bytes.extend_from_slice(&k.to_le_bytes());
        bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&data);
        let path = archive.path(market, 3_000, 0);
        fs::write(&path, &bytes).unwrap();

        let current = column(k, 30);
        archive.append(hd, 3_000, std::slice::from_ref(&current)).unwrap();
        let mut legacy = Vec::new();
        archive.read_legacy(market, 3_000, k, k, |c| legacy.push(c)).unwrap();
        assert_eq!((legacy[0].base, legacy[0].q.len()), (2_272, 256));
        let mut read = Vec::new();
        archive.read(hd, 3_000, k, k, |c| read.push(c)).unwrap();
        assert_eq!(read, [current]);
        assert_eq!(fs::read(path).unwrap(), bytes);
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir()
                .join(format!("tradoor-heatmap-{}-{nonce}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn column(k: i64, size: u32) -> Column {
        Column {
            k,
            base: 1_872,
            q: vec![size; heat::ROWS],
            bid: size / 2,
        }
    }

    #[test]
    fn appends_new_columns_preserving_the_first_write_and_gaps() {
        let dir = Scratch::new();
        let archive = Archive::open(&dir.0).unwrap();
        let start = 1_800_000_000_000 / 3_000;
        let first = column(start, 30);
        let next = column(start + 3, 42);
        archive
            .append("binance-spot:BTCUSDT", 3_000, std::slice::from_ref(&first))
            .unwrap();
        let path = archive.path("binance-spot:BTCUSDT", 3_000, start * 3_000 / DAY);
        let earlier = fs::read(&path).unwrap();
        archive
            .append(
                "binance-spot:BTCUSDT",
                3_000,
                &[first.clone(), next.clone()],
            )
            .unwrap();
        assert!(fs::read(path).unwrap().starts_with(&earlier));
        let mut read = Vec::new();
        archive
            .read("binance-spot:BTCUSDT", 3_000, start, start + 3, |c| {
                read.push(c)
            })
            .unwrap();
        assert_eq!(read, [first, next]);
    }

    #[test]
    fn rotates_at_midnight_and_trims_only_expired_days_of_that_resolution() {
        let dir = Scratch::new();
        let archive = Archive::open(&dir.0).unwrap();
        let market = "binance-perp:BTCUSDT";
        let day = 21_000;
        let midnight = day * DAY / 3_000;
        let before = column(midnight - 1, 25);
        let after = column(midnight, 50);
        archive
            .append(market, 3_000, &[before.clone(), after.clone()])
            .unwrap();
        archive
            .append(market, 60_000, &[column(day * DAY / 60_000 - 1, 55)])
            .unwrap();
        assert!(Archive::open(&dir.0).is_err());

        let mut read = Vec::new();
        archive
            .read(market, 3_000, midnight - 1, midnight, |c| read.push(c))
            .unwrap();
        assert_eq!(read, [before, after.clone()]);
        archive.trim(3_000, day * DAY).unwrap();
        read.clear();
        archive
            .read(market, 3_000, midnight - 1, midnight, |c| read.push(c))
            .unwrap();
        assert_eq!(read, [after]);
        assert!(archive.path(market, 60_000, day - 1).exists());
    }

    #[test]
    fn reopens_a_truncated_append_and_writes_the_next_sample() {
        let dir = Scratch::new();
        let archive = Archive::open(&dir.0).unwrap();
        let start = 1_800_000_000_000 / 60_000;
        let first = column(start, 10);
        let second = column(start + 1, 15);
        let path = archive.path("wide/binance-spot:BTCUSDT", 60_000, start * 60_000 / DAY);
        archive
            .append(
                "wide/binance-spot:BTCUSDT",
                60_000,
                std::slice::from_ref(&first),
            )
            .unwrap();
        archive
            .append(
                "wide/binance-spot:BTCUSDT",
                60_000,
                std::slice::from_ref(&second),
            )
            .unwrap();
        let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(file.metadata().unwrap().len() - 3).unwrap();
        drop(archive);

        let archive = Archive::open(&dir.0).unwrap();
        let mut read = Vec::new();
        archive
            .read("wide/binance-spot:BTCUSDT", 60_000, start, start + 2, |c| {
                read.push(c)
            })
            .unwrap();
        assert_eq!(read, [first.clone()]);
        archive
            .append(
                "wide/binance-spot:BTCUSDT",
                60_000,
                std::slice::from_ref(&second),
            )
            .unwrap();
        read.clear();
        archive
            .read("wide/binance-spot:BTCUSDT", 60_000, start, start + 2, |c| {
                read.push(c)
            })
            .unwrap();
        assert_eq!(read, [first, second]);
    }
}
