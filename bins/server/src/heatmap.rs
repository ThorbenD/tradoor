//! The order book heatmap's history: Binance's BTC, ETH and SOL perpetuals
//! and BTCUSDT spot, sampled every three seconds so a chart can show the book
//! from before it was opened (web/src/components/Heatmap.tsx draws it).
//!
//! The book is kept from Binance's REST snapshot and its changes on the
//! stream: a gap in update IDs means a new snapshot. Every three seconds the book is summed
//! into rows of its market's step around the price, a column of `ROWS` of them.
//!
//! Columns are stored in blocks, packed as `tradoor_codec::heat` writes them.
//! The file archive appends new samples; replies also include legacy files and PostgreSQL blocks. Two
//! resolutions are kept: every column for a week, and a column a minute — the
//! book as it stood at the minute's close, so what was filled or pulled in it
//! is gone, as it was from the book — for a year. A reader is sent columns already folded to its chart's
//! width, never every three-second column of a month.

use tradoor_limits::Limited;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::Json;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::time::{sleep, sleep_until, Instant};
use tokio_tungstenite::tungstenite::Message;
use tradoor_codec::heat::{self, Column, MID, ROWS};
use tradoor_store::now_ms;

use crate::api::{ApiError, ApiResult, AppState};
use crate::dns::Doh;
use crate::heatmap_archive::Archive;

/// A market recorded: its name, Binance's symbol, and a row's height in price —
/// a round step near 0.008% of the price. The page uses this step for recorded markets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Market {
    pub(crate) market: &'static str,
    /// Keep 1024-row blocks and files separate from the previous recorder's 256-row data.
    hd_key: &'static str,
    pub(crate) symbol: &'static str,
    pub(crate) step: f64,
    legacy_step: f64,
}

pub(crate) const PERPETUAL_MARKETS: [Market; 3] = [
    Market { market: "binance-perp:BTCUSDT", hd_key: "binance-perp:BTCUSDT~hd", symbol: "BTCUSDT", step: 5.0, legacy_step: 25.0 },
    Market { market: "binance-perp:ETHUSDT", hd_key: "binance-perp:ETHUSDT~hd", symbol: "ETHUSDT", step: 0.2, legacy_step: 1.0 },
    Market { market: "binance-perp:SOLUSDT", hd_key: "binance-perp:SOLUSDT~hd", symbol: "SOLUSDT", step: 0.01, legacy_step: 0.05 },
];

/// Spot gets the perpetual's HD rows, and its wide grid stays the page's four standard rows a row:
/// the same 1024-row reach as the perpetual (±2560 USD) and its wide view (±10240 USD).
const BTC_SPOT: Market = Market { market: "binance-spot:BTCUSDT", hd_key: "binance-spot:BTCUSDT~hd", symbol: "BTCUSDT", step: 5.0, legacy_step: 25.0 };
const BTC_SPOT_WIDE: Market = Market { market: "wide/binance-spot:BTCUSDT", hd_key: "wide/binance-spot:BTCUSDT~hd", symbol: "BTCUSDT", step: 20.0, legacy_step: 100.0 };

fn markets() -> impl Iterator<Item = Market> {
    PERPETUAL_MARKETS.into_iter().chain([BTC_SPOT, BTC_SPOT_WIDE])
}

impl Market {
    fn is_spot(self) -> bool {
        self.market == BTC_SPOT.market || self.market == BTC_SPOT_WIDE.market
    }
}

pub(crate) fn market_of(name: &str) -> Option<Market> {
    markets().find(|m| m.market == name)
}
const PERP_STREAMS: [&str; 2] = ["wss://fstream.binance.com/public/ws", "wss://fstream.binance.com/ws"];
const SPOT_STREAMS: [&str; 2] = ["wss://data-stream.binance.vision/ws", "wss://stream.binance.com:9443/ws"];
const PERP_SNAPSHOT: &str = "https://fapi.binance.com/fapi/v1/depth?limit=1000&symbol=";
const SPOT_SNAPSHOT: &str = "https://data-api.binance.vision/api/v3/depth?limit=7500&symbol=";
/// A column this often.
const SAMPLE_MS: i64 = 3_000;
/// The two resolutions kept: a block's columns and how long each is kept.
const FINE: Res = Res { ms: SAMPLE_MS, block: 200, kept_ms: 7 * DAY };
pub(crate) const MINUTE: Res = Res { ms: 60_000, block: 360, kept_ms: 365 * DAY };
const DAY: i64 = 24 * 3_600_000;
/// The minute block being filled is written down this many flushes apart: it is six hours of
/// columns, and every write of it leaves Postgres an old copy to clean away.
const MINUTE_FLUSHES: u32 = 10;
/// Columns one reply may hold.
const MAX_COLUMNS: i64 = 4_000;
/// How often the blocks being filled are written down.
const FLUSH: Duration = Duration::from_secs(60);
/// Keep enough minute columns together for the row-delta codec to compress them.
const MINUTE_FRAME_MS: i64 = 10 * MINUTE.ms;
/// Bound the retry buffer when the archive disk is unavailable.
const MAX_PENDING: usize = 300;
/// Levels further than this share of the price are let go: no row reaches them.
const REACH: f64 = 0.06;
const RETRY_SECS: [u64; 5] = [1, 3, 5, 10, 30];
const SILENCE: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
pub(crate) struct Res {
    /// A column's width.
    pub(crate) ms: i64,
    /// Columns a block.
    block: i64,
    kept_ms: i64,
}

impl Res {
    /// The block a column `k` falls in, as the time it starts.
    pub(crate) fn start(&self, k: i64) -> i64 {
        k.div_euclid(self.block) * self.block * self.ms
    }
}

/// One side of the book: price in hundredths of a dollar to size in coins.
type Side = BTreeMap<i64, f64>;

#[derive(Default)]
pub(crate) struct Book {
    spot: bool,
    bids: Side,
    asks: Side,
    /// The last change applied, once the book is whole.
    last: Option<i64>,
    /// `last` is the snapshot's own id, no change yet applied after it: the next spans it rather than follows on.
    at_snapshot: bool,
}

fn cents(price: &str) -> Option<i64> {
    let p: f64 = price.parse().ok()?;
    (p.is_finite() && p > 0.0).then(|| (p * 100.0).round() as i64)
}

fn apply(side: &mut Side, levels: Option<&Value>) {
    for level in levels.and_then(Value::as_array).into_iter().flatten() {
        let (Some(price), Some(size)) = (level.get(0).and_then(Value::as_str).and_then(cents), level.get(1).and_then(Value::as_str).and_then(|s| s.parse::<f64>().ok())) else { continue };
        if size > 0.0 {
            side.insert(price, size);
        } else {
            side.remove(&price);
        }
    }
}

impl Book {
    /// The book from a snapshot, and the changes heard while it was asked for:
    /// those it already holds dropped, the rest applied if they follow on from it.
    fn snapshot(&mut self, body: &Value, buffered: &[Value]) -> bool {
        let Some(id) = body.get("lastUpdateId").and_then(Value::as_i64) else { return false };
        (self.bids, self.asks, self.last, self.at_snapshot) = (Side::new(), Side::new(), None, false);
        apply(&mut self.bids, body.get("bids"));
        apply(&mut self.asks, body.get("asks"));
        if self.spot {
            self.last = Some(id);
            return buffered.iter().all(|change| self.change(change));
        }
        for change in buffered {
            let (Some(from), Some(to)) = (change.get("U").and_then(Value::as_i64), change.get("u").and_then(Value::as_i64)) else { continue };
            if to < id {
                continue;
            }
            // The first change kept spans the snapshot; every one after follows on from the one before.
            if self.last.is_none() {
                if from > id {
                    return false;
                }
                apply(&mut self.bids, change.get("b"));
                apply(&mut self.asks, change.get("a"));
                self.last = Some(to);
            } else if !self.change(change) {
                return false;
            }
        }
        if self.last.is_none() {
            (self.last, self.at_snapshot) = (Some(id), true);
        }
        true
    }

    /// A change from the stream: false when one was missed and the book is no longer whole.
    fn change(&mut self, change: &Value) -> bool {
        let Some(last) = self.last else { return false };
        let Some(to) = change.get("u").and_then(Value::as_i64) else { return true };
        let prev = change.get("pu").and_then(Value::as_i64);
        if !self.spot && prev.is_none() {
            return true;
        }
        if to <= last {
            return true;
        }
        let from = change.get("U").and_then(Value::as_i64).unwrap_or(i64::MAX);
        if if self.spot || self.at_snapshot { from > last + 1 } else { prev != Some(last) } {
            self.last = None;
            return false;
        }
        apply(&mut self.bids, change.get("b"));
        apply(&mut self.asks, change.get("a"));
        (self.last, self.at_snapshot) = (Some(to), false);
        true
    }

    fn mid(&self) -> Option<f64> {
        let (bid, ask) = (*self.bids.keys().next_back()?, *self.asks.keys().next()?);
        (bid < ask).then(|| (bid + ask) as f64 / 200.0)
    }

    /// The book summed into rows of `step` around the price: a column, or none while it is not whole.
    fn column(&mut self, k: i64, step: f64) -> Option<Column> {
        self.last?;
        let mid = self.mid()?;
        // The recorded markets' steps are whole cents. Integer division
        // puts ticks on a grid boundary in the same row for every sample.
        let cents_per_row = (step * 100.0).round() as i64;
        let middle = ((mid * 200.0).round() as i64).div_euclid(cents_per_row * 2);
        let base = middle - MID as i64;
        let mut sizes = [0f64; ROWS];
        let mut bid = 0.0;
        for (side, is_bid) in [(&self.bids, true), (&self.asks, false)] {
            for (&price, size) in side {
                let r = price.div_euclid(cents_per_row) - base;
                if (0..ROWS as i64).contains(&r) {
                    sizes[r as usize] += size;
                    if is_bid && r == MID as i64 {
                        bid += size;
                    }
                }
            }
        }
        // Far levels are let go: Binance changes them now and then, and nothing reads them.
        let reach = if self.spot { REACH * 4.0 } else { REACH };
        let (lo, hi) = (((mid * (1.0 - reach)) * 100.0) as i64, ((mid * (1.0 + reach)) * 100.0) as i64);
        self.bids.retain(|p, _| *p >= lo);
        self.asks.retain(|p, _| *p <= hi);
        Some(Column { k, base, q: sizes.iter().map(|s| heat::quantize(*s)).collect(), bid: heat::quantize(bid) })
    }
}

pub(crate) fn pack(columns: &[Column]) -> Vec<u8> {
    deflate(columns, Compression::best())
}

fn deflate(columns: &[Column], compression: Compression) -> Vec<u8> {
    let mut z = DeflateEncoder::new(Vec::new(), compression);
    let _ = z.write_all(&heat::encode(columns));
    z.finish().unwrap_or_default()
}

fn unpack(bytes: &[u8], step: f64, market: Market) -> Option<Vec<Column>> {
    let mut raw = Vec::new();
    DeflateDecoder::new(bytes).read_to_end(&mut raw).ok()?;
    if step == market.step && let Some(columns) = heat::decode(&raw) {
        return Some(columns);
    }
    (step == market.legacy_step).then(|| heat::decode_legacy(&raw)).flatten()
}

fn on_grid(mut column: Column, step: f64, market: Market) -> Option<Column> {
    if step != market.step {
        return heat::regrid(&column, step, market.step);
    }
    if column.q.len() < ROWS {
        let pad = MID - column.q.len() / 2;
        column.base = column.base.checked_sub(pad as i64)?;
        let mut rows = vec![0; ROWS];
        rows[pad..pad + column.q.len()].copy_from_slice(&column.q);
        column.q = rows;
    }
    Some(column)
}

/// The blocks being filled, a resolution each.
#[derive(Default)]
struct Open {
    fine: Vec<Column>,
    minute: Vec<Column>,
}

impl Open {
    fn restore_closes(&mut self, previous_fine: Vec<Column>, k: i64, market: Market) {
        let minute = k.div_euclid(MINUTE.ms / FINE.ms);
        let mut history = History::new(MINUTE.start(minute) / MINUTE.ms, minute, 1);
        history.add_minutes(std::mem::take(&mut self.minute), market.step, Source::HdDatabase);
        for column in self.fine.iter().rev().cloned().chain(previous_fine.into_iter().rev()) {
            history.add_fine(column, market.step, Source::HdDatabase);
        }
        self.minute = history.finish(market);
    }
}

#[derive(Default)]
struct Pending {
    fine: VecDeque<Column>,
    minute: VecDeque<Column>,
    dropped: usize,
}

impl Pending {
    fn add(&mut self, column: Column) {
        let minute_k = column.k.div_euclid(MINUTE.ms / SAMPLE_MS);
        for (queue, column) in [(&mut self.fine, column.clone()), (&mut self.minute, Column { k: minute_k, ..column })] {
            match queue.back_mut() {
                Some(last) if last.k == column.k => *last = column,
                Some(last) if last.k > column.k => continue,
                _ => queue.push_back(column),
            }
            if queue.len() > MAX_PENDING {
                queue.pop_front();
                self.dropped += 1;
            }
        }
    }

    fn queue(&mut self, res: Res) -> &mut VecDeque<Column> {
        if res.ms == SAMPLE_MS { &mut self.fine } else { &mut self.minute }
    }

    fn take(&mut self, res: Res, now: i64) -> Vec<Column> {
        let open = now.div_euclid(res.ms);
        let queue = self.queue(res);
        let closed = queue.partition_point(|c| c.k < open);
        queue.drain(..closed).collect()
    }

    fn retry(&mut self, res: Res, mut batch: Vec<Column>) {
        let queue = self.queue(res);
        while let Some(column) = batch.pop() {
            if queue.front().is_none_or(|first| first.k > column.k) {
                queue.push_front(column);
            }
        }
        let overflow = queue.len().saturating_sub(MAX_PENDING);
        queue.drain(..overflow);
        self.dropped += overflow;
    }
}

struct Files {
    archive: Archive,
    pending: Mutex<HashMap<&'static str, Pending>>,
    /// Also used by the final flush on shutdown, which must not overtake an older batch.
    writer: Mutex<()>,
}

impl Files {
    fn restore_minutes(&self, m: Market) -> anyhow::Result<()> {
        let now = now_ms();
        let earliest = now - FINE.kept_ms;
        let from = self.archive.last(m.hd_key, MINUTE.ms, earliest, now)?
            .map_or(earliest, |last| (last + 1) * MINUTE.ms);
        let mut batch: Vec<Column> = Vec::new();
        let mut failure = None;
        let minutes_per_frame = MINUTE_FRAME_MS / MINUTE.ms;
        self.last_fine_per_minute(m.hd_key, from, now, false, |mut column| {
            column.k = column.k.div_euclid(MINUTE.ms / FINE.ms);
            if failure.is_some() {
                return;
            }
            if batch.first().is_some_and(|first| first.k.div_euclid(minutes_per_frame) != column.k.div_euclid(minutes_per_frame)) {
                if let Err(e) = self.archive.append(m.hd_key, MINUTE.ms, &batch) {
                    failure = Some(e);
                    return;
                }
                batch.clear();
            }
            batch.push(column);
        })?;
        if let Some(e) = failure {
            return Err(e);
        }
        let open = now.div_euclid(MINUTE.ms);
        let closed = batch.partition_point(|c| c.k < open);
        self.archive.append(m.hd_key, MINUTE.ms, &batch[..closed])?;
        if let Some(column) = batch.into_iter().nth(closed) {
            self.pending.lock().map_err(|_| anyhow::anyhow!("heatmap samples lock poisoned"))?
                .entry(m.hd_key).or_default().minute.push_back(column);
        }
        Ok(())
    }

    /// Keep the fine index so the reader can tell a close from a partial minute.
    fn last_fine_per_minute(&self, market: &str, from: i64, to: i64, legacy: bool, mut emit: impl FnMut(Column)) -> anyhow::Result<()> {
        let mut latest: Option<Column> = None;
        let by = MINUTE.ms / FINE.ms;
        let fold = |column: Column| {
            let k = column.k.div_euclid(by);
            if let Some(last) = latest.replace(column).filter(|last| last.k.div_euclid(by) != k) {
                emit(last);
            }
        };
        let (from, to) = (from.div_euclid(FINE.ms), to.div_euclid(FINE.ms));
        if legacy {
            self.archive.read_legacy(market, FINE.ms, from, to, fold)?;
        } else {
            self.archive.read(market, FINE.ms, from, to, fold)?;
        }
        if let Some(last) = latest {
            emit(last);
        }
        Ok(())
    }

    fn flush(&self, closing: bool) -> anyhow::Result<()> {
        let _writer = self.writer.lock().map_err(|_| anyhow::anyhow!("heatmap flush lock poisoned"))?;
        let now = now_ms();
        let batches = {
            let mut pending = self.pending.lock().map_err(|_| anyhow::anyhow!("heatmap samples lock poisoned"))?;
            let mut batches = Vec::new();
            for (&market, samples) in pending.iter_mut() {
                let lost = std::mem::take(&mut samples.dropped);
                if lost > 0 {
                    tracing::error!(market, lost, "unwritten heatmap samples dropped after archive I/O failure");
                }
                let fine_until = if closing { now + SAMPLE_MS } else { now };
                batches.push((market, FINE, samples.take(FINE, fine_until)));
                let minutes_until = if closing { now } else { now - now.rem_euclid(MINUTE_FRAME_MS) };
                batches.push((market, MINUTE, samples.take(MINUTE, minutes_until)));
            }
            batches
        };
        for (market, res, batch) in batches.into_iter().filter(|(_, _, batch)| !batch.is_empty()) {
            if let Err(e) = self.archive.append(market, res.ms, &batch) {
                tracing::warn!(market, resolution = res.ms, error = %e, "appending heatmap columns; will retry");
                self.pending.lock().map_err(|_| anyhow::anyhow!("heatmap samples lock poisoned"))?
                    .entry(market).or_default().retry(res, batch);
            }
        }
        Ok(())
    }
}

pub struct Heatmap {
    pool: deadpool_postgres::Pool,
    /// Each market's blocks being filled.
    open: Mutex<HashMap<&'static str, Open>>,
    /// Keep a periodic write from overtaking a block close or the final flush.
    database_writer: tokio::sync::Mutex<()>,
    files: Option<Arc<Files>>,
    readers: Arc<tokio::sync::Semaphore>,
}

impl Heatmap {
    pub fn start(pool: deadpool_postgres::Pool, doh: Arc<Doh>, archive: Option<Archive>) -> Arc<Self> {
        let files = archive.map(|archive| Arc::new(Files { archive, pending: Mutex::new(HashMap::new()), writer: Mutex::new(()) }));
        let it = Arc::new(Self { pool, open: Mutex::new(HashMap::new()), database_writer: tokio::sync::Mutex::new(()), files, readers: Arc::new(tokio::sync::Semaphore::new(2)) });
        let run = it.clone();
        tokio::spawn(async move {
            // The blocks a restart broke into, read back once: every write after is the whole block.
            if run.files.is_none() {
                for m in markets() {
                    if let Err(e) = run.restore(m).await {
                        tracing::warn!(market = m.market, error = %e, "reading back the heatmap blocks being filled");
                    }
                }
            } else if let Some(files) = run.files.clone() {
                if let Err(e) = tokio::task::spawn_blocking(move || {
                    for m in markets() {
                        if let Err(e) = files.restore_minutes(m) {
                            tracing::warn!(market = m.market, error = %e, "restoring minute heatmap columns from fine files");
                        }
                    }
                }).await {
                    tracing::warn!(error = %e, "restoring minute heatmap columns");
                }
            }
            tokio::spawn(keep(run.clone()));
            // A socket a market, each started a few seconds after the one before, its snapshot asked for once.
            for m in PERPETUAL_MARKETS.into_iter().chain([BTC_SPOT]) {
                tokio::spawn(follow(run.clone(), doh.clone(), m));
                sleep(Duration::from_secs(5)).await;
            }
        });
        tracing::info!(markets = ?markets().map(|m| m.market).collect::<Vec<_>>(), "recording the order book heatmap");
        it
    }

    pub(crate) async fn finish(&self) {
        if let Some(files) = &self.files {
            flush_files(files.clone(), true).await;
        } else {
            self.flush_database(true).await;
        }
    }

    async fn flush_database(&self, minutes: bool) {
        let _writer = self.database_writer.lock().await;
        let minute = now_ms().div_euclid(MINUTE.ms);
        let open: Vec<_> = match self.open.lock() {
            Ok(o) => markets()
                .filter_map(|m| Some((m, o.get(m.market)?)))
                .flat_map(|(m, o)| [Some((m, FINE, o.fine.clone())), (minutes || m.is_spot()).then(|| (m, MINUTE, o.minute[..o.minute.partition_point(|c| c.k < minute)].to_vec()))].into_iter().flatten())
                .collect(),
            Err(_) => return,
        };
        for (m, res, block) in open {
            if let Err(e) = write(&self.pool, m, res, &block).await {
                tracing::warn!(market = m.market, error = %e, "writing heatmap columns");
            }
        }
    }

    /// The blocks the time now falls in, as far as they were written before a restart.
    async fn restore(&self, m: Market) -> anyhow::Result<()> {
        let k = now_ms().div_euclid(SAMPLE_MS);
        let client = self.pool.get().await?;
        let mut held = Open::default();
        let market = m.hd_key;
        for (res, list, k) in [(FINE, &mut held.fine, k), (MINUTE, &mut held.minute, k * SAMPLE_MS / MINUTE.ms)] {
            let start = res.start(k);
            if let Some(row) = client.query_opt("SELECT step, data FROM heatmap_block WHERE market = $1 AND res = $2 AND start = $3", &[&market, &(res.ms as i32), &start]).await? {
                let step = row.get(0);
                *list = unpack(row.get(1), step, m).unwrap_or_default().into_iter()
                    .filter(|c| res.start(c.k) == start)
                    .filter_map(|c| on_grid(c, step, m)).collect();
            }
        }
        // After a restart a legacy partial tail would otherwise become an
        // interior, apparently complete minute on the next write.
        let previous = FINE.start(k) - FINE.block * FINE.ms;
        let row = client.query_opt(
            "SELECT step, data FROM heatmap_block WHERE market = $1 AND res = $2 AND start = $3",
            &[&market, &(FINE.ms as i32), &previous],
        ).await?;
        let previous_fine = row.map_or_else(Vec::new, |row| {
            let step = row.get(0);
            unpack(row.get(1), step, m).unwrap_or_default().into_iter().filter_map(|c| on_grid(c, step, m)).collect()
        });
        held.restore_closes(previous_fine, k, m);
        if let Ok(mut open) = self.open.lock() {
            open.insert(m.market, held);
        }
        Ok(())
    }

    /// A column into the blocks being filled; a block finished is handed back to be written.
    fn add(&self, m: Market, column: Column) -> Vec<(Res, Vec<Column>)> {
        if let Some(files) = &self.files {
            if let Ok(mut pending) = files.pending.lock() {
                pending.entry(m.hd_key).or_default().add(column);
            }
            return Vec::new();
        }
        let Ok(mut open) = self.open.lock() else { return Vec::new() };
        let Open { fine, minute } = open.entry(m.market).or_default();
        let mut done = Vec::new();
        let minute_k = column.k * SAMPLE_MS / MINUTE.ms;
        for (res, list, c) in [(FINE, fine, column.clone()), (MINUTE, minute, Column { k: minute_k, ..column })] {
            if list.first().is_some_and(|f| res.start(f.k) != res.start(c.k)) {
                done.push((res, std::mem::take(list)));
            }
            match list.last_mut() {
                // The same minute again: the book as it stands now.
                Some(last) if last.k == c.k => *last = c,
                _ => list.push(c),
            }
        }
        done
    }
}

async fn flush_files(files: Arc<Files>, closing: bool) {
    let result = tokio::task::spawn_blocking(move || files.flush(closing)).await;
    if let Err(e) = result.map_err(anyhow::Error::from).and_then(|r| r) {
        tracing::error!(error = %e, "flushing the heatmap archive");
    }
}

async fn follow(it: Arc<Heatmap>, doh: Arc<Doh>, m: Market) {
    let http = reqwest::Client::builder().dns_resolver(doh.resolver()).timeout(Duration::from_secs(15)).build().unwrap_or_default();
    let streams = if m.is_spot() { SPOT_STREAMS } else { PERP_STREAMS };
    let (mut attempt, mut at) = (0usize, 0usize);
    loop {
        let url = streams[at % streams.len()];
        match session(&it, &doh, &http, url, m).await {
            Ok(()) => attempt = 0,
            Err(e) => {
                tracing::warn!(market = m.market, url, error = %e, "heatmap book lost");
                sleep(Duration::from_secs(RETRY_SECS[attempt.min(RETRY_SECS.len() - 1)])).await;
                (attempt, at) = (attempt + 1, at + 1);
            }
        }
    }
}

async fn session(it: &Arc<Heatmap>, doh: &Doh, http: &reqwest::Client, url: &str, m: Market) -> anyhow::Result<()> {
    let mut ws = tokio::time::timeout(Duration::from_secs(15), doh.connect_ws(url)).await.map_err(|_| anyhow::anyhow!("connecting timed out"))??;
    let depth = if m.is_spot() { "depth" } else { "depth@500ms" };
    ws.send(Message::text(format!("{{\"method\":\"SUBSCRIBE\",\"params\":[\"{}@{depth}\"],\"id\":1}}", m.symbol.to_lowercase()))).await?;
    let mut book = Book { spot: m.is_spot(), ..Book::default() };
    let mut buffered: Vec<Value> = Vec::new();
    // The snapshot is asked for a moment after the stream starts, so no change between the two is missed.
    let mut asking = Some(Box::pin(async {
        sleep(Duration::from_millis(1_500)).await;
        let snapshot = if m.is_spot() { SPOT_SNAPSHOT } else { PERP_SNAPSHOT };
        let body = http.get(format!("{snapshot}{}", m.symbol)).send_limited().await?.error_for_status()?.bytes().await?;
        anyhow::Ok(serde_json::from_slice::<Value>(&body)?)
    }));
    let mut heard = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_millis(SAMPLE_MS as u64));
    loop {
        tokio::select! {
            frame = ws.next() => {
                let Some(frame) = frame else { return Ok(()) };
                heard = Instant::now();
                let text = match frame? {
                    Message::Text(text) => text,
                    Message::Ping(p) => { ws.send(Message::Pong(p)).await?; continue }
                    Message::Close(_) => return Ok(()),
                    _ => continue,
                };
                let Ok(change) = serde_json::from_str::<Value>(&text) else { continue };
                if change.get("e").and_then(Value::as_str) != Some("depthUpdate") {
                    continue;
                }
                if book.last.is_some() {
                    if !book.change(&change) {
                        anyhow::bail!("a change was missed");
                    }
                } else {
                    buffered.push(change);
                }
            }
            got = async { asking.as_mut().unwrap().await }, if asking.is_some() => {
                asking = None;
                if !book.snapshot(&got?, &buffered) {
                    anyhow::bail!("the snapshot and the stream do not line up");
                }
                buffered.clear();
                tracing::info!(market = m.market, "heatmap book whole");
            }
            _ = tick.tick() => {
                let now = now_ms();
                let _writer = if it.files.is_none() { Some(it.database_writer.lock().await) } else { None };
                for grid in std::iter::once(m).chain(m.is_spot().then_some(BTC_SPOT_WIDE)) {
                    if let Some(column) = book.column(now.div_euclid(SAMPLE_MS), grid.step) {
                        for (res, block) in it.add(grid, column) {
                            if let Err(e) = write(&it.pool, grid, res, &block).await {
                                tracing::warn!(error = %e, "writing heatmap columns");
                            }
                        }
                    }
                }
            }
            () = sleep_until(heard + SILENCE) => anyhow::bail!("nothing heard for {} seconds", SILENCE.as_secs()),
        }
    }
}

/// A block written down whole: the recorder holds all of it (see `restore`).
async fn write(pool: &deadpool_postgres::Pool, m: Market, res: Res, columns: &[Column]) -> anyhow::Result<()> {
    let Some(first) = columns.first() else { return Ok(()) };
    let start = res.start(first.k);
    pool.get()
        .await?
        .execute(
            "INSERT INTO heatmap_block (market, res, start, step, data) VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (market, res, start) DO UPDATE SET step = EXCLUDED.step, data = EXCLUDED.data",
            &[&m.hd_key, &(res.ms as i32), &start, &m.step, &pack(columns)],
        )
        .await?;
    Ok(())
}

/// The blocks being filled written down — the fine one every minute, and the minute
/// one every ten for perpetuals or every minute for spot — and past keeping trimmed every hour.
async fn keep(it: Arc<Heatmap>) {
    let mut trimmed = Instant::now();
    let mut flushes = 0u32;
    loop {
        sleep(FLUSH).await;
        flushes += 1;
        let minutes = flushes.is_multiple_of(MINUTE_FLUSHES);
        if let Some(files) = &it.files {
            flush_files(files.clone(), false).await;
        } else {
            it.flush_database(minutes).await;
        }
        if trimmed.elapsed() >= Duration::from_secs(3_600) {
            trimmed = Instant::now();
            for res in [FINE, MINUTE] {
                let before = now_ms() - res.kept_ms;
                if let Some(files) = it.files.clone() {
                    let result = tokio::task::spawn_blocking(move || files.archive.trim(res.ms, before)).await;
                    if let Err(e) = result.map_err(anyhow::Error::from).and_then(|r| r) {
                        tracing::warn!(error = %e, "trimming heatmap files");
                    }
                }
                let trim = async { it.pool.get().await?.execute("DELETE FROM heatmap_block WHERE res = $1 AND start < $2", &[&(res.ms as i32), &before]).await.map_err(anyhow::Error::from) };
                if let Err(e) = trim.await {
                    tracing::warn!(error = %e, "trimming heatmap columns");
                }
            }
        }
    }
}

/// `GET /api/heatmap/markets`: what this server records, at what row height, and for how long.
pub async fn recorded() -> Json<Value> {
    Json(json!({ "markets": markets().map(|m| json!({ "market": m.market, "step": m.step })).collect::<Vec<_>>(), "sampleMs": SAMPLE_MS, "keptDays": MINUTE.kept_ms / DAY }))
}

#[derive(Deserialize)]
pub struct Ask {
    market: String,
    from: i64,
    to: i64,
    /// A column's width in the reply, a whole number of three-second columns.
    every: i64,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    Bands,
    HdBands,
    Database,
    File,
    HdDatabase,
    HdFile,
}

impl Source {
    fn is_hd_recording(self) -> bool {
        self >= Self::HdDatabase
    }
}

/// Keep only the winning sample in each requested column. The latest time wins,
/// with real recordings ahead of coarse bands where their timestamps coincide.
struct History {
    from: i64,
    to: i64,
    every: i64,
    held: BTreeMap<i64, (Source, bool, Column, f64)>,
    /// Confirmed minute rows by recording grid, before grouping the response.
    closed_hd: BTreeSet<i64>,
    closed_legacy: BTreeSet<i64>,
}

impl History {
    fn new(from: i64, to: i64, every: i64) -> Self {
        Self { from, to, every, held: BTreeMap::new(), closed_hd: BTreeSet::new(), closed_legacy: BTreeSet::new() }
    }

    fn add(&mut self, column: Column, source: Source, step: f64) {
        self.add_ranked(column, source, step, false);
    }

    fn add_ranked(&mut self, column: Column, source: Source, step: f64, close: bool) {
        if !(self.from..=self.to).contains(&column.k) {
            return;
        }
        let k = column.k.div_euclid(self.every);
        match self.held.entry(k) {
            std::collections::btree_map::Entry::Vacant(slot) => { slot.insert((source, close, column, step)); }
            std::collections::btree_map::Entry::Occupied(mut slot) => {
                let (before, was_close, held, _) = slot.get();
                // On either price grid a close outranks a partial sample.
                let rank = |k, source: Source, close| (k, source.is_hd_recording(), close, source);
                if rank(column.k, source, close) > rank(held.k, *before, *was_close) {
                    slot.insert((source, close, column, step));
                }
            }
        }
    }

    fn finish(self, market: Market) -> Vec<Column> {
        // Delta decoding needs every sample, but only the winners need the wide grid.
        self.held.into_iter().filter_map(|(k, (_, _, column, step))| on_grid(Column { k, ..column }, step, market)).collect()
    }

    fn add_block(&mut self, data: &[u8], step: f64, market: Market, source: Source) {
        if let Some(columns) = unpack(data, step, market) {
            for column in columns {
                self.add(column, source, step);
            }
        }
    }

    fn add_minute_block(&mut self, data: &[u8], step: f64, market: Market, source: Source) {
        if let Some(columns) = unpack(data, step, market) {
            self.add_minutes(columns, step, source);
        }
    }

    fn add_minutes(&mut self, columns: Vec<Column>, step: f64, source: Source) {
        let next: Vec<Option<i64>> = columns.iter().skip(1).map(|c| Some(c.k)).chain([None]).collect();
        for (column, next) in columns.into_iter().zip(next) {
            // Writers also flush the running minute. Only the tail can be
            // provisional when the HD writer writes a block as a whole. The
            // legacy writer appended after a restart, behind a gap, so its
            // minute is confirmed only by the next minute in the block.
            let close = match source {
                Source::HdDatabase => next.is_some(),
                Source::Database => next == Some(column.k + 1),
                _ => false,
            };
            self.add_minute(column, source, step, close);
        }
    }

    fn add_minute(&mut self, column: Column, source: Source, step: f64, close: bool) {
        if close && (self.from..=self.to).contains(&column.k) {
            let closed = if source.is_hd_recording() { &mut self.closed_hd } else { &mut self.closed_legacy };
            closed.insert(column.k);
        }
        self.add_ranked(column, source, step, close);
    }

    fn has_close(&self, minute: i64, source: Source) -> bool {
        // An HD close also makes legacy fine data at that minute redundant.
        self.closed_hd.contains(&minute) || (!source.is_hd_recording() && self.closed_legacy.contains(&minute))
    }

    fn fine_window(&self, from: i64, to: i64, source: Source) -> Option<(i64, i64)> {
        let first = (from..=to).find(|&k| !self.has_close(k, source))?;
        let last = (first..=to).rfind(|&k| !self.has_close(k, source))?;
        Some((first, last))
    }

    fn missing_fine_blocks(&self, from: i64, to: i64, source: Source) -> Vec<i64> {
        let mut blocks = Vec::new();
        for minute in from..=to {
            let start = FINE.start(minute * (MINUTE.ms / FINE.ms));
            if blocks.last() != Some(&start) && !self.has_close(minute, source) {
                blocks.push(start);
            }
        }
        blocks
    }

    fn add_fine(&mut self, mut column: Column, step: f64, source: Source) {
        let by = MINUTE.ms / FINE.ms;
        let close = column.k.rem_euclid(by) == by - 1;
        column.k = column.k.div_euclid(by);
        if self.has_close(column.k, source) {
            return;
        }
        self.add_minute(column, source, step, close);
    }

    fn add_fine_block(&mut self, data: &[u8], step: f64, market: Market, source: Source, from: i64, to: i64) {
        if let Some(columns) = unpack(data, step, market) {
            // Fine blocks end at minute boundaries. Newest samples win within a minute.
            for column in columns.into_iter().rev().filter(|c| (from..=to).contains(&c.k)) {
                self.add_fine(column, step, source);
            }
        }
    }

    fn add_files(&mut self, files: &Files, m: Market, res: Res, recent: i64, to: i64) {
        let minutes = res.ms == MINUTE.ms;
        let sources = [(m.hd_key, Source::HdFile, m.step, false), (m.market, Source::File, m.legacy_step, true)];
        for (key, source, step, legacy) in sources {
            let from = self.from;
            let through = self.to;
            let add = |column| self.add_minute(column, source, step, minutes);
            let result = if legacy {
                files.archive.read_legacy(key, res.ms, from, through, add)
            } else {
                files.archive.read(key, res.ms, from, through, add)
            };
            if let Err(e) = result {
                tracing::warn!(market = key, error = %e, "reading heatmap archive files");
            }
        }
        if minutes {
            for (key, source, step, legacy) in sources {
                let Some((first, last)) = self.fine_window(recent, self.to, source) else { continue };
                let through = to.min((last + 1) * MINUTE.ms - 1);
                let result = files.last_fine_per_minute(key, first * MINUTE.ms, through, legacy, |column| self.add_fine(column, step, source));
                if let Err(e) = result {
                    tracing::warn!(market = key, error = %e, "reading the latest heatmap minutes");
                }
            }
        }
    }
}

const READ_HEAT_BLOCKS: &str =
    "SELECT step, data FROM heatmap_block WHERE market = $1 AND res = $2 AND start > $3 AND start <= $4 ORDER BY start";

/// `GET /api/heatmap?market=&from=&to=&every=`: the columns in that span, each
/// `every` wide, packed as `tradoor_codec::heat` writes them and deflated; the
/// rows' height in `x-heat-step`.
pub async fn columns(State(state): State<AppState>, Query(ask): Query<Ask>) -> ApiResult<Response> {
    let Some(m) = market_of(&ask.market) else {
        return Err(ApiError::bad_request("this server does not record that market's book"));
    };
    if ask.every < SAMPLE_MS || ask.every % SAMPLE_MS != 0 || ask.to < ask.from || ask.to.saturating_sub(ask.from) / ask.every > MAX_COLUMNS {
        return Err(ApiError::bad_request(format!("ask for at most {MAX_COLUMNS} columns, each a whole number of {SAMPLE_MS} ms")));
    }
    let body = state.heatmap.read_history(&state.pool, m, &ask).await?;
    Ok(([(header::CONTENT_TYPE, "application/octet-stream"), (header::HeaderName::from_static("x-heat-step"), m.step.to_string().as_str()), (header::CACHE_CONTROL, "no-store")], body).into_response())
}

impl Heatmap {
    async fn read_history(&self, pool: &deadpool_postgres::Pool, m: Market, ask: &Ask) -> anyhow::Result<Vec<u8>> {
        let mut permit = self.readers.clone().acquire_owned().await?;
        // Minutes where a reply's column is a minute or more; else every column.
        let res = if ask.every % MINUTE.ms == 0 { MINUTE } else { FINE };
        let span = res.block * res.ms;
        let now = now_ms();
        let (from, to) = (ask.from.max(now - res.kept_ms), ask.to.min(now));
        let mut history = History::new(from.div_euclid(res.ms), to.div_euclid(res.ms), ask.every / res.ms);
        let minutes = res.ms == MINUTE.ms;
        let recent = from.max(now - 2 * MINUTE_FRAME_MS);
        if from <= to {
            let client = pool.get().await?;
            // The minute bands from Binance backfill times without a real recording.
            let bands = crate::heatmap_history::bands(m.market);
            let hd_bands = crate::heatmap_history::hd_bands(m);
            let mut sources = vec![(m.market, Source::Database), (m.hd_key, Source::HdDatabase)];
            if minutes && !m.is_spot() {
                sources.extend([(bands.as_str(), Source::Bands), (hd_bands.as_str(), Source::HdBands)]);
            }
            for (market, source) in sources {
                let r = res.ms as i32;
                let after = from - span;
                let params: [&(dyn tokio_postgres::types::ToSql + Sync); 4] = [&market, &r, &after, &to];
                let rows = client.query_raw(READ_HEAT_BLOCKS, params).await?;
                futures_util::pin_mut!(rows);
                while let Some(row) = rows.next().await {
                    let row = row?;
                    if minutes {
                        history.add_minute_block(row.get(1), row.get(0), m, source);
                    } else {
                        history.add_block(row.get(1), row.get(0), m, source);
                    }
                    tokio::task::consume_budget().await;
                }
            }
        }
        if let Some(files) = self.files.clone().filter(|_| from <= to) {
            // Hold the reader slot during the blocking work even if the request is cancelled.
            (history, permit) = tokio::task::spawn_blocking(move || {
                history.add_files(&files, m, res, recent.div_euclid(MINUTE.ms), to);
                (history, permit)
            }).await?;
        } else if from <= to {
            let from = recent.div_euclid(res.ms) * (res.ms / FINE.ms);
            let through = to.div_euclid(FINE.ms);
            let open = self.open.lock().ok().and_then(|open| open.get(m.market).map(|book| {
                book.fine.iter().rev().filter(|c| (from..=through).contains(&c.k)).cloned().collect::<Vec<_>>()
            }));
            for column in open.into_iter().flatten() {
                if minutes {
                    history.add_fine(column, m.step, Source::HdDatabase);
                } else {
                    history.add_ranked(column, Source::HdDatabase, m.step, true);
                }
            }
        }
        // After switching to files, DB-only gaps can be older than the current
        // recorder's tail. Read only retained fine blocks with unresolved minutes.
        let fine_from = if self.files.is_some() { from.max(now - FINE.kept_ms) } else { recent };
        let first = fine_from.div_euclid(MINUTE.ms);
        let (hd_blocks, legacy_blocks) = if minutes && fine_from <= to {
            (
                history.missing_fine_blocks(first, history.to, Source::HdDatabase),
                history.missing_fine_blocks(first, history.to, Source::Database),
            )
        } else {
            (Vec::new(), Vec::new())
        };
        let (send, mut recv) = tokio::sync::mpsc::channel::<tokio_postgres::Row>(2);
        let body = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let first = first * (MINUTE.ms / FINE.ms);
            let last = to.div_euclid(FINE.ms);
            while let Some(row) = recv.blocking_recv() {
                let source = if row.get(0) { Source::HdDatabase } else { Source::Database };
                history.add_fine_block(row.get(2), row.get(1), m, source, first, last);
            }
            deflate(&history.finish(m), Compression::fast())
        });
        if !hd_blocks.is_empty() || !legacy_blocks.is_empty() {
            let fine_ms = FINE.ms as i32;
            let client = pool.get().await?;
            let params: [&(dyn tokio_postgres::types::ToSql + Sync); 5] = [&m.hd_key, &m.market, &fine_ms, &hd_blocks, &legacy_blocks];
            let rows = client.query_raw(
                "SELECT market = $1 AS hd, step, data FROM heatmap_block
                 WHERE res = $3 AND ((market = $1 AND start = ANY($4)) OR (market = $2 AND start = ANY($5)))
                 ORDER BY market DESC, start",
                params,
            ).await?;
            futures_util::pin_mut!(rows);
            while let Some(row) = rows.next().await {
                send.send(row?).await?;
            }
        }
        drop(send);
        body.await.map_err(anyhow::Error::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(k: i64, size: u32) -> Column {
        Column { k, base: 2_272, q: vec![size; ROWS], bid: 0 }
    }

    #[test]
    fn file_flush_drains_only_closed_samples_and_keeps_the_minutes_latest_book() {
        let mut pending = Pending::default();
        pending.add(sample(1200, 1));
        pending.add(sample(1219, 2));
        let fine = pending.take(FINE, 1219 * SAMPLE_MS);
        assert_eq!(fine, [sample(1200, 1)]);
        assert!(pending.take(MINUTE, 1219 * SAMPLE_MS).is_empty());
        pending.add(sample(1220, 3));
        assert_eq!(pending.take(MINUTE, 1220 * SAMPLE_MS), [sample(60, 2)]);
        assert_eq!(pending.take(FINE, 1220 * SAMPLE_MS), [sample(1219, 2)]);
        assert!(pending.take(FINE, 1220 * SAMPLE_MS).is_empty());
    }

    #[test]
    fn a_failed_file_flush_requeues_new_columns_without_repeating_the_current_sample() {
        let mut pending = Pending::default();
        pending.add(sample(1200, 1));
        let batch = pending.take(FINE, 1201 * SAMPLE_MS);
        pending.add(sample(1201, 2));
        pending.add(sample(1201, 3));
        pending.retry(FINE, batch);
        assert_eq!(pending.take(FINE, 1202 * SAMPLE_MS), [sample(1200, 1), sample(1201, 3)]);
    }

    #[test]
    fn folding_keeps_the_last_time_and_prefers_a_recording_at_equal_times() {
        let mut held = History::new(0, 120, 10);
        let m = PERPETUAL_MARKETS[0];
        held.add(sample(63, 1), Source::File, m.step);
        held.add(sample(66, 2), Source::Bands, m.step);
        held.add(sample(66, 3), Source::Database, m.step);
        held.add(sample(65, 4), Source::File, m.step);
        held.add(sample(66, 5), Source::File, m.step);
        held.add(sample(80, 6), Source::Database, m.step);
        assert_eq!(held.finish(m), [sample(6, 5), sample(8, 6)]);
    }

    fn levels(rows: &[(&str, &str)]) -> Value {
        Value::Array(rows.iter().map(|(p, q)| json!([p, q])).collect())
    }

    #[test]
    fn a_book_lines_up_its_snapshot_and_changes_and_samples_into_rows() {
        let mut book = Book::default();
        let snapshot = json!({ "lastUpdateId": 100, "bids": levels(&[("60000.0", "2"), ("59990.5", "1")]), "asks": levels(&[("60010.0", "3")]) });
        // Heard while the snapshot was asked for: one it holds, one spanning it, one after.
        let buffered = vec![
            json!({ "e": "depthUpdate", "U": 90, "u": 95, "pu": 89, "b": [], "a": [] }),
            json!({ "e": "depthUpdate", "U": 96, "u": 104, "pu": 95, "b": levels(&[("59990.5", "0")]), "a": [] }),
            json!({ "e": "depthUpdate", "U": 105, "u": 110, "pu": 104, "b": [], "a": levels(&[("60030.0", "40")]) }),
        ];
        assert!(book.snapshot(&snapshot, &buffered));
        assert_eq!(book.last, Some(110));
        assert!(!book.bids.contains_key(&5_999_050), "a level emptied by a change is gone");
        // On the stream: one following on, then one after a gap.
        assert!(book.change(&json!({ "e": "depthUpdate", "U": 111, "u": 112, "pu": 110, "b": levels(&[("60000.0", "5")]), "a": [] })));
        assert!(!book.change(&json!({ "e": "depthUpdate", "U": 120, "u": 121, "pu": 118, "b": [], "a": [] })));
        let step = PERPETUAL_MARKETS[0].step;
        assert_eq!(book.column(1, step), None, "a book with a change missed is not sampled");

        assert!(book.snapshot(&json!({ "lastUpdateId": 200, "bids": levels(&[("60000.0", "5")]), "asks": levels(&[("60003.0", "3"), ("60030.0", "40")]) }), &[]));
        let c = book.column(7, step).unwrap();
        assert_eq!((c.k, c.base), (7, 12_000 - MID as i64));
        assert!((heat::size_of(c.q[MID]) - 8.0).abs() < 0.2, "$60,000 to $60,005: five bid and three ask");
        assert!((c.sides(MID).0 - 5.0).abs() < 0.15, "five of them bids");
        assert!((heat::size_of(c.q[MID + 6]) - 40.0).abs() < 1.0);
        // A snapshot newer than every change heard: the next one spans it.
        let mut newer = Book::default();
        assert!(newer.snapshot(&json!({ "lastUpdateId": 300, "bids": levels(&[("60000.0", "1")]), "asks": levels(&[("60010.0", "1")]) }), &[json!({ "e": "depthUpdate", "U": 280, "u": 290, "pu": 279, "b": [], "a": [] })]));
        assert!(newer.change(&json!({ "e": "depthUpdate", "U": 295, "u": 305, "pu": 290, "b": [], "a": [] })));
        assert!(newer.change(&json!({ "e": "depthUpdate", "U": 306, "u": 310, "pu": 305, "b": [], "a": [] })));
        assert!(!Book { last: Some(300), at_snapshot: true, ..Book::default() }.change(&json!({ "e": "depthUpdate", "U": 302, "u": 305, "pu": 301, "b": [], "a": [] })));
        // A snapshot the changes skip past does not line up.
        let mut other = Book::default();
        assert!(!other.snapshot(&snapshot, &[json!({ "e": "depthUpdate", "U": 103, "u": 104, "pu": 102, "b": [], "a": [] })]));
    }

    #[test]
    fn spot_uses_its_own_sequence_and_preserves_depth_for_wide_recording() {
        let mut book = Book { spot: true, ..Book::default() };
        let snapshot = json!({
            "lastUpdateId": 100,
            "bids": levels(&[("45999.99", "2"), ("40000.00", "10")]),
            "asks": levels(&[("46000.01", "3")])
        });
        assert!(book.snapshot(&snapshot, &[
            json!({ "U": 98, "u": 100, "b": levels(&[("40000.00", "0")]), "a": [] }),
            json!({ "U": 101, "u": 102, "b": levels(&[("45999.99", "4")]), "a": [] }),
        ]));
        assert_eq!(book.last, Some(102));
        let standard = book.column(1, BTC_SPOT.step).unwrap();
        let wide = book.column(1, BTC_SPOT_WIDE.step).unwrap();
        assert_eq!(standard.base, 9_200 - MID as i64);
        assert!((heat::size_of(wide.q[(2_000 - wide.base) as usize]) - 10.0).abs() < 0.3);
        assert!(!book.change(&json!({ "U": 104, "u": 105, "b": [], "a": [] })));
        assert!(book.column(2, BTC_SPOT.step).is_none());
    }

    #[test]
    fn columns_fill_blocks_at_both_resolutions() {
        let it = Heatmap {
            pool: deadpool_postgres::Config { url: Some("postgres://nobody@127.0.0.1:1/none".into()), ..Default::default() }.create_pool(Some(deadpool_postgres::Runtime::Tokio1), tokio_postgres::NoTls).unwrap(),
            open: Mutex::new(HashMap::new()),
            database_writer: tokio::sync::Mutex::new(()),
            files: None,
            readers: Arc::new(tokio::sync::Semaphore::new(2)),
        };
        let column = |k: i64, size: f64| Column { k, base: 2_272, q: vec![heat::quantize(size); ROWS], bid: 0 };
        // A block of the fine columns is 200 of them; the next one starts another.
        let first = FINE.block * 1_000;
        for k in first..first + FINE.block {
            assert!(it.add(PERPETUAL_MARKETS[0], column(k, 1.0)).is_empty());
        }
        let done = it.add(PERPETUAL_MARKETS[0], column(first + FINE.block, 1.0));
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].1.len(), FINE.block as usize);
        let open = it.open.lock().unwrap();
        // Twenty three-second columns a minute, folded: ten minutes and the start of the next.
        assert_eq!(open[PERPETUAL_MARKETS[0].market].minute.len(), 11);
        let packed = pack(&done[0].1);
        let m = PERPETUAL_MARKETS[0];
        assert_eq!(unpack(&packed, m.step, m).unwrap(), done[0].1);
        assert!(packed.len() < 600, "two hundred columns that never change pack small: {}", packed.len());
    }

    #[test]
    fn decimal_market_rows_begin_at_the_tick() {
        let mut book = Book::default();
        assert!(book.snapshot(&json!({ "lastUpdateId": 1, "bids": [["3000.20", "1"]], "asks": [["3000.40", "2"]] }), &[]));
        let c = book.column(0, PERPETUAL_MARKETS[1].step).unwrap();
        assert_eq!((c.base, c.q[MID], c.q[MID + 1], c.bid), (15_001 - MID as i64, heat::quantize(1.0), heat::quantize(2.0), heat::quantize(1.0)));
    }

    #[test]
    fn mixed_blocks_fold_to_one_grid_with_recorded_columns_ahead_of_bands() {
        let m = PERPETUAL_MARKETS[0];
        let legacy = legacy_wall(20);

        let mut current = Column { k: 22, base: 12_000 - MID as i64, q: vec![0; ROWS], bid: 0 };
        current.q[MID + 10] = heat::quantize(30.0);
        let new = pack(&[current.clone()]);
        let bands = pack(&[Column { q: vec![0; ROWS], ..current.clone() }]);
        let folded = |every| {
            let mut history = History::new(20, 23, every);
            history.add_block(&legacy, m.legacy_step, m, Source::Database);
            history.add_block(&new, m.step, m, Source::HdDatabase);
            history.add_block(&bands, m.step, m, Source::HdBands);
            history.finish(m)
        };
        let held = folded(2);
        assert_eq!(held.iter().map(|c| c.k).collect::<Vec<_>>(), [10, 11]);
        let old = &held[0];
        let wall = (12_010 - old.base) as usize;
        assert_eq!(&old.q[wall - 1..wall + 6].iter().map(|&q| q > 0).collect::<Vec<_>>(), &[false, true, true, true, true, true, false]);
        assert!((old.q[wall..wall + 5].iter().map(|&q| heat::size_of(q)).sum::<f64>() - 30.0).abs() < 0.8);
        assert_eq!(held[1], Column { k: 11, ..current.clone() });
        assert_eq!(folded(5), [Column { k: 4, ..current.clone() }]);
        assert!(unpack(&pack(&[current]), 25.0, m).is_none());
    }

    #[test]
    fn spot_rows_match_the_perpetual_and_legacy_spot_history_regrids() {
        let perp = PERPETUAL_MARKETS[0];
        assert_eq!((BTC_SPOT.step, BTC_SPOT.legacy_step), (perp.step, perp.legacy_step));
        assert_eq!((BTC_SPOT_WIDE.step, BTC_SPOT_WIDE.legacy_step), (4.0 * perp.step, 4.0 * perp.legacy_step));
        for m in [BTC_SPOT, BTC_SPOT_WIDE] {
            // The legacy wall is 30 coins in old row 2402: five new rows from 12010 on, at the same price.
            let mut history = History::new(20, 20, 1);
            history.add_block(&legacy_wall(20), m.legacy_step, m, Source::Database);
            let held = history.finish(m);
            assert_eq!(held.len(), 1, "{}", m.market);
            let column = &held[0];
            assert_eq!(column.q.len(), ROWS);
            let filled: Vec<i64> = column.q.iter().enumerate().filter(|&(_, &q)| q > 0).map(|(r, _)| column.base + r as i64).collect();
            assert_eq!(filled, (12_010..12_015).collect::<Vec<_>>(), "{}", m.market);
            assert!((12_010.0 * m.step - 2_402.0 * m.legacy_step).abs() < 1e-9);
            assert!((column.q.iter().map(|&q| heat::size_of(q)).sum::<f64>() - 30.0).abs() < 0.8, "{}", m.market);
        }
    }

    fn legacy_wall(k: i64) -> Vec<u8> {
        use tradoor_codec::varint::{put_i, put_u};
        let mut old = vec![0, 1, 1];
        put_u(&mut old, k as u64);
        put_i(&mut old, 2_272);
        put_u(&mut old, 130);
        put_i(&mut old, i64::from(heat::quantize(30.0)));
        put_u(&mut old, 125);
        put_i(&mut old, 0);
        let mut z = DeflateEncoder::new(Vec::new(), Compression::best());
        z.write_all(&old).unwrap();
        z.finish().unwrap()
    }

    #[test]
    fn a_midminute_flush_cannot_hide_the_recorded_close() {
        let m = PERPETUAL_MARKETS[0];
        let packed = deflate(&[sample(1200, 1), sample(1219, 20), sample(1220, 3), sample(1224, 4)], Compression::fast());
        let partial = deflate(&[sample(60, 2)], Compression::fast());
        for width in [1, 5] {
            let mut history = History::new(60, 61, width);
            history.add_block(&partial, m.step, m, Source::HdDatabase);
            history.add_fine_block(&packed, m.step, m, Source::HdDatabase, 1200, 1223);
            let expected = if width == 1 { vec![sample(60, 20), sample(61, 3)] } else { vec![sample(12, 3)] };
            assert_eq!(history.finish(m), expected);
        }
    }

    #[test]
    fn a_fine_fragment_cannot_replace_a_complete_minute() {
        let m = PERPETUAL_MARKETS[0];
        let minute = deflate(&[sample(60, 20), sample(61, 30)], Compression::fast());
        let mut history = History::new(60, 60, 1);
        history.add_minute_block(&minute, m.step, m, Source::HdDatabase);
        assert_eq!(history.fine_window(60, 60, Source::HdDatabase), None);
        let fine = deflate(&[sample(1200, 1), sample(1218, 2)], Compression::fast());
        history.add_fine_block(&fine, m.step, m, Source::HdDatabase, 1200, 1219);
        assert_eq!(history.finish(m), [sample(60, 20)]);
    }

    #[test]
    fn legacy_minute_closes_bound_the_legacy_fine_fallback() {
        let m = PERPETUAL_MARKETS[0];
        let mut history = History::new(60, 70, 1);
        history.add_minutes((60..=70).map(|k| sample(k, 20)).collect(), m.legacy_step, Source::Database);

        assert_eq!(history.missing_fine_blocks(60, 70, Source::Database), [70 * MINUTE.ms]);
        assert_eq!(history.missing_fine_blocks(60, 70, Source::HdDatabase), [60 * MINUTE.ms, 70 * MINUTE.ms]);
        history.add_fine(sample(61 * 20 + 19, 50), m.legacy_step, Source::Database);
        assert_eq!(history.held[&61].2.q[MID], 20);
        history.add_fine(sample(61 * 20 + 19, 30), m.step, Source::HdDatabase);
        assert_eq!(history.held[&61].2.q[MID], 30);
        history.add_fine(sample(70 * 20 + 19, 40), m.legacy_step, Source::Database);
        assert_eq!(history.held[&70].2.q[MID], 40);
    }

    #[test]
    fn a_legacy_minute_before_a_restart_gap_stays_repairable() {
        // A legacy restart reloaded the block flushed mid-minute 62 and appended after a gap.
        let m = PERPETUAL_MARKETS[0];
        let mut history = History::new(60, 70, 1);
        history.add_minutes([60, 62, 67, 68].into_iter().map(|k| sample(k, 20)).collect(), m.legacy_step, Source::Database);

        assert_eq!(history.closed_legacy, BTreeSet::from([67]));
        assert_eq!(history.missing_fine_blocks(60, 70, Source::Database), [60 * MINUTE.ms, 70 * MINUTE.ms]);
        history.add_fine(sample(62 * 20 + 19, 50), m.legacy_step, Source::Database);
        assert_eq!(history.held[&62].2.q[MID], 50);
        // A close of the confirmed minute is not read again.
        history.add_fine(sample(67 * 20 + 19, 50), m.legacy_step, Source::Database);
        assert_eq!(history.held[&67].2.q[MID], 20);
    }

    #[test]
    fn restarting_at_a_fine_block_boundary_repairs_the_provisional_minute_before_appending() {
        let m = PERPETUAL_MARKETS[0];
        let mut open = Open { minute: vec![sample(68, 15), sample(69, 2)], fine: vec![sample(1400, 30)] };
        open.restore_closes(vec![sample(1385, 2), sample(1399, 20)], 1400, m);
        assert_eq!(open.minute, [sample(68, 15), sample(69, 20), sample(70, 30)]);
    }

    #[tokio::test]
    #[ignore = "needs a migrated Postgres at DATABASE_URL"]
    async fn a_fresh_file_archive_preserves_database_closes() {
        let pool = deadpool_postgres::Config { url: Some(std::env::var("DATABASE_URL").unwrap()), ..Default::default() }
            .create_pool(Some(deadpool_postgres::Runtime::Tokio1), tokio_postgres::NoTls).unwrap();
        let name = format!("fixture:heatmap-transition-{}-{}", std::process::id(), now_ms());
        let dir = std::env::temp_dir().join(&name);
        let m = Market { hd_key: format!("{name}~hd").leak(), market: name.leak(), ..PERPETUAL_MARKETS[0] };
        let it = Heatmap {
            pool,
            open: Mutex::new(HashMap::new()),
            database_writer: tokio::sync::Mutex::new(()),
            files: Some(Arc::new(Files { archive: Archive::open(&dir).unwrap(), pending: Mutex::default(), writer: Mutex::default() })),
            readers: Arc::new(tokio::sync::Semaphore::new(2)),
        };
        // The handover can predate the normal 20-minute recorder tail.
        let k = now_ms().div_euclid(FINE.block * FINE.ms) * (FINE.block * FINE.ms / MINUTE.ms) - 34;
        let by = MINUTE.ms / FINE.ms;
        write(&it.pool, m, MINUTE, &[sample(k, 2)]).await.unwrap();
        write(&it.pool, m, FINE, &[
            sample(k * by, 2),
            sample((k + 1) * by - 1, 20),
            sample((k + 1) * by, 3),
            sample((k + 1) * by + 10, 30),
            sample((k + 2) * by - 1, 300),
        ]).await.unwrap();

        let read = |to, width| {
            let it = &it;
            async move {
                let ask = Ask { market: m.market.into(), from: k * MINUTE.ms, to, every: width * MINUTE.ms };
                let bytes = it.read_history(&it.pool, m, &ask).await.unwrap();
                unpack(&bytes, m.step, m).unwrap()
            }
        };
        let before_close = read((k + 1) * MINUTE.ms + 11 * FINE.ms, 1).await;
        let minutes = read((k + 2) * MINUTE.ms - 1, 1).await;
        let candle = read((k + 2) * MINUTE.ms - 1, 5).await;
        it.files.as_ref().unwrap().archive.append(m.hd_key, MINUTE.ms, &[sample(k, 40)]).unwrap();
        let mixed = read((k + 2) * MINUTE.ms - 1, 1).await;
        it.pool.get().await.unwrap()
            .execute("DELETE FROM heatmap_block WHERE market = $1", &[&m.hd_key]).await.unwrap();
        drop(it);
        std::fs::remove_dir_all(dir).unwrap();

        let sizes = |cols: Vec<Column>| cols.iter().map(|c| (c.k, c.q[MID])).collect::<Vec<_>>();
        assert_eq!(sizes(before_close), [(k, 20), (k + 1, 30)]);
        assert_eq!(sizes(minutes), [(k, 20), (k + 1, 300)]);
        assert_eq!(sizes(candle), [(k.div_euclid(5), 300)]);
        assert_eq!(sizes(mixed), [(k, 40), (k + 1, 300)]);
    }

    #[tokio::test]
    #[ignore = "needs a migrated Postgres at DATABASE_URL"]
    async fn rollback_can_write_to_both_legacy_resolutions_without_touching_hd() {
        let pool = deadpool_postgres::Config { url: Some(std::env::var("DATABASE_URL").unwrap()), ..Default::default() }
            .create_pool(Some(deadpool_postgres::Runtime::Tokio1), tokio_postgres::NoTls).unwrap();
        let name = format!("fixture:heatmap-rollback-{}", now_ms());
        let hd = format!("{name}~hd").leak();
        let m = Market { market: name.leak(), hd_key: hd, ..PERPETUAL_MARKETS[0] };
        let client = pool.get().await.unwrap();
        let old_write = "INSERT INTO heatmap_block (market, res, start, step, data) VALUES ($1, $2, $3, 25.0, $4)
                         ON CONFLICT (market, res, start) DO UPDATE SET step = EXCLUDED.step, data = EXCLUDED.data";
        for res in [FINE, MINUTE] {
            let start = res.start(now_ms().div_euclid(res.ms));
            let k = start / res.ms;
            let params: &[&(dyn tokio_postgres::types::ToSql + Sync)] = &[&m.market, &(res.ms as i32), &start];
            let legacy = legacy_wall(k);
            client.execute(old_write, &[params[0], params[1], params[2], &legacy]).await.unwrap();

            let current = Column { k: k + 1, base: 12_000 - MID as i64, q: vec![heat::quantize(3.0); ROWS], bid: 0 };
            write(&pool, m, res, &[current.clone()]).await.unwrap();
            let read = "SELECT step, data FROM heatmap_block WHERE market = $1 AND res = $2 AND start = $3";
            let old = client.query_one(read, params).await.unwrap();
            assert_eq!(old.get::<_, &[u8]>(1), legacy);

            let after_rollback = legacy_wall(k + 2);
            client.execute(old_write, &[params[0], params[1], params[2], &after_rollback]).await.unwrap();
            let new = client.query_one(read, &[&m.hd_key, params[1], params[2]]).await.unwrap();
            let old = client.query_one(read, params).await.unwrap();
            let mut history = History::new(k, k + 2, 1);
            history.add_block(new.get(1), new.get(0), m, Source::HdDatabase);
            history.add_block(old.get(1), old.get(0), m, Source::Database);
            let columns = history.finish(m);
            assert_eq!(columns[0], current);
            assert_eq!(columns[1].k, k + 2);
        }
        client.execute("DELETE FROM heatmap_block WHERE market = ANY($1)", &[&[m.market, m.hd_key].as_slice()]).await.unwrap();
    }
}
