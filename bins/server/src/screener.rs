//! The screener: the 1500 busiest perpetuals on Binance, Bybit, OKX, Bitget
//! and Hyperliquid, with their change over five minutes, an hour and a day,
//! turnover, open interest and its change over the hour, funding, and a day's
//! line of the price.
//!
//! Each exchange is read from its bulk lists (`tradoor_venues::screener`): a
//! request or two for every market it has, every 15 s while someone has the
//! panel open and every minute otherwise, so the hour's history is there when
//! they open it. Binance publishes no list of open interest, so it is read a
//! market at a time in the background. The exchanges say nothing of five
//! minutes or an hour ago: each market keeps its own minutes for an hour and
//! half-hours for a day, written to disk every few minutes so a restart does
//! not blank them.
//!
//! A market that comes into the list without a day of half-hours (the first
//! start, or one new to the top) has its line filled from its exchange's
//! half-hour candles: a request per market, once, each exchange paced by its
//! own budget.
//!
//! A browser asks for a window of rows, sorted and filtered here, so it gets
//! the fifty it shows rather than the 1500.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use tradoor_limits::Limited;
use tradoor_store::now_ms;
use tradoor_venues::screener::{self as lists, Stat};

use crate::api::AppState;

/// The markets listed, the busiest by the day's turnover.
const TOP: usize = 1500;
/// Markets that follow no coin (stocks, indices, commodities, forex), ranked apart and
/// kept beside the coins' `TOP`: few would make the coins' cut, and they are what the user asks for.
const TOP_TRADFI: usize = 300;
/// The catalogue's classes are read again this often: a listing is new now and then, not every minute.
const CLASSES_EVERY: Duration = Duration::from_secs(3600);
/// How often the lists are read while someone has the panel open, and otherwise.
const WATCHED: Duration = Duration::from_secs(15);
const IDLE: Duration = Duration::from_secs(60);
/// The panel counts as open this long after its last request.
const VIEWED_MS: i64 = 10 * 60_000;
/// A market no list has carried for this long is left out, and after a day forgotten.
const STALE_MS: i64 = 5 * 60_000;
const FORGET_MS: i64 = 24 * 3_600_000;
const MINUTE_MS: i64 = 60_000;
const HALF_MS: i64 = 30 * MINUTE_MS;
/// An hour of minutes and the one before it.
const MINUTES: usize = 61;
/// A day of half-hours: the line drawn beside each market.
const HALVES: usize = 48;
/// The most rows one request answers with.
const PAGE_MAX: usize = 100;
/// How often the history is written to disk.
const SAVE_EVERY: Duration = Duration::from_secs(5 * 60);
/// How often markets short of a day's line are looked for, the half-hours that count
/// as a day (a few may be missing), and how long before a market is asked again.
const LINE_CHECK: Duration = Duration::from_secs(60);
const LINE_FULL: usize = HALVES - 4;
const LINE_RETRY_MS: i64 = 6 * 3_600_000;
/// Binance's open interest, a market at a time: two a second while watched, one every two otherwise.
const OI_WATCHED: Duration = Duration::from_millis(500);
const OI_IDLE: Duration = Duration::from_secs(2);

const BINANCE: &str = "binance-perp";
const BYBIT: &str = "bybit-perp";
const OKX: &str = "okx-perp";
const BITGET: &str = "bitget-perp";
const HYPERLIQUID: &str = "hyperliquid-perp";

/// The line's characters, lowest to highest; `.` where nothing was recorded.
const LEVELS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

struct Market {
    last: f64,
    change: Option<f64>,
    turnover: f64,
    /// In coins.
    open_interest: Option<f64>,
    funding: Option<f64>,
    seen: i64,
    /// Each minute's last price and open interest, at `minute % MINUTES`.
    minute_at: [u32; MINUTES],
    minute_price: [f32; MINUTES],
    minute_oi: [f32; MINUTES],
    half_at: [u32; HALVES],
    half_price: [f32; HALVES],
    /// The exchange's own name, where its candles are asked by it.
    native: Option<String>,
    /// When its line was last asked of the exchange's candles.
    line_tried: i64,
}

impl Market {
    fn new() -> Self {
        Self {
            last: 0.0,
            change: None,
            turnover: 0.0,
            open_interest: None,
            funding: None,
            seen: 0,
            minute_at: [0; MINUTES],
            minute_price: [f32::NAN; MINUTES],
            minute_oi: [f32::NAN; MINUTES],
            half_at: [0; HALVES],
            half_price: [f32::NAN; HALVES],
            native: None,
            line_tried: 0,
        }
    }

    /// Half-hours of the last day that hold a price.
    fn halves(&self, now: i64) -> usize {
        let half = (now / HALF_MS) as u32;
        (0..HALVES).filter(|&i| half.saturating_sub(self.half_at[i]) < HALVES as u32 && self.half_price[i].is_finite()).count()
    }

    /// The day's half-hours from candles, where none was recorded; the one now running stays live.
    fn fill(&mut self, closes: &[(i64, f64)], now: i64) {
        let half = (now / HALF_MS) as u32;
        for &(open, close) in closes {
            let h = (open / HALF_MS) as u32;
            if h >= half || half - h >= HALVES as u32 {
                continue;
            }
            let i = h as usize % HALVES;
            if self.half_at[i] != h || !self.half_price[i].is_finite() {
                self.half_at[i] = h;
                self.half_price[i] = close as f32;
            }
        }
    }

    /// A list's reading; what it does not carry is kept from before.
    fn read(&mut self, s: &Stat, now: i64) {
        self.last = s.last;
        self.change = s.change_pct;
        self.turnover = s.turnover.unwrap_or(0.0);
        if s.open_interest.is_some() {
            self.open_interest = s.open_interest;
        }
        if s.funding.is_some() {
            self.funding = s.funding;
        }
        if s.native.is_some() {
            self.native.clone_from(&s.native);
        }
        self.seen = now;
        self.record(now);
    }

    fn record(&mut self, now: i64) {
        let minute = (now / MINUTE_MS) as u32;
        let i = minute as usize % MINUTES;
        self.minute_at[i] = minute;
        self.minute_price[i] = self.last as f32;
        self.minute_oi[i] = self.open_interest.map_or(f32::NAN, |o| o as f32);
        let half = (now / HALF_MS) as u32;
        let j = half as usize % HALVES;
        self.half_at[j] = half;
        self.half_price[j] = self.last as f32;
    }

    /// The price and open interest `minutes` ago, or a minute either side of it.
    fn ago(&self, now: i64, minutes: u32) -> (Option<f64>, Option<f64>) {
        let at = (now / MINUTE_MS) as u32 - minutes;
        for m in [at, at - 1, at + 1] {
            let i = m as usize % MINUTES;
            if self.minute_at[i] == m && self.minute_price[i].is_finite() {
                let oi = self.minute_oi[i];
                return (Some(f64::from(self.minute_price[i])), oi.is_finite().then_some(f64::from(oi)));
            }
        }
        (None, None)
    }

    /// The day's half-hours, oldest first, as `LEVELS` between their low and high.
    fn line(&self, now: i64) -> String {
        let half = (now / HALF_MS) as u32;
        let points: Vec<Option<f32>> = (0..HALVES as u32)
            .rev()
            .map(|back| {
                let h = half - back;
                let i = h as usize % HALVES;
                (self.half_at[i] == h && self.half_price[i].is_finite()).then_some(self.half_price[i])
            })
            .collect();
        let (lo, hi) = points.iter().flatten().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        points
            .iter()
            .map(|p| match p {
                None => '.',
                Some(_) if hi <= lo => LEVELS[32] as char,
                Some(p) => LEVELS[(((p - lo) / (hi - lo)) * 63.0).round().clamp(0.0, 63.0) as usize] as char,
            })
            .collect()
    }
}

/// One row as the panel shows it.
#[derive(Clone, Debug)]
struct Row {
    market: String,
    last: f64,
    change_5m: Option<f64>,
    change_1h: Option<f64>,
    change_1d: Option<f64>,
    turnover: f64,
    /// In dollars.
    open_interest: Option<f64>,
    oi_change_1h: Option<f64>,
    funding: Option<f64>,
    line: String,
    /// What it follows where it is no coin, as the catalogue says: `stock`, `index`…
    class: Option<&'static str>,
}

fn pct(now: f64, then: Option<f64>) -> Option<f64> {
    then.filter(|t| *t > 0.0).map(|t| (now - t) / t * 100.0)
}

fn row(key: &str, m: &Market, now: i64, class: Option<&'static str>) -> Row {
    let (p5, _) = m.ago(now, 5);
    let (p60, oi60) = m.ago(now, 60);
    Row {
        market: key.to_string(),
        last: m.last,
        change_5m: pct(m.last, p5),
        change_1h: pct(m.last, p60),
        change_1d: m.change,
        turnover: m.turnover,
        open_interest: m.open_interest.map(|o| o * m.last),
        oi_change_1h: m.open_interest.and_then(|o| pct(o, oi60)),
        funding: m.funding,
        line: m.line(now),
        class,
    }
}

/// The busiest `TOP` coins' markets and `TOP_TRADFI` others read in the last few minutes, busiest first.
fn ranked(markets: &HashMap<String, Market>, now: i64, classes: &HashMap<String, &'static str>) -> Vec<Row> {
    let mut rows: Vec<Row> = markets.iter().filter(|(_, m)| now - m.seen < STALE_MS && m.last > 0.0).map(|(k, m)| row(k, m, now, classes.get(k).copied())).collect();
    rows.sort_unstable_by(|a, b| b.turnover.total_cmp(&a.turnover).then_with(|| a.market.cmp(&b.market)));
    let (mut coins, mut others) = (0, 0);
    rows.retain(|r| {
        let n = if r.class.is_none() { &mut coins } else { &mut others };
        *n += 1;
        *n <= if r.class.is_none() { TOP } else { TOP_TRADFI }
    });
    rows
}

#[derive(Default)]
struct Snapshot {
    at: i64,
    rows: Vec<Row>,
    /// The classes among the rows, for the panel's choice: only those it would find.
    classes: Vec<&'static str>,
}

/// What the lists read less often than the prices: funding periods, and the
/// lists of funding and open interest some exchanges keep apart.
#[derive(Default)]
struct Extras {
    binance_hours: HashMap<String, f64>,
    binance_funding: HashMap<String, f64>,
    okx_oi: HashMap<String, f64>,
    okx_funding: HashMap<String, f64>,
    bitget_hours: HashMap<String, f64>,
    /// When each was last read, in ms.
    read_at: HashMap<&'static str, i64>,
}

pub struct Screener {
    http: reqwest::Client,
    markets: Mutex<HashMap<String, Market>>,
    snapshot: RwLock<Arc<Snapshot>>,
    extras: Mutex<Extras>,
    viewed: AtomicI64,
    wake: tokio::sync::Notify,
    file: PathBuf,
    /// The last error of each list, said once rather than every read.
    errors: Mutex<HashMap<&'static str, String>>,
    /// The catalogue's classes of markets that are no coin.
    classes: RwLock<Arc<HashMap<String, &'static str>>>,
}

impl Screener {
    pub fn start(doh: &Arc<crate::dns::Doh>, data_dir: &std::path::Path, catalog: Arc<crate::catalog::Catalog>) -> anyhow::Result<Arc<Self>> {
        let http = reqwest::Client::builder().dns_resolver(doh.resolver()).user_agent(concat!("tradoor/", env!("CARGO_PKG_VERSION"))).timeout(Duration::from_secs(20)).build()?;
        let file = data_dir.join("screener.bin");
        let markets = std::fs::read(&file).ok().and_then(|b| load(&b)).unwrap_or_default();
        let s = Arc::new(Self {
            http,
            markets: Mutex::new(markets),
            snapshot: RwLock::new(Arc::new(Snapshot::default())),
            extras: Mutex::new(Extras::default()),
            viewed: AtomicI64::new(0),
            wake: tokio::sync::Notify::new(),
            file,
            errors: Mutex::new(HashMap::new()),
            classes: RwLock::new(Arc::new(HashMap::new())),
        });
        tokio::spawn(s.clone().poll());
        tokio::spawn(s.clone().binance_open_interest());
        tokio::spawn(s.clone().keep());
        tokio::spawn(s.clone().fill_lines());
        let classes = s.clone();
        tokio::spawn(async move {
            loop {
                let read = catalog.perp_classes().await;
                // None yet (the catalogue still on its way): asked again in a minute, not an hour.
                let wait = if read.is_empty() { Duration::from_secs(60) } else { CLASSES_EVERY };
                if !read.is_empty() {
                    *classes.classes.write().expect("classes") = Arc::new(read);
                }
                tokio::time::sleep(wait).await;
            }
        });
        Ok(s)
    }

    fn watched(&self) -> bool {
        now_ms() - self.viewed.load(Ordering::Relaxed) < VIEWED_MS
    }

    /// A request: reads go to the faster pace, at once if they were idle.
    fn view(&self) {
        let before = self.viewed.swap(now_ms(), Ordering::Relaxed);
        if now_ms() - before >= VIEWED_MS {
            self.wake.notify_one();
        }
    }

    fn said(&self, list: &'static str, result: Result<(), String>) {
        let mut errors = self.errors.lock().expect("errors");
        match result {
            Ok(()) => {
                if errors.remove(list).is_some() {
                    tracing::info!(list, "screener list read again");
                }
            }
            Err(e) => {
                if errors.get(list) != Some(&e) {
                    tracing::warn!(list, error = %e, "screener list not read");
                    errors.insert(list, e);
                }
            }
        }
    }

    async fn get(&self, url: &str) -> Result<String, String> {
        let resp = self.http.get(url).send_limited().await.map_err(|e| e.to_string())?;
        let status = resp.status();
        let body = resp.text().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("{status}: {}", body.chars().take(200).collect::<String>()));
        }
        Ok(body)
    }

    async fn hyperliquid(&self) -> Result<String, String> {
        self.post(lists::HYPERLIQUID_INFO, lists::HYPERLIQUID_BODY.to_string()).await
    }

    async fn post(&self, url: &str, body: String) -> Result<String, String> {
        let resp = self.http.post(url).header("content-type", "application/json").body(body).send_limited().await.map_err(|e| e.to_string())?;
        let status = resp.status();
        let body = resp.text().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("{status}: {}", body.chars().take(200).collect::<String>()));
        }
        Ok(body)
    }

    /// Whether `list`, read every `every` ms, is due; marked read if so.
    fn due(&self, list: &'static str, every: i64, now: i64) -> bool {
        let mut extras = self.extras.lock().expect("extras");
        let due = extras.read_at.get(list).is_none_or(|at| now - at >= every);
        if due {
            extras.read_at.insert(list, now);
        }
        due
    }

    /// The lists read less often, each when its time comes.
    async fn read_extras(&self, now: i64) {
        if self.due("binance funding info", 3_600_000, now) {
            let r = self.get(lists::BINANCE_FUNDING_INFO).await.and_then(|b| lists::binance_funding_hours(&b).map_err(|e| e.to_string()));
            self.said("binance funding info", r.map(|h| self.extras.lock().expect("extras").binance_hours = h));
        }
        if self.due("bitget funding", 3_600_000, now) {
            let r = self.get(lists::BITGET_FUNDING).await.and_then(|b| lists::bitget_funding_hours(&b).map_err(|e| e.to_string()));
            self.said("bitget funding", r.map(|h| self.extras.lock().expect("extras").bitget_hours = h));
        }
        if self.due("binance funding", 60_000, now) {
            let r = self.get(lists::BINANCE_PREMIUM).await.and_then(|b| {
                let hours = self.extras.lock().expect("extras").binance_hours.clone();
                lists::binance_funding(&b, &hours).map_err(|e| e.to_string())
            });
            self.said("binance funding", r.map(|f| self.extras.lock().expect("extras").binance_funding = f));
        }
        if self.due("okx open interest", 60_000, now) {
            let r = self.get(lists::OKX_OPEN_INTEREST).await.and_then(|b| lists::okx_open_interest(&b).map_err(|e| e.to_string()));
            self.said("okx open interest", r.map(|o| self.extras.lock().expect("extras").okx_oi = o));
        }
        if self.due("okx funding", 5 * 60_000, now) {
            let r = self.get(lists::OKX_FUNDING).await.and_then(|b| lists::okx_funding(&b).map_err(|e| e.to_string()));
            self.said("okx funding", r.map(|f| self.extras.lock().expect("extras").okx_funding = f));
        }
    }

    /// Every exchange's prices, then the rows rebuilt.
    async fn read_lists(&self) {
        let now = now_ms();
        self.read_extras(now).await;
        let (binance, bybit, okx, bitget, hyperliquid) = tokio::join!(self.get(lists::BINANCE_TICKERS), self.get(lists::BYBIT_TICKERS), self.get(lists::OKX_TICKERS), self.get(lists::BITGET_TICKERS), self.hyperliquid());
        let now = now_ms();
        let parse = |body: Result<String, String>, f: &dyn Fn(&str) -> Result<Vec<Stat>, tradoor_venues::VenueError>| body.and_then(|b| f(&b).map_err(|e| e.to_string()));
        let bitget_hours = self.extras.lock().expect("extras").bitget_hours.clone();
        let results: [(&'static str, Result<Vec<Stat>, String>); 5] = [
            (BINANCE, parse(binance, &|b| lists::binance_tickers(b, now))),
            (BYBIT, parse(bybit, &lists::bybit_tickers)),
            (OKX, parse(okx, &lists::okx_tickers)),
            (BITGET, parse(bitget, &|b| lists::bitget_tickers(b, &bitget_hours))),
            (HYPERLIQUID, parse(hyperliquid, &lists::hyperliquid)),
        ];
        let mut read: Vec<(&'static str, Vec<Stat>)> = Vec::new();
        for (venue, r) in results {
            match r {
                Ok(mut list) => {
                    // Funding and open interest from the lists some exchanges keep apart.
                    let extras = self.extras.lock().expect("extras");
                    for s in &mut list {
                        if venue == BINANCE {
                            s.funding = extras.binance_funding.get(&s.symbol).copied();
                        } else if venue == OKX {
                            s.open_interest = extras.okx_oi.get(&s.symbol).copied();
                            s.funding = extras.okx_funding.get(&s.symbol).copied();
                        }
                    }
                    drop(extras);
                    self.said(venue, Ok(()));
                    read.push((venue, list));
                }
                Err(e) => self.said(venue, Err(e)),
            }
        }
        let rows = {
            let mut markets = self.markets.lock().expect("markets");
            for (venue, list) in &read {
                for s in list {
                    markets.entry(format!("{venue}:{}", s.symbol)).or_insert_with(Market::new).read(s, now);
                }
            }
            markets.retain(|_, m| now - m.seen < FORGET_MS);
            let classes = self.classes.read().expect("classes").clone();
            ranked(&markets, now, &classes)
        };
        let mut classes: Vec<&'static str> = rows.iter().filter_map(|r| r.class).collect();
        classes.sort_unstable();
        classes.dedup();
        *self.snapshot.write().expect("snapshot") = Arc::new(Snapshot { at: now, rows, classes });
    }

    async fn poll(self: Arc<Self>) {
        loop {
            let started = tokio::time::Instant::now();
            self.read_lists().await;
            let pace = if self.watched() { WATCHED } else { IDLE };
            tokio::select! {
                _ = tokio::time::sleep_until(started + pace) => {}
                // Someone opened the panel: the next read as soon as the faster pace allows.
                _ = self.wake.notified() => tokio::time::sleep_until(started + WATCHED).await,
            }
        }
    }

    /// Binance's open interest, a market at a time, busiest first, round and round.
    async fn binance_open_interest(self: Arc<Self>) {
        let mut queue: Vec<String> = Vec::new();
        loop {
            tokio::time::sleep(if self.watched() { OI_WATCHED } else { OI_IDLE }).await;
            if queue.is_empty() {
                let markets = self.markets.lock().expect("markets");
                let mut list: Vec<(&String, f64)> = markets.iter().filter(|(k, m)| k.starts_with("binance-perp:") && now_ms() - m.seen < STALE_MS).map(|(k, m)| (k, m.turnover)).collect();
                list.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));
                queue = list.into_iter().map(|(k, _)| k["binance-perp:".len()..].to_string()).collect();
                if queue.is_empty() {
                    continue;
                }
            }
            let symbol = queue.pop().expect("not empty");
            let r = self.get(&lists::binance_open_interest_url(&symbol)).await.and_then(|b| lists::binance_open_interest(&b).map_err(|e| e.to_string()));
            match r {
                Ok(oi) => {
                    if let Some(m) = self.markets.lock().expect("markets").get_mut(&format!("binance-perp:{symbol}")) {
                        m.open_interest = Some(oi);
                    }
                    self.said("binance open interest", Ok(()));
                }
                Err(e) => self.said("binance open interest", Err(e)),
            }
        }
    }

    /// Markets in the list without a day's line, filled from their exchange's
    /// half-hour candles: each exchange apart, a request at a time.
    async fn fill_lines(self: Arc<Self>) {
        loop {
            tokio::time::sleep(LINE_CHECK).await;
            let now = now_ms();
            let snapshot = self.snapshot.read().expect("snapshot").clone();
            let mut by_venue: HashMap<String, Vec<(String, Option<String>)>> = HashMap::new();
            {
                let mut markets = self.markets.lock().expect("markets");
                for r in &snapshot.rows {
                    let Some(m) = markets.get_mut(&r.market) else { continue };
                    if m.halves(now) >= LINE_FULL || now - m.line_tried < LINE_RETRY_MS {
                        continue;
                    }
                    m.line_tried = now;
                    let Some((venue, symbol)) = r.market.split_once(':') else { continue };
                    by_venue.entry(venue.to_string()).or_default().push((symbol.to_string(), m.native.clone()));
                }
            }
            let mut tasks = tokio::task::JoinSet::new();
            for (venue, list) in by_venue {
                let s = self.clone();
                tasks.spawn(async move {
                    for (k, (symbol, native)) in list.iter().enumerate() {
                        let now = now_ms();
                        let Some((url, body)) = lists::line_request(&venue, symbol, native.as_deref(), now) else { continue };
                        let answer = match body {
                            Some(body) => s.post(&url, body).await,
                            None => s.get(&url).await,
                        };
                        match answer.and_then(|b| lists::line_closes(&venue, &b).map_err(|e| e.to_string())) {
                            Ok(closes) => {
                                if let Some(m) = s.markets.lock().expect("markets").get_mut(&format!("{venue}:{symbol}")) {
                                    m.fill(&closes, now);
                                }
                                s.said("candles", Ok(()));
                            }
                            Err(e) => {
                                // Held back by the budget, or a failure: this one and the rest of
                                // the exchange's list wait for the next look, a minute on.
                                s.said("candles", Err(format!("{venue} {symbol}: {e}")));
                                let mut markets = s.markets.lock().expect("markets");
                                for (symbol, _) in &list[k..] {
                                    if let Some(m) = markets.get_mut(&format!("{venue}:{symbol}")) {
                                        m.line_tried = 0;
                                    }
                                }
                                break;
                            }
                        }
                    }
                });
            }
            while tasks.join_next().await.is_some() {}
        }
    }

    /// The history written to disk every few minutes.
    async fn keep(self: Arc<Self>) {
        loop {
            tokio::time::sleep(SAVE_EVERY).await;
            let bytes = save(&self.markets.lock().expect("markets"));
            let file = self.file.clone();
            let r = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
                let tmp = file.with_extension("bin.tmp");
                std::fs::write(&tmp, &bytes)?;
                std::fs::rename(&tmp, &file)
            })
            .await;
            if let Ok(Err(e)) = r {
                tracing::warn!(error = %e, "screener history not written");
            }
        }
    }
}

// ---------------------------------------------------------------- on disk

const MAGIC: &[u8; 5] = b"TSCR1";

fn save(markets: &HashMap<String, Market>) -> Vec<u8> {
    let mut out = Vec::with_capacity(markets.len() * 1200 + 9);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(markets.len() as u32).to_le_bytes());
    for (key, m) in markets {
        out.extend_from_slice(&(key.len() as u16).to_le_bytes());
        out.extend_from_slice(key.as_bytes());
        out.extend_from_slice(&m.seen.to_le_bytes());
        out.extend_from_slice(&m.last.to_le_bytes());
        out.extend_from_slice(&m.turnover.to_le_bytes());
        m.minute_at.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        m.minute_price.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        m.minute_oi.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        m.half_at.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        m.half_price.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
    }
    out
}

fn load(bytes: &[u8]) -> Option<HashMap<String, Market>> {
    let mut at = 0;
    let mut take = |n: usize| -> Option<&[u8]> {
        let part = bytes.get(at..at + n)?;
        at += n;
        Some(part)
    };
    if take(MAGIC.len())? != MAGIC {
        return None;
    }
    let count = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
    let mut markets = HashMap::with_capacity(count.min(10_000));
    for _ in 0..count {
        let len = u16::from_le_bytes(take(2)?.try_into().ok()?) as usize;
        let key = String::from_utf8(take(len)?.to_vec()).ok()?;
        let mut m = Market::new();
        m.seen = i64::from_le_bytes(take(8)?.try_into().ok()?);
        m.last = f64::from_le_bytes(take(8)?.try_into().ok()?);
        m.turnover = f64::from_le_bytes(take(8)?.try_into().ok()?);
        for v in &mut m.minute_at {
            *v = u32::from_le_bytes(take(4)?.try_into().ok()?);
        }
        for v in &mut m.minute_price {
            *v = f32::from_le_bytes(take(4)?.try_into().ok()?);
        }
        for v in &mut m.minute_oi {
            *v = f32::from_le_bytes(take(4)?.try_into().ok()?);
        }
        for v in &mut m.half_at {
            *v = u32::from_le_bytes(take(4)?.try_into().ok()?);
        }
        for v in &mut m.half_price {
            *v = f32::from_le_bytes(take(4)?.try_into().ok()?);
        }
        markets.insert(key, m);
    }
    Some(markets)
}

// ---------------------------------------------------------------- the API

#[derive(Deserialize)]
pub struct Params {
    /// `vol`, `sym`, `last`, `c5`, `c60`, `c24`, `oi`, `oic`, `fund`.
    sort: Option<String>,
    /// `1` ascending, else descending.
    asc: Option<u8>,
    /// `1`: by size whichever its sign, as "the biggest moves".
    abs: Option<u8>,
    /// Exchanges left out, by venue id, comma separated.
    off: Option<String>,
    /// Part of the symbol.
    q: Option<String>,
    /// `crypto` for the coins, or a class: `stock`, `index`…; none for all.
    cat: Option<String>,
    from: Option<usize>,
    n: Option<usize>,
}

fn key(r: &Row, sort: &str) -> Option<f64> {
    match sort {
        "last" => Some(r.last),
        "c5" => r.change_5m,
        "c60" => r.change_1h,
        "c24" => r.change_1d,
        "oi" => r.open_interest,
        "oic" => r.oi_change_1h,
        "fund" => r.funding,
        _ => Some(r.turnover),
    }
}

/// The window asked for: filtered, sorted (markets without the number last,
/// either way), then `from..from + n`.
fn window<'a>(rows: &'a [Row], p: &Params) -> (usize, Vec<&'a Row>) {
    let off: Vec<&str> = p.off.as_deref().unwrap_or("").split(',').filter(|v| !v.is_empty()).collect();
    let q: String = p.q.as_deref().unwrap_or("").chars().filter(char::is_ascii_alphanumeric).take(20).collect::<String>().to_ascii_uppercase();
    let mut list: Vec<&Row> = rows
        .iter()
        .filter(|r| !off.iter().any(|v| r.market.split(':').next() == Some(*v)))
        .filter(|r| q.is_empty() || r.market.split(':').nth(1).is_some_and(|s| s.contains(&q)))
        .filter(|r| match p.cat.as_deref() {
            None | Some("") | Some("all") => true,
            Some("crypto") => r.class.is_none(),
            Some(c) => r.class == Some(c),
        })
        .collect();
    let sort = p.sort.as_deref().unwrap_or("vol");
    let asc = p.asc == Some(1);
    let abs = p.abs == Some(1);
    if sort == "sym" {
        list.sort_by(|a, b| {
            let o = a.market.split(':').nth(1).cmp(&b.market.split(':').nth(1)).then_with(|| a.market.cmp(&b.market));
            if asc { o } else { o.reverse() }
        });
    } else {
        // The stable sort keeps the busiest first among equals.
        list.sort_by(|a, b| match (key(a, sort).map(|v| if abs { v.abs() } else { v }), key(b, sort).map(|v| if abs { v.abs() } else { v })) {
            (Some(x), Some(y)) => {
                if asc {
                    x.total_cmp(&y)
                } else {
                    y.total_cmp(&x)
                }
            }
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        });
    }
    let total = list.len();
    let from = p.from.unwrap_or(0).min(total);
    let n = p.n.unwrap_or(50).clamp(1, PAGE_MAX);
    (total, list.into_iter().skip(from).take(n).collect())
}

/// Rounded to what is shown: two decimals of a percent, four of funding, whole
/// dollars (written without a `.0`).
fn round(v: Option<f64>, places: i32) -> Value {
    v.filter(|v| v.is_finite()).map_or(Value::Null, |v| {
        if places == 0 {
            return json!(v.round() as i64);
        }
        let f = 10f64.powi(places);
        // `+ 0.0` makes a rounded -0 a plain 0.
        json!((v * f).round() / f + 0.0)
    })
}

/// `GET /api/screener?sort=&asc=&abs=&off=&q=&from=&n=`: a window of the busiest
/// perpetuals, each `[market, last, chg 5m, chg 1h, chg 24h, turnover, OI $, OI chg 1h, funding 8h, line]`.
pub async fn rows(State(state): State<AppState>, Query(p): Query<Params>) -> Response {
    let s = &state.screener;
    s.view();
    let snapshot = s.snapshot.read().expect("snapshot").clone();
    let (total, list) = window(&snapshot.rows, &p);
    let rows: Vec<Value> = list
        .iter()
        .map(|r| {
            json!([
                r.market,
                r.last,
                round(r.change_5m, 2),
                round(r.change_1h, 2),
                round(r.change_1d, 2),
                round(Some(r.turnover), 0),
                round(r.open_interest, 0),
                round(r.oi_change_1h, 2),
                round(r.funding, 4),
                r.line
            ])
        })
        .collect();
    ([(header::CACHE_CONTROL, "public, max-age=10")], Json(json!({ "at": snapshot.at, "total": total, "rows": rows, "classes": snapshot.classes }))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_797_750_000_000;

    fn stat(symbol: &str, last: f64, turnover: f64) -> Stat {
        Stat { symbol: symbol.into(), last, change_pct: Some(1.0), turnover: Some(turnover), open_interest: Some(10.0), funding: Some(0.01), native: None }
    }

    #[test]
    fn candles_fill_the_line_where_nothing_was_recorded() {
        let mut m = Market::new();
        m.read(&stat("X", 50.0, 1.0), T);
        assert_eq!(m.halves(T), 1);
        let half = T / HALF_MS * HALF_MS;
        // A day of candles, the one now running among them, and one too old.
        let closes: Vec<(i64, f64)> = (0..=48).map(|k| (half - k * HALF_MS, 10.0 + k as f64)).collect();
        m.fill(&closes, T);
        assert_eq!(m.halves(T), HALVES, "a full day");
        assert_eq!(m.line(T).len(), HALVES);
        assert!(!m.line(T).contains('.'));
        assert_eq!(m.half_price[(T / HALF_MS) as usize % HALVES], 50.0, "the half-hour now running keeps its live price");
    }

    #[test]
    fn changes_are_against_the_market_s_own_minutes() {
        let mut m = Market::new();
        m.read(&stat("BTCUSDT", 100.0, 1.0), T - 60 * MINUTE_MS);
        m.read(&stat("BTCUSDT", 104.0, 1.0), T - 5 * MINUTE_MS);
        let mut s = stat("BTCUSDT", 110.0, 1.0);
        s.open_interest = Some(12.0);
        m.read(&s, T);
        let r = row("binance-perp:BTCUSDT", &m, T, None);
        assert!((r.change_5m.unwrap() - 5.769_230_769).abs() < 1e-6);
        assert!((r.change_1h.unwrap() - 10.0).abs() < 1e-9);
        assert!((r.oi_change_1h.unwrap() - 20.0).abs() < 1e-9, "open interest against its own hour ago");
        assert_eq!(r.open_interest, Some(1320.0), "in dollars at the last price");
    }

    #[test]
    fn a_minute_either_side_counts_but_no_further() {
        let mut m = Market::new();
        m.read(&stat("X", 100.0, 1.0), T - 6 * MINUTE_MS);
        m.read(&stat("X", 101.0, 1.0), T);
        assert!(row("k", &m, T, None).change_5m.is_some());
        let mut m = Market::new();
        m.read(&stat("X", 100.0, 1.0), T - 8 * MINUTE_MS);
        m.read(&stat("X", 101.0, 1.0), T);
        assert_eq!(row("k", &m, T, None).change_5m, None, "nothing near five minutes ago");
        assert_eq!(row("k", &m, T, None).change_1h, None, "and nothing an hour ago yet");
    }

    #[test]
    fn the_line_spans_its_low_to_high_with_gaps_as_dots() {
        let mut m = Market::new();
        m.read(&stat("X", 10.0, 1.0), T - 2 * HALF_MS);
        m.read(&stat("X", 20.0, 1.0), T);
        let line = m.line(T);
        assert_eq!(line.len(), HALVES);
        assert!(line.ends_with("A._"), "{line}");
        assert!(line[..HALVES - 3].chars().all(|c| c == '.'));
    }

    #[test]
    fn the_top_is_the_busiest_and_stale_markets_are_left_out() {
        let mut markets = HashMap::new();
        for (k, turnover, seen) in [("a:A", 5.0, T), ("b:B", 9.0, T), ("c:C", 7.0, T - STALE_MS - 1)] {
            let mut m = Market::new();
            m.read(&stat("A", 1.0, turnover), seen);
            markets.insert(k.to_string(), m);
        }
        let rows = ranked(&markets, T, &HashMap::from([("bitget-perp:TSLAUSDT".to_string(), "stock")]));
        assert_eq!(rows.iter().map(|r| r.market.as_str()).collect::<Vec<_>>(), ["b:B", "a:A"]);
    }

    fn rows() -> Vec<Row> {
        let r = |market: &str, turnover: f64, c60: Option<f64>| Row { market: market.into(), last: 1.0, change_5m: None, change_1h: c60, change_1d: None, turnover, open_interest: None, oi_change_1h: None, funding: None, line: String::new(), class: None };
        let mut tsla = r("bitget-perp:TSLAUSDT", 5.0, None);
        tsla.class = Some("stock");
        vec![r("binance-perp:BTCUSDT", 9.0, Some(-3.0)), r("okx-perp:BTCUSDT", 8.0, Some(1.0)), r("bybit-perp:ETHUSDT", 7.0, None), r("binance-perp:ETHUSDT", 6.0, Some(2.0)), tsla]
    }

    fn params(q: &str) -> Params {
        serde_json::from_value(serde_json::Value::Object(q.split('&').filter(|s| !s.is_empty()).map(|kv| kv.split_once('=').unwrap()).map(|(k, v)| (k.to_string(), v.parse::<u64>().map_or(json!(v), |n| json!(n)))).collect())).unwrap()
    }

    #[test]
    fn a_window_sorted_filtered_and_paged() {
        let rows = rows();
        let markets = |p: &str| window(&rows, &params(p)).1.iter().map(|r| r.market.as_str()).collect::<Vec<_>>();
        assert_eq!(markets("cat=crypto&sort=c60"), ["binance-perp:ETHUSDT", "okx-perp:BTCUSDT", "binance-perp:BTCUSDT", "bybit-perp:ETHUSDT"], "no number goes last");
        assert_eq!(markets("cat=crypto&sort=c60&asc=1"), ["binance-perp:BTCUSDT", "okx-perp:BTCUSDT", "binance-perp:ETHUSDT", "bybit-perp:ETHUSDT"], "either way");
        assert_eq!(markets("sort=c60&abs=1")[0], "binance-perp:BTCUSDT", "the biggest move, down or up");
        assert_eq!(markets("off=binance-perp,okx-perp"), ["bybit-perp:ETHUSDT", "bitget-perp:TSLAUSDT"]);
        assert_eq!(markets("cat=stock"), ["bitget-perp:TSLAUSDT"], "a class alone");
        assert_eq!(markets("cat=crypto").len(), 4, "the coins alone");
        assert_eq!(markets("cat=index"), Vec::<&str>::new());
        assert_eq!(markets("q=eth"), ["bybit-perp:ETHUSDT", "binance-perp:ETHUSDT"]);
        assert_eq!(markets("from=1&n=2"), ["okx-perp:BTCUSDT", "bybit-perp:ETHUSDT"]);
        assert_eq!(window(&rows, &params("from=99")).0, 5, "the total is the filtered count");
        assert!(window(&rows, &params("from=99")).1.is_empty());
    }

    #[test]
    fn numbers_go_out_rounded_and_short() {
        assert_eq!(round(Some(6_302_494_029.4), 0).to_string(), "6302494029", "whole dollars, no .0");
        assert_eq!(round(Some(-0.001), 2).to_string(), "0.0", "no minus on a zero");
        assert_eq!(round(Some(1.23456), 4).to_string(), "1.2346");
        assert_eq!(round(Some(f64::NAN), 2), Value::Null);
        assert_eq!(round(None, 2), Value::Null);
    }

    #[test]
    fn the_history_comes_back_from_disk() {
        let mut markets = HashMap::new();
        let mut m = Market::new();
        m.read(&stat("X", 100.0, 1.0), T - 60 * MINUTE_MS);
        m.read(&stat("X", 110.0, 3.0), T);
        markets.insert("bybit-perp:XUSDT".to_string(), m);
        let back = load(&save(&markets)).unwrap();
        let m = &back["bybit-perp:XUSDT"];
        assert_eq!((m.seen, m.last, m.turnover), (T, 110.0, 3.0));
        assert_eq!(m.ago(T, 60).0, Some(100.0));
        assert!(load(b"TSCR1\x05\x00\x00\x00").is_none(), "a short file is no history");
        assert!(load(b"other").is_none());
    }
}
