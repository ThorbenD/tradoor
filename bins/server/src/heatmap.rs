//! The order book heatmap's history: Binance's BTC, ETH and SOL perpetuals
//! and BTCUSDT spot, sampled every three seconds so a chart can show the book
//! from before it was opened (web/src/components/Heatmap.tsx draws it).
//!
//! The book is kept from Binance's REST snapshot and its changes on the
//! stream: a gap in update IDs means a new snapshot. Every three seconds the book is summed
//! into rows of its market's step around the price, a column of `ROWS` of them.
//!
//! Columns are stored in blocks, packed as `tradoor_codec::heat` writes them.
//! The file archive appends only new samples and also reads legacy history from PostgreSQL. Two
//! resolutions are kept: every column for a week, and a column a minute — the
//! book as it stood at the minute's close, so what was filled or pulled in it
//! is gone, as it was from the book — for a year. A reader is sent columns already folded to its chart's
//! width, never every three-second column of a month.

use tradoor_limits::Limited;
use std::collections::{BTreeMap, HashMap, VecDeque};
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

/// The market recorded, and a row's height in dollars.
/// A market recorded: its name, Binance's symbol, and a row's height in price —
/// a round step near 0.04% of the price, as the page picks its own
/// (web/src/lib/heatmap.ts, heatStep), so the two line up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Market {
    pub(crate) market: &'static str,
    pub(crate) symbol: &'static str,
    pub(crate) step: f64,
}

pub(crate) const PERPETUAL_MARKETS: [Market; 3] = [
    Market { market: "binance-perp:BTCUSDT", symbol: "BTCUSDT", step: 25.0 },
    Market { market: "binance-perp:ETHUSDT", symbol: "ETHUSDT", step: 1.0 },
    Market { market: "binance-perp:SOLUSDT", symbol: "SOLUSDT", step: 0.05 },
];

const BTC_SPOT: Market = Market { market: "binance-spot:BTCUSDT", symbol: "BTCUSDT", step: 25.0 };
const BTC_SPOT_WIDE: Market = Market { market: "wide/binance-spot:BTCUSDT", symbol: "BTCUSDT", step: 100.0 };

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
        let base = (mid / step).floor() as i64 - (ROWS / 2) as i64;
        let mut sizes = [0f64; ROWS];
        for (price, size) in self.bids.iter().chain(self.asks.iter()) {
            let r = (*price as f64 / 100.0 / step).floor() as i64 - base;
            if (0..ROWS as i64).contains(&r) {
                sizes[r as usize] += size;
            }
        }
        // The row the price is in holds the best bid and the best ask: how much of it is bids.
        let bid: f64 = self.bids.iter().filter(|(p, _)| (**p as f64 / 100.0 / step).floor() as i64 - base == MID as i64).map(|(_, s)| s).sum();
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

pub(crate) fn unpack(bytes: &[u8]) -> Option<Vec<Column>> {
    let mut raw = Vec::new();
    DeflateDecoder::new(bytes).read_to_end(&mut raw).ok()?;
    heat::decode(&raw)
}

/// The blocks being filled, a resolution each.
#[derive(Default)]
struct Open {
    fine: Vec<Column>,
    minute: Vec<Column>,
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
    fn restore_minutes(&self, market: &'static str) -> anyhow::Result<()> {
        let now = now_ms();
        let earliest = now - FINE.kept_ms;
        let from = self.archive.last(market, MINUTE.ms, earliest, now)?
            .map_or(earliest, |last| (last + 1) * MINUTE.ms);
        let mut batch: Vec<Column> = Vec::new();
        let mut failure = None;
        let minutes_per_frame = MINUTE_FRAME_MS / MINUTE.ms;
        self.minutes_from_fine(market, from, now, |column| {
            if failure.is_some() {
                return;
            }
            if batch.first().is_some_and(|first| first.k.div_euclid(minutes_per_frame) != column.k.div_euclid(minutes_per_frame)) {
                if let Err(e) = self.archive.append(market, MINUTE.ms, &batch) {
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
        self.archive.append(market, MINUTE.ms, &batch[..closed])?;
        if let Some(column) = batch.into_iter().nth(closed) {
            self.pending.lock().map_err(|_| anyhow::anyhow!("heatmap samples lock poisoned"))?
                .entry(market).or_default().minute.push_back(column);
        }
        Ok(())
    }

    fn minutes_from_fine(&self, market: &str, from: i64, to: i64, mut emit: impl FnMut(Column)) -> anyhow::Result<()> {
        let mut latest: Option<Column> = None;
        self.archive.read(market, FINE.ms, from.div_euclid(FINE.ms), to.div_euclid(FINE.ms), |mut column| {
            column.k = column.k.div_euclid(MINUTE.ms / FINE.ms);
            let k = column.k;
            if let Some(last) = latest.replace(column).filter(|last| last.k != k) {
                emit(last);
            }
        })?;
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
    files: Option<Arc<Files>>,
    readers: Arc<tokio::sync::Semaphore>,
}

impl Heatmap {
    pub fn start(pool: deadpool_postgres::Pool, doh: Arc<Doh>, archive: Option<Archive>) -> Arc<Self> {
        let files = archive.map(|archive| Arc::new(Files { archive, pending: Mutex::new(HashMap::new()), writer: Mutex::new(()) }));
        let it = Arc::new(Self { pool, open: Mutex::new(HashMap::new()), files, readers: Arc::new(tokio::sync::Semaphore::new(2)) });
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
                        if let Err(e) = files.restore_minutes(m.market) {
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
        }
    }

    /// The blocks the time now falls in, as far as they were written before a restart.
    async fn restore(&self, m: Market) -> anyhow::Result<()> {
        let k = now_ms().div_euclid(SAMPLE_MS);
        let client = self.pool.get().await?;
        let mut held = Open::default();
        for (res, list, k) in [(FINE, &mut held.fine, k), (MINUTE, &mut held.minute, k * SAMPLE_MS / MINUTE.ms)] {
            let start = res.start(k);
            if let Some(row) = client.query_opt("SELECT data FROM heatmap_block WHERE market = $1 AND res = $2 AND start = $3", &[&m.market, &(res.ms as i32), &start]).await? {
                *list = unpack(row.get::<_, &[u8]>(0)).unwrap_or_default().into_iter().filter(|c| res.start(c.k) == start).collect();
            }
        }
        if let Ok(mut open) = self.open.lock() {
            open.insert(m.market, held);
        }
        Ok(())
    }

    /// A column into the blocks being filled; a block finished is handed back to be written.
    fn add(&self, m: Market, column: Column) -> Vec<(Res, Vec<Column>)> {
        if let Some(files) = &self.files {
            if let Ok(mut pending) = files.pending.lock() {
                pending.entry(m.market).or_default().add(column);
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
            &[&m.market, &(res.ms as i32), &start, &m.step, &pack(columns)],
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
            let open: Vec<(Market, Res, Vec<Column>)> = match it.open.lock() {
                Ok(o) => markets()
                    .filter_map(|m| Some((m, o.get(m.market)?)))
                    .flat_map(|(m, o)| [Some((m, FINE, o.fine.clone())), (minutes || m.is_spot()).then(|| (m, MINUTE, o.minute.clone()))].into_iter().flatten())
                    .collect(),
                Err(_) => continue,
            };
            for (m, res, block) in open {
                if let Err(e) = write(&it.pool, m, res, &block).await {
                    tracing::warn!(error = %e, "writing heatmap columns");
                }
            }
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
    Database,
    File,
}

/// Keep only the winning sample in each requested column. The latest time wins,
/// with real recordings ahead of coarse bands where their timestamps coincide.
struct History {
    from: i64,
    to: i64,
    every: i64,
    held: BTreeMap<i64, (Source, Column)>,
}

impl History {
    fn new(from: i64, to: i64, every: i64) -> Self {
        Self { from, to, every, held: BTreeMap::new() }
    }

    fn add(&mut self, column: Column, source: Source) {
        if !(self.from..=self.to).contains(&column.k) {
            return;
        }
        let k = column.k.div_euclid(self.every);
        match self.held.entry(k) {
            std::collections::btree_map::Entry::Vacant(slot) => { slot.insert((source, column)); }
            std::collections::btree_map::Entry::Occupied(mut slot) => {
                let (before, held) = slot.get();
                if (column.k, source) > (held.k, *before) {
                    slot.insert((source, column));
                }
            }
        }
    }

    fn finish(self) -> Vec<Column> {
        self.held.into_iter().map(|(k, (_, column))| Column { k, ..column }).collect()
    }
}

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
    let permit = state.heatmap.readers.clone().acquire_owned().await.map_err(anyhow::Error::from)?;
    // Minutes where a reply's column is a minute or more; else every column.
    let res = if ask.every % MINUTE.ms == 0 { MINUTE } else { FINE };
    let span = res.block * res.ms;
    let now = now_ms();
    let (from, to) = (ask.from.max(now - res.kept_ms), ask.to.min(now));
    let mut history = History::new(from.div_euclid(res.ms), to.div_euclid(res.ms), ask.every / res.ms);
    if from <= to {
        let client = state.pool.get().await?;
        // The minute bands from Binance backfill times without a real recording.
        let bands = crate::heatmap_history::bands(m.market);
        let sources = std::iter::once((m.market, Source::Database))
            .chain((res.ms == MINUTE.ms && !m.is_spot()).then_some((bands.as_str(), Source::Bands)));
        for (market, source) in sources {
            let r = res.ms as i32;
            let after = from - span;
            let params: [&(dyn tokio_postgres::types::ToSql + Sync); 4] = [&market, &r, &after, &to];
            let rows = client.query_raw(
                "SELECT data FROM heatmap_block WHERE market = $1 AND res = $2 AND start > $3 AND start <= $4 ORDER BY start",
                params,
            ).await?;
            futures_util::pin_mut!(rows);
            while let Some(row) = rows.next().await {
                if let Some(columns) = unpack(row?.get::<_, &[u8]>(0)) {
                    for column in columns {
                        history.add(column, source);
                    }
                }
                tokio::task::consume_budget().await;
            }
        }
    }
    let files = state.heatmap.files.clone();
    let body = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        if let Some(files) = files.filter(|_| from <= to) {
            let result = files.archive.read(m.market, res.ms, history.from, history.to, |column| history.add(column, Source::File));
            if let Err(e) = result {
                tracing::warn!(market = m.market, error = %e, "reading heatmap archive files");
            }
            if res.ms == MINUTE.ms {
                let recent = from.max(now - 2 * MINUTE_FRAME_MS);
                if recent <= to {
                    let result = files.minutes_from_fine(m.market, recent - recent.rem_euclid(MINUTE.ms), to, |column| history.add(column, Source::File));
                    if let Err(e) = result {
                        tracing::warn!(market = m.market, error = %e, "reading the latest heatmap minutes");
                    }
                }
            }
        }
        deflate(&history.finish(), Compression::fast())
    }).await.map_err(anyhow::Error::from)?;
    Ok(([(header::CONTENT_TYPE, "application/octet-stream"), (header::HeaderName::from_static("x-heat-step"), m.step.to_string().as_str()), (header::CACHE_CONTROL, "no-store")], body).into_response())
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
        held.add(sample(63, 1), Source::File);
        held.add(sample(66, 2), Source::Bands);
        held.add(sample(66, 3), Source::Database);
        held.add(sample(65, 4), Source::File);
        held.add(sample(66, 5), Source::File);
        held.add(sample(80, 6), Source::Database);
        assert_eq!(held.finish(), [sample(6, 5), sample(8, 6)]);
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
        assert_eq!(book.column(1, 25.0), None, "a book with a change missed is not sampled");

        assert!(book.snapshot(&json!({ "lastUpdateId": 200, "bids": levels(&[("60000.0", "5")]), "asks": levels(&[("60010.0", "3"), ("60030.0", "40")]) }), &[]));
        let c = book.column(7, 25.0).unwrap();
        assert_eq!((c.k, c.base), (7, 2_400 - 128));
        assert!((heat::size_of(c.q[128]) - 8.0).abs() < 0.2, "$60,000 to $60,025: five bid and three ask");
        assert!((c.sides(128).0 - 5.0).abs() < 0.15, "five of them bids");
        assert!((heat::size_of(c.q[129]) - 40.0).abs() < 1.0);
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
        assert!(1_600 < standard.base);
        assert!((heat::size_of(wide.q[(400 - wide.base) as usize]) - 10.0).abs() < 0.3);
        assert!(!book.change(&json!({ "U": 104, "u": 105, "b": [], "a": [] })));
        assert!(book.column(2, BTC_SPOT.step).is_none());
    }

    #[test]
    fn columns_fill_blocks_at_both_resolutions() {
        let it = Heatmap {
            pool: deadpool_postgres::Config { url: Some("postgres://nobody@127.0.0.1:1/none".into()), ..Default::default() }.create_pool(Some(deadpool_postgres::Runtime::Tokio1), tokio_postgres::NoTls).unwrap(),
            open: Mutex::new(HashMap::new()),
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
        assert_eq!(unpack(&packed).unwrap(), done[0].1);
        assert!(packed.len() < 600, "two hundred columns that never change pack small: {}", packed.len());
    }
}
