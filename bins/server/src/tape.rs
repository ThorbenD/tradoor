//! The last day of every trade on a few busy markets (BTC, ETH, SOL and gold
//! on Binance futures): what tick and range charts are cut from. No exchange
//! serves a day of trades back, so a chart of them otherwise starts empty at
//! every load.
//!
//! An hour a file, `{data}/tape/{venue}/{SYMBOL}/{hour}.bin.gz`: gzip of
//! `TDT1`, the price and size decimals (a byte each), then per trade the
//! milliseconds since the one before (the hour's start for the first), the
//! price in steps since the one before, and the size in steps doubled, plus
//! one where the buyer took it, as varints (the first two zigzag). The hour
//! still filling is held in memory and served from there, written down every
//! half minute so a restart keeps it. A day is kept, and the hour filling.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use axum::extract::Query;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use tradoor_codec::varint::{put_i, put_u, Reader};
use tradoor_core::format::decimals_of;
use tradoor_store::now_ms;

/// The markets kept: the prints come from the footprint recorder's sockets.
pub const MARKETS: [&str; 4] = ["binance-perp:BTCUSDT", "binance-perp:ETHUSDT", "binance-perp:SOLUSDT", "binance-perp:XAUUSDT"];
const HOUR: i64 = 3_600_000;
/// The closed hours kept, besides the one filling.
const KEPT_HOURS: i64 = 24;
const MAGIC: &[u8; 4] = b"TDT1";
/// Finer than any exchange writes a price or a size.
const MAX_DECIMALS: usize = 8;
const WRITE: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trade {
    pub at: i64,
    pub price: f64,
    pub qty: f64,
    pub buy: bool,
}

#[derive(Default)]
struct Hour {
    start: i64,
    trades: Vec<Trade>,
}

pub struct Tape {
    root: PathBuf,
    /// Per market, the hour filling.
    filling: Mutex<HashMap<String, Hour>>,
    /// Hours closed and not yet written down: served from here till they are.
    closed: Mutex<Vec<(String, Hour)>>,
}

static TAPE: OnceLock<Tape> = OnceLock::new();

pub fn get() -> Option<&'static Tape> {
    TAPE.get()
}

pub fn kept(market: &str) -> bool {
    MARKETS.contains(&market)
}

/// The tape kept from now on; the hour filling read back if a run before wrote it.
pub fn start(data_dir: &Path) {
    let tape = Tape { root: data_dir.join("tape"), filling: Mutex::new(HashMap::new()), closed: Mutex::new(Vec::new()) };
    let now = now_ms();
    let start = now - now.rem_euclid(HOUR);
    if let Ok(mut filling) = tape.filling.lock() {
        for market in MARKETS {
            let trades = tape.path(market, start).and_then(|p| std::fs::read(p).ok()).and_then(|gz| unpack(start, &gz)).unwrap_or_default();
            filling.insert(market.to_string(), Hour { start, trades });
        }
    }
    if TAPE.set(tape).is_err() {
        return;
    }
    tokio::spawn(async {
        let mut every = tokio::time::interval(WRITE);
        loop {
            every.tick().await;
            if let Err(e) = tokio::task::spawn_blocking(|| TAPE.get().map(Tape::write).unwrap_or(Ok(()))).await.unwrap_or_else(|e| Err(e.into())) {
                tracing::warn!(error = %e, "writing the tape");
            }
        }
    });
}

impl Tape {
    fn path(&self, market: &str, hour: i64) -> Option<PathBuf> {
        let (venue, symbol) = market.split_once(':')?;
        Some(self.root.join(venue).join(symbol).join(format!("{hour}.bin.gz")))
    }

    /// One trade, at the exchange's time. One older than the hour filling is
    /// late for an hour closed, and dropped: a closed hour never changes.
    pub fn add(&self, market: &str, at: i64, price: f64, qty: f64, buy: bool) {
        if !kept(market) || !(price.is_finite() && price > 0.0 && qty.is_finite() && qty > 0.0) {
            return;
        }
        let start = at - at.rem_euclid(HOUR);
        let Ok(mut filling) = self.filling.lock() else { return };
        let hour = filling.entry(market.to_string()).or_insert_with(|| Hour { start, trades: Vec::new() });
        if start < hour.start {
            return;
        }
        if start > hour.start {
            let done = std::mem::replace(hour, Hour { start, trades: Vec::with_capacity(hour.trades.len()) });
            if let Ok(mut closed) = self.closed.lock() {
                closed.push((market.to_string(), done));
            }
        }
        hour.trades.push(Trade { at, price, qty, buy });
    }

    /// The closed hours written for good, the one filling as it stands, and the day-old ones let go of.
    fn write(&self) -> anyhow::Result<()> {
        let closed = std::mem::take(&mut *self.closed.lock().map_err(|_| anyhow::anyhow!("tape lock poisoned"))?);
        for (market, hour) in &closed {
            self.put(market, hour)?;
        }
        let filling: Vec<(String, Hour)> = {
            let f = self.filling.lock().map_err(|_| anyhow::anyhow!("tape lock poisoned"))?;
            f.iter().map(|(m, h)| (m.clone(), Hour { start: h.start, trades: h.trades.clone() })).collect()
        };
        for (market, hour) in &filling {
            if !hour.trades.is_empty() {
                self.put(market, hour)?;
            }
        }
        let now = now_ms();
        let oldest = now - now.rem_euclid(HOUR) - KEPT_HOURS * HOUR;
        for market in MARKETS {
            let Some(dir) = self.path(market, 0).and_then(|p| p.parent().map(Path::to_path_buf)) else { continue };
            let Ok(files) = std::fs::read_dir(&dir) else { continue };
            for file in files.flatten() {
                let name = file.file_name();
                let hour = name.to_str().and_then(|n| n.strip_suffix(".bin.gz")).and_then(|n| n.parse::<i64>().ok());
                if hour.is_some_and(|h| h < oldest) {
                    let _ = std::fs::remove_file(file.path());
                }
            }
        }
        Ok(())
    }

    fn put(&self, market: &str, hour: &Hour) -> anyhow::Result<()> {
        let Some(path) = self.path(market, hour.start) else { return Ok(()) };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let part = path.with_extension("part");
        std::fs::write(&part, pack(hour.start, &hour.trades))?;
        std::fs::rename(&part, &path)?;
        Ok(())
    }

    /// An hour of a market's trades, packed, and whether it is still filling.
    fn read(&self, market: &str, start: i64) -> Option<(Vec<u8>, bool)> {
        if let Some(h) = self.filling.lock().ok()?.get(market).filter(|h| h.start == start) {
            return Some((pack(start, &h.trades), true));
        }
        if let Some((_, h)) = self.closed.lock().ok()?.iter().find(|(m, h)| m == market && h.start == start) {
            return Some((pack(start, &h.trades), false));
        }
        std::fs::read(self.path(market, start)?).ok().map(|gz| (gz, false))
    }
}

fn scale(decimals: u8) -> f64 {
    10f64.powi(i32::from(decimals))
}

/// An hour's trades as the file has them.
pub fn pack(start: i64, trades: &[Trade]) -> Vec<u8> {
    let finest = |f: fn(&Trade) -> f64| trades.iter().map(|t| decimals_of(f(t))).max().unwrap_or(0).min(MAX_DECIMALS) as u8;
    let (pd, qd) = (finest(|t| t.price), finest(|t| t.qty));
    let (ps, qs) = (scale(pd), scale(qd));
    let mut raw = Vec::with_capacity(8 + trades.len() * 6);
    raw.extend_from_slice(MAGIC);
    raw.extend_from_slice(&[pd, qd]);
    let (mut at, mut price) = (start, 0i64);
    for t in trades {
        let p = (t.price * ps).round() as i64;
        put_i(&mut raw, t.at - at);
        put_i(&mut raw, p - price);
        put_u(&mut raw, ((t.qty * qs).round().max(0.0) as u64) << 1 | u64::from(t.buy));
        (at, price) = (t.at, p);
    }
    let mut gz = flate2::write::GzEncoder::new(Vec::with_capacity(raw.len() / 2), flate2::Compression::default());
    gz.write_all(&raw).expect("writing to a Vec cannot fail");
    gz.finish().expect("writing to a Vec cannot fail")
}

pub fn unpack(start: i64, gz: &[u8]) -> Option<Vec<Trade>> {
    let mut raw = Vec::new();
    flate2::read::GzDecoder::new(gz).read_to_end(&mut raw).ok()?;
    let mut r = Reader::new(raw.strip_prefix(MAGIC)?);
    let (ps, qs) = (scale(r.u8()?), scale(r.u8()?));
    let (mut at, mut price) = (start, 0i64);
    let mut out = Vec::new();
    while !r.is_empty() {
        at += r.i()?;
        price += r.i()?;
        let q = r.u()?;
        out.push(Trade { at, price: price as f64 / ps, qty: (q >> 1) as f64 / qs, buy: q & 1 == 1 });
    }
    Some(out)
}

#[derive(Deserialize)]
pub struct Ask {
    market: String,
    hour: i64,
}

/// `GET /api/tape?market=&hour=`: an hour of a market's trades, its file sent
/// as it is with `Content-Encoding: gzip`, which the browser unzips (and the
/// compression layer leaves alone). A closed hour never changes and is kept as
/// long as it is; 404 for an hour not kept.
pub async fn hour(Query(ask): Query<Ask>) -> Response {
    let now = now_ms();
    let filling = now - now.rem_euclid(HOUR);
    if !kept(&ask.market) {
        return (StatusCode::BAD_REQUEST, "this server does not keep that market's trades").into_response();
    }
    if ask.hour.rem_euclid(HOUR) != 0 || ask.hour > filling {
        return (StatusCode::BAD_REQUEST, "ask for an hour that has begun, by its first millisecond").into_response();
    }
    let read = TAPE.get().filter(|_| ask.hour >= filling - KEPT_HOURS * HOUR).and_then(|t| t.read(&ask.market, ask.hour));
    let Some((bytes, open)) = read else { return (StatusCode::NOT_FOUND, "no trades kept for that hour").into_response() };
    let cache = if open { "no-store" } else { "public, max-age=90000, immutable" };
    ([(header::CONTENT_TYPE, "application/octet-stream"), (header::CONTENT_ENCODING, "gzip"), (header::CACHE_CONTROL, cache)], bytes).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_hour_of_trades_packs_small_and_reads_back() {
        let start = 1_800_000_000_000 - 1_800_000_000_000 % HOUR;
        let trades = vec![
            Trade { at: start + 12, price: 84_000.1, qty: 0.5, buy: true },
            Trade { at: start + 12, price: 83_999.7, qty: 0.002, buy: false },
            Trade { at: start + 900, price: 84_003.0, qty: 1.5, buy: true },
            Trade { at: start + 3_599_999, price: 84_001.2, qty: 12.0, buy: false },
        ];
        let gz = pack(start, &trades);
        assert_eq!(unpack(start, &gz), Some(trades));
        let many: Vec<Trade> = (0..10_000).map(|i| Trade { at: start + i * 300, price: 84_000.0 + (i % 7) as f64 * 0.1, qty: 0.001 * (1 + i % 50) as f64, buy: i % 3 == 0 }).collect();
        let gz = pack(start, &many);
        assert!(gz.len() < 40_000, "a few bytes a trade: {}", gz.len());
        assert_eq!(unpack(start, &gz).map(|t| t.len()), Some(10_000));
    }

    #[test]
    fn hours_roll_over_and_late_trades_are_dropped() {
        let dir = std::env::temp_dir().join(format!("tradoor-tape-{}", std::process::id()));
        let tape = Tape { root: dir.clone(), filling: Mutex::new(HashMap::new()), closed: Mutex::new(Vec::new()) };
        let m = "binance-perp:BTCUSDT";
        let start = now_ms() - now_ms().rem_euclid(HOUR) - HOUR;
        tape.add(m, start + 5, 1.0, 1.0, true);
        tape.add("binance-perp:DOGEUSDT", start + 6, 1.0, 1.0, true);
        tape.add(m, start + HOUR + 1, 2.0, 1.0, false);
        tape.add(m, start + 7, 3.0, 1.0, true);
        assert_eq!(tape.read(m, start).map(|(gz, open)| (unpack(start, &gz).map(|t| t.len()), open)), Some((Some(1), false)));
        assert!(tape.read(m, start + HOUR).is_some_and(|(_, open)| open));
        assert!(tape.read("binance-perp:DOGEUSDT", start).is_none());
        tape.write().unwrap();
        assert!(tape.closed.lock().unwrap().is_empty());
        assert!(tape.read(m, start).is_some_and(|(gz, open)| !open && unpack(start, &gz).is_some_and(|t| t[0].price == 1.0)));
        let _ = std::fs::remove_dir_all(dir);
    }
}
