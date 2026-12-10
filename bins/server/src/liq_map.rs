//! The liquidation map: where the positions opened over a window would be
//! liquidated, exchange by exchange, as a ladder of prices.
//!
//! No exchange publishes where its open positions sit, so this is a model built
//! from what is measured. Every rise in an exchange's open interest is that many
//! new contracts, each with a long and a short behind it, opened over those
//! minutes at their volume-weighted prices. Each side is spread over a mix of
//! leverages, and each part sits where its margin runs out:
//! `entry × (1 − 1/L + mmr)` for a long, `entry × (1 + 1/L − mmr)` for a short.
//! A level leaves the map when a later minute trades through it — liquidated —
//! and a fall in open interest beyond what the map liquidated closes that much
//! of all positions alike, so the map loses its share of it: a fall of a tenth
//! of the open interest takes a tenth of every level. What is left is the map.
//!
//! Open interest is the server's own record (`open_interest`): a minute apart
//! for a week, five minutes for the month. Prices are Binance's perpetual
//! minutes, the deepest market: from the candle files the recorder keeps where
//! there are some, and from Binance for the rest, then topped up a page at a
//! time. Binance's weight limit is shared with everything else this server
//! asks of it, so when it refuses, the map is drawn on the minutes it has and
//! Binance is left alone for a minute. Positions opened
//! before the window are not on it: nothing says where they were opened.

use tradoor_limits::Limited;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use tradoor_core::Interval;
use tradoor_store::DataDir;
use tradoor_venues::{MarketRef, Venue};

use crate::api::{ApiError, ApiResult, AppState};
use crate::liquidations::now_ms;
use crate::open_interest::{Coin, OiVenue};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
/// The windows a map is drawn over, by name.
pub const WINDOWS: [(&str, i64); 6] = [("12h", 12 * HOUR), ("1d", DAY), ("3d", 3 * DAY), ("7d", 7 * DAY), ("14d", 14 * DAY), ("30d", 30 * DAY)];
/// Prices are kept as far back as the longest window, and a little more.
const KEEP_MS: i64 = 31 * DAY;
/// A map is worked out again after this long.
const FRESH_MS: i64 = 60_000;
/// Maps kept worked out, across coins, windows and leverage choices.
const MAX_MAPS: usize = 24;
/// A coin's prices are let go after this long without a request.
const IDLE_MS: i64 = 2 * HOUR;
/// A gap in an exchange's record longer than this says nothing about who opened what.
const MAX_GAP_MS: i64 = 6 * HOUR;
/// The most rows of price one map is worked out on.
const MAX_ROWS: usize = 40_000;
/// Binance answers at most this many minutes a page.
const PAGE: i64 = 1500;
/// Between pages of a long read, to stay well inside Binance's weight a minute.
const PAGE_GAP: Duration = Duration::from_millis(300);
/// How long Binance is left alone after it refuses.
const BACK_OFF_MS: i64 = 60_000;

/// The leverages assumed and the share of new positions each takes: most open
/// at 10× to 25×, fewer at the ends. A model's guess, the same on every exchange.
pub const TIERS: [(f64, f64); 6] = [(5.0, 0.10), (10.0, 0.25), (20.0, 0.25), (25.0, 0.15), (50.0, 0.15), (100.0, 0.10)];

/// The highest leverage an exchange gives the coin, and its lowest maintenance
/// margin rate: the first tier, where most positions are.
pub fn margins(coin: &str) -> (f64, f64) {
    match coin {
        "BTC" => (125.0, 0.004),
        "ETH" => (100.0, 0.005),
        "SOL" | "XRP" | "DOGE" | "BNB" => (75.0, 0.005),
        _ => (50.0, 0.01),
    }
}

/// One minute of price.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Minute {
    pub t: i64,
    pub high: f64,
    pub low: f64,
    /// Volume-weighted, where new positions are taken to have opened.
    pub vwap: f64,
    pub volume: f64,
}

/// Rows of price, `step` apart from `low`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub low: f64,
    pub step: f64,
    pub n: usize,
}

impl Grid {
    /// Rows about a twentieth of a percent of `price` apart, a round step,
    /// covering what the window's prices could liquidate at the lowest leverage.
    pub fn around(price: f64, min_low: f64, max_high: f64) -> Option<Self> {
        if !(price > 0.0 && min_low > 0.0 && max_high >= min_low) {
            return None;
        }
        let (from, to) = (min_low * 0.75, max_high * 1.25);
        let mut step = nice(price * 0.0005);
        if (to - from) / step > MAX_ROWS as f64 {
            step = nice((to - from) / MAX_ROWS as f64);
        }
        let low = (from / step).floor() * step;
        let n = (((to - low) / step).ceil() as usize).clamp(1, MAX_ROWS);
        Some(Self { low, step, n })
    }

    pub fn row(&self, price: f64) -> usize {
        (((price - self.low) / self.step).floor().max(0.0) as usize).min(self.n - 1)
    }

    pub fn mid(&self, row: usize) -> f64 {
        self.low + self.step * (row as f64 + 0.5)
    }
}

/// The step at or above `x` that reads round: 1, 2, 2.5 or 5 times a power of ten.
pub fn nice(x: f64) -> f64 {
    let p = 10f64.powf(x.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * p).find(|s| *s >= x * 0.999_999).unwrap_or(10.0 * p)
}

/// One side's positions by the row they are liquidated at. Amounts are kept
/// over a running scale, so closing a share of every row is one multiplication.
struct Side {
    stored: Vec<f64>,
    scale: f64,
    total: f64,
    /// Rows outside `lo..=hi` are empty.
    lo: usize,
    hi: usize,
}

impl Side {
    fn new(n: usize) -> Self {
        Self { stored: vec![0.0; n], scale: 1.0, total: 0.0, lo: usize::MAX, hi: 0 }
    }

    fn empty(&self) -> bool {
        self.lo > self.hi
    }

    fn add(&mut self, row: usize, amount: f64) {
        self.stored[row] += amount / self.scale;
        self.total += amount;
        self.lo = self.lo.min(row);
        self.hi = self.hi.max(row);
    }

    /// Empties `from..=to`, and says how much was there.
    fn clear(&mut self, from: usize, to: usize) -> f64 {
        if self.empty() {
            return 0.0;
        }
        let (from, to) = (from.max(self.lo), to.min(self.hi));
        let mut gone = 0.0;
        for v in self.stored.iter_mut().take(to.saturating_add(1)).skip(from) {
            gone += *v;
            *v = 0.0;
        }
        let gone = gone * self.scale;
        self.total = (self.total - gone).max(0.0);
        gone
    }

    /// Closes `amount` of the side, from every row alike.
    fn close(&mut self, amount: f64) {
        if self.total <= 0.0 || amount <= 0.0 {
            return;
        }
        let keep = (1.0 - amount / self.total).max(0.0);
        if keep == 0.0 {
            self.stored.iter_mut().for_each(|v| *v = 0.0);
            (self.scale, self.total, self.lo, self.hi) = (1.0, 0.0, usize::MAX, 0);
            return;
        }
        self.scale *= keep;
        self.total *= keep;
        if self.scale < 1e-9 {
            let s = self.scale;
            self.stored.iter_mut().for_each(|v| *v *= s);
            self.scale = 1.0;
        }
    }

    fn amounts(&self) -> Vec<f64> {
        self.stored.iter().map(|v| v * self.scale).collect()
    }
}

/// What one exchange's open interest left on the map: coins to be liquidated
/// at each row, longs and shorts.
///
/// `inverse` for contracts a dollar amount each, which the record keeps in
/// coins at the price of the moment: their coins move with the price while no
/// one trades, so what changed is read in dollars and turned back into coins.
pub fn run(minutes: &[Minute], oi: &[(i64, f64)], grid: &Grid, tiers: &[(f64, f64)], mmr: f64, inverse: bool) -> (Vec<f64>, Vec<f64>) {
    let (mut longs, mut shorts) = (Side::new(grid.n), Side::new(grid.n));
    let levels: Vec<(f64, f64, f64)> = tiers.iter().map(|&(lev, share)| (1.0 - 1.0 / lev + mmr, 1.0 + 1.0 / lev - mmr, share)).collect();
    for pair in oi.windows(2) {
        let ((t0, oi0), (t1, oi1)) = (pair[0], pair[1]);
        // The minutes between the two readings: what was done after the first and by the second.
        let from = minutes.partition_point(|m| m.t <= t0);
        let to = minutes.partition_point(|m| m.t <= t1);
        let span = &minutes[from..to];
        let delta = match (t1 - t0 > MAX_GAP_MS, inverse.then(|| (price_at(minutes, t0), price_at(minutes, t1)))) {
            (true, _) => 0.0,
            (false, Some((Some(p0), Some(p1)))) => (oi1 * p1 - oi0 * p0) / p1,
            (false, Some(_)) => 0.0,
            (false, None) => oi1 - oi0,
        };
        let volume: f64 = span.iter().map(|m| m.volume).sum();
        let mut forced = 0.0;
        for m in span {
            // A minute's low reaches every long at or above it, its high every short at or below.
            forced += longs.clear(grid.row(m.low), grid.n - 1);
            forced += shorts.clear(0, grid.row(m.high));
            if delta > 0.0 {
                let opened = if volume > 0.0 { delta * m.volume / volume } else { delta / span.len() as f64 };
                for &(long_at, short_at, share) in &levels {
                    longs.add(grid.row(m.vwap * long_at), opened * share);
                    shorts.add(grid.row(m.vwap * short_at), opened * share);
                }
            }
        }
        // Each contract closed takes a long and a short with it, from all the
        // open interest alike — most of it opened before the window and is not
        // on the map. What the map liquidated already left open interest by itself.
        if delta < 0.0 && oi0 > 0.0 {
            let closed = (-delta - forced).max(0.0);
            for side in [&mut longs, &mut shorts] {
                side.close(closed * (side.total / oi0).min(1.0));
            }
        }
    }
    (longs.amounts(), shorts.amounts())
}

/// The price of the minute `t` falls in, or of the last before it.
fn price_at(minutes: &[Minute], t: i64) -> Option<f64> {
    let at = minutes.partition_point(|m| m.t <= t);
    minutes.get(at.checked_sub(1)?).map(|m| m.vwap)
}

/// Whether the exchange's contract is a dollar amount, margined in the coin.
pub fn is_inverse(venue: OiVenue) -> bool {
    matches!(venue, OiVenue::Deribit | OiVenue::BinanceUsd | OiVenue::BybitUsd | OiVenue::OkxUsd | OiVenue::HtxUsd)
}

// ---------------------------------------------------------------- the service

#[derive(Default)]
struct Prices {
    minutes: Vec<Minute>,
    used: i64,
    /// Binance is not asked again before this.
    quiet_until: i64,
}

struct Map {
    at: i64,
    price: f64,
    grid: Grid,
    /// Per exchange: its first reading in the window, and its longs and shorts in dollars.
    venues: Vec<(OiVenue, Option<i64>, Vec<f64>, Vec<f64>)>,
}

pub struct LiqMap {
    http: reqwest::Client,
    data: DataDir,
    prices: Mutex<HashMap<String, Arc<tokio::sync::Mutex<Prices>>>>,
    maps: Mutex<HashMap<(String, i64, u32), Arc<Map>>>,
    /// One map is worked out at a time: a second asker of the same one waits and takes it.
    working: tokio::sync::Mutex<()>,
}

impl LiqMap {
    pub fn new(doh: &Arc<crate::dns::Doh>, data: DataDir) -> anyhow::Result<Arc<Self>> {
        let http = reqwest::Client::builder().dns_resolver(doh.resolver()).user_agent(concat!("tradoor/", env!("CARGO_PKG_VERSION"))).timeout(Duration::from_secs(20)).build()?;
        let map = Arc::new(Self { http, data, prices: Mutex::new(HashMap::new()), maps: Mutex::new(HashMap::new()), working: tokio::sync::Mutex::new(()) });
        // BTC and ETH are asked for most: their month of prices is read before anyone waits on it.
        for coin in ["BTC", "ETH"] {
            let map = map.clone();
            tokio::spawn(async move {
                if let Err(e) = map.minutes(coin, now_ms() - 30 * DAY).await {
                    tracing::warn!(coin, error = %e, "reading the liquidation map's prices");
                }
            });
        }
        Ok(map)
    }

    /// The coin's minutes from `from` on, topped up first: from the recorder's
    /// files when nothing is held yet, then from Binance. A refusal from
    /// Binance leaves the minutes held as they are, and an error only when
    /// there are none.
    async fn minutes(&self, coin: &str, from: i64) -> anyhow::Result<Vec<Minute>> {
        let slot = {
            let mut all = self.prices.lock().map_err(|_| anyhow::anyhow!("poisoned"))?;
            let now = now_ms();
            all.retain(|c, p| c == coin || p.try_lock().map_or(true, |p| now - p.used < IDLE_MS));
            all.entry(coin.to_string()).or_default().clone()
        };
        let mut prices = slot.lock().await;
        let now = now_ms();
        prices.used = now;
        let start = from.min(now - KEEP_MS);
        if prices.minutes.first().is_none_or(|m| m.t > from + MINUTE) {
            // Nothing held yet, or not as far back as asked: the files first.
            let market = MarketRef::new(Venue::BinancePerp, &format!("{coin}USDT"));
            let stored = market.map(|m| stored_minutes(&self.data, &m, start, now)).unwrap_or_default();
            if stored.len() > prices.minutes.len() || prices.minutes.is_empty() {
                prices.minutes = stored;
            }
            if prices.minutes.first().is_none_or(|m| m.t > from + MINUTE) {
                prices.minutes.clear();
            }
        }
        // The newest minute is still filling: read again from it.
        let mut next = prices.minutes.last().map_or(start, |m| m.t);
        let mut pages = 0;
        while next < now - MINUTE / 2 && now >= prices.quiet_until {
            if pages > 0 {
                tokio::time::sleep(PAGE_GAP).await;
            }
            pages += 1;
            let page = match self.page(coin, next).await {
                Ok(page) => page,
                Err(e) if !prices.minutes.is_empty() => {
                    tracing::warn!(coin, error = %e, "liquidation map prices: drawing on the minutes held");
                    prices.quiet_until = now_ms() + BACK_OFF_MS;
                    break;
                }
                Err(e) => {
                    prices.quiet_until = now_ms() + BACK_OFF_MS;
                    return Err(e);
                }
            };
            let Some(last) = page.last().map(|m| m.t) else { break };
            let keep = prices.minutes.partition_point(|m| m.t < page[0].t);
            prices.minutes.truncate(keep);
            prices.minutes.extend(page);
            if last <= next || now - last < MINUTE {
                break;
            }
            next = last;
        }
        if prices.minutes.is_empty() {
            anyhow::bail!("no minutes of {coin} yet: Binance is resting");
        }
        let cut = prices.minutes.partition_point(|m| m.t < start);
        prices.minutes.drain(..cut);
        let at = prices.minutes.partition_point(|m| m.t < from);
        Ok(prices.minutes[at..].to_vec())
    }

}

/// The recorder's minutes of `market` from `from` to `to`, oldest first, unbroken from the first.
fn stored_minutes(data: &DataDir, market: &MarketRef, from: i64, to: i64) -> Vec<Minute> {
    let mut out: Vec<Minute> = Vec::new();
    let mut periods = data.periods(market, Interval::M1).unwrap_or_default();
    periods.sort_by_key(|p| p.start());
    for period in periods.into_iter().filter(|p| p.end() > from && p.start() < to) {
        let Ok(Some(part)) = data.read(market, Interval::M1, period) else { continue };
        for c in part.to_candles() {
            if c.open_time < from || c.open_time >= to || out.last().is_some_and(|m| m.t >= c.open_time) {
                continue;
            }
            let vwap = c.quote_volume.filter(|_| c.volume > 0.0).map_or(c.close, |q| q / c.volume);
            out.push(Minute { t: c.open_time, high: c.high, low: c.low, vwap: vwap.clamp(c.low, c.high), volume: c.volume });
        }
    }
    // A gap would leave positions opened there out: only the unbroken run up to now counts.
    let gap = out.windows(2).rposition(|w| w[1].t - w[0].t > 10 * MINUTE).map_or(0, |i| i + 1);
    out.drain(..gap);
    out
}

impl LiqMap {
    /// One page of Binance's minutes from `start` on.
    async fn page(&self, coin: &str, start: i64) -> anyhow::Result<Vec<Minute>> {
        let url = format!("https://fapi.binance.com/fapi/v1/klines?symbol={coin}USDT&interval=1m&limit={PAGE}&startTime={start}");
        let resp = self.http.get(&url).send_limited().await?;
        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            anyhow::bail!("{status} from Binance: {}", body.chars().take(120).collect::<String>());
        }
        parse_minutes(&body)
    }

    async fn map(&self, state: &AppState, coin: &Coin, window: i64, tiers_bits: u32) -> ApiResult<Arc<Map>> {
        let key = (coin.name.clone(), window, tiers_bits);
        let cached = || {
            let now = now_ms();
            self.maps.lock().ok().and_then(|m| m.get(&key).cloned()).filter(|m| now - m.at < FRESH_MS)
        };
        if let Some(m) = cached() {
            return Ok(m);
        }
        let _working = self.working.lock().await;
        if let Some(m) = cached() {
            return Ok(m);
        }
        let now = now_ms();
        let from = now - window;
        let minutes = self.minutes(&coin.name, from).await.map_err(|e| {
            tracing::warn!(coin = %coin.name, error = %e, "liquidation map prices");
            ApiError::not_found(format!("no prices for {} from Binance's perpetual just now; try again in a minute", coin.name))
        })?;
        let price = minutes.last().map(|m| m.vwap).ok_or_else(|| ApiError::not_found("no prices in the window yet"))?;
        let price = minutes.last().map_or(price, |m| if m.low > 0.0 { (m.low + m.high) / 2.0 } else { price });
        let (min_low, max_high) = minutes.iter().fold((f64::INFINITY, 0.0f64), |(l, h), m| (l.min(m.low), h.max(m.high)));
        let grid = Grid::around(price, min_low, max_high).ok_or_else(|| ApiError::not_found("no prices in the window yet"))?;

        let client = state.pool.get().await?;
        let ids: Vec<&str> = OiVenue::ALL.iter().map(|v| v.id()).collect();
        let rows = client
            .query("SELECT venue, time, oi FROM open_interest WHERE coin = $1 AND venue = ANY($2) AND time >= $3 ORDER BY venue, time", &[&coin.name, &ids, &(from - 5 * MINUTE)])
            .await?;
        drop(client);
        let mut by_venue: HashMap<String, Vec<(i64, f64)>> = HashMap::new();
        for r in &rows {
            by_venue.entry(r.get(0)).or_default().push((r.get(1), r.get(2)));
        }

        let (max_lev, mmr) = margins(&coin.bare);
        let tiers: Vec<(f64, f64)> = TIERS.iter().enumerate().filter(|(i, t)| tiers_bits & (1 << i) != 0 && t.0 <= max_lev).map(|(_, t)| *t).collect();
        let grid_c = grid;
        let venues = tokio::task::spawn_blocking(move || {
            OiVenue::ALL
                .iter()
                .map(|&v| {
                    let oi = by_venue.remove(v.id()).unwrap_or_default();
                    let first = oi.iter().find(|r| r.0 >= from).map(|r| r.0);
                    let (longs, shorts) = run(&minutes, &oi, &grid_c, &tiers, mmr, is_inverse(v));
                    let usd = |side: Vec<f64>| side.iter().enumerate().map(|(r, c)| c * grid_c.mid(r)).collect::<Vec<f64>>();
                    (v, first, usd(longs), usd(shorts))
                })
                .collect::<Vec<_>>()
        })
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
        let map = Arc::new(Map { at: now, price, grid, venues });
        if let Ok(mut maps) = self.maps.lock() {
            maps.retain(|_, m| now - m.at < FRESH_MS);
            if maps.len() >= MAX_MAPS {
                if let Some(oldest) = maps.iter().min_by_key(|(_, m)| m.at).map(|(k, _)| k.clone()) {
                    maps.remove(&oldest);
                }
            }
            maps.insert(key, map.clone());
        }
        Ok(map)
    }
}

/// Binance's minutes, `[[openTime, o, h, l, c, volume, closeTime, quoteVolume, ...]]`.
pub fn parse_minutes(body: &str) -> anyhow::Result<Vec<Minute>> {
    let v: Value = serde_json::from_str(body)?;
    let rows = v.as_array().ok_or_else(|| anyhow::anyhow!("klines: expected an array"))?;
    let num = |x: &Value| x.as_str().and_then(|s| s.parse::<f64>().ok());
    Ok(rows
        .iter()
        .filter_map(|r| {
            let (t, high, low, close, volume, quote) = (r.get(0)?.as_i64()?, num(r.get(2)?)?, num(r.get(3)?)?, num(r.get(4)?)?, num(r.get(5)?)?, num(r.get(7)?)?);
            let vwap = if volume > 0.0 { quote / volume } else { close };
            Some(Minute { t, high, low, vwap: vwap.clamp(low, high), volume })
        })
        .collect())
}

#[derive(Deserialize)]
pub struct Params {
    coin: String,
    /// One of `WINDOWS`; a day when absent.
    window: Option<String>,
    /// How far either side of the price, in percent; 30 when absent, as the chart's study takes it.
    span: Option<f64>,
    /// Rows the answer is folded into; 1500 when absent.
    rows: Option<usize>,
    /// A bit per leverage in `TIERS`; every one when absent.
    lev: Option<u32>,
    /// Exchange ids, comma separated; every one when absent.
    venues: Option<String>,
    /// `1` sums the exchanges into one ladder.
    merge: Option<u8>,
}

/// `GET /api/liq-map?coin=BTC&window=1d&span=10&rows=200`: the estimated
/// liquidations within `span` percent of the price, in dollars, `rows` rows of
/// it from `low` up by `step`, longs and shorts per exchange.
pub async fn ladder(State(state): State<AppState>, Query(p): Query<Params>) -> ApiResult<Json<Value>> {
    let service = state.liq_map.clone().ok_or_else(|| ApiError::not_found("the liquidation map needs open interest recorded on this server"))?;
    let recorder = state.open_interest.as_ref().ok_or_else(|| ApiError::not_found("open interest is not being recorded on this server"))?;
    let coin = Coin::parse(&p.coin).ok_or_else(|| ApiError::bad_request("a coin is capital letters and digits, like BTC or 1000PEPE"))?;
    let window_name = p.window.as_deref().unwrap_or("1d");
    let window = WINDOWS.iter().find(|w| w.0 == window_name).map(|w| w.1).ok_or_else(|| ApiError::bad_request("window is one of 12h, 1d, 3d, 7d, 14d or 30d"))?;
    let span = p.span.unwrap_or(30.0);
    if !(1.0..=30.0).contains(&span) {
        return Err(ApiError::bad_request("span is 1 to 30 percent"));
    }
    let rows = p.rows.unwrap_or(1500);
    if !(10..=2000).contains(&rows) {
        return Err(ApiError::bad_request("rows is 10 to 2000"));
    }
    let all_tiers = (1u32 << TIERS.len()) - 1;
    let lev = p.lev.unwrap_or(all_tiers) & all_tiers;
    if lev == 0 {
        return Err(ApiError::bad_request("lev names at least one leverage"));
    }
    let wanted: Vec<OiVenue> = match &p.venues {
        Some(list) => list.split(',').filter(|s| !s.is_empty()).map(|s| OiVenue::parse(s).ok_or_else(|| ApiError::bad_request(format!("unknown venue: {s}")))).collect::<Result<_, _>>()?,
        None => OiVenue::ALL.to_vec(),
    };
    // Only a coin whose open interest is recorded can be mapped; asking starts it, as the chart's does.
    if !recorder.coins().contains(&coin.name) {
        if !state.catalog.lists_perp(&coin.name).await || !recorder.track(&coin.name).await {
            return Err(ApiError::not_found(format!("open interest is not recorded for {}", coin.name)));
        }
    }
    let map = service.map(&state, &coin, window, lev).await?;

    let low = map.price * (1.0 - span / 100.0);
    let step = map.price * (2.0 * span / 100.0) / rows as f64;
    let fold = |side: &[f64]| -> Vec<f64> {
        let mut out = vec![0.0; rows];
        let (r0, r1) = (map.grid.row(low), map.grid.row(low + step * rows as f64));
        for r in r0..=r1 {
            let at = ((map.grid.mid(r) - low) / step).floor();
            if at >= 0.0 && (at as usize) < rows {
                out[at as usize] += side[r];
            }
        }
        out.iter().map(|v| v.round()).collect()
    };
    let picked: Vec<&(OiVenue, Option<i64>, Vec<f64>, Vec<f64>)> = map.venues.iter().filter(|v| wanted.contains(&v.0)).collect();
    let (longs, shorts): (Vec<Vec<f64>>, Vec<Vec<f64>>) = if p.merge == Some(1) {
        let sum = |pick: fn(&(OiVenue, Option<i64>, Vec<f64>, Vec<f64>)) -> &Vec<f64>| {
            let mut total = vec![0.0; map.grid.n];
            for v in &picked {
                for (t, x) in total.iter_mut().zip(pick(v)) {
                    *t += x;
                }
            }
            fold(&total)
        };
        (vec![sum(|v| &v.2)], vec![sum(|v| &v.3)])
    } else {
        picked.iter().map(|v| (fold(&v.2), fold(&v.3))).unzip()
    };
    Ok(Json(json!({
        "coin": coin.name,
        "window": window_name,
        "at": map.at,
        "from": map.at - window,
        "price": map.price,
        "low": low,
        "step": step,
        "leverage": TIERS.iter().enumerate().filter(|(i, _)| lev & (1 << i) != 0).map(|(_, t)| t.0).collect::<Vec<_>>(),
        "venues": picked.iter().map(|v| json!({ "id": v.0.id(), "label": v.0.label(), "since": v.1 })).collect::<Vec<_>>(),
        "long": longs,
        "short": shorts,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minute(t: i64, low: f64, high: f64) -> Minute {
        Minute { t, high, low, vwap: (low + high) / 2.0, volume: 1.0 }
    }

    #[test]
    fn steps_read_round() {
        assert_eq!(nice(30.0), 50.0);
        assert_eq!(nice(25.0), 25.0);
        assert!((nice(0.000_043) - 0.000_05).abs() < 1e-12);
        assert_eq!(nice(1.0), 1.0);
        let g = Grid::around(60_000.0, 58_000.0, 62_000.0).unwrap();
        assert_eq!(g.step, 50.0);
        assert!(g.low <= 58_000.0 * 0.75 && g.low + g.step * g.n as f64 >= 62_000.0 * 1.25);
        assert_eq!(g.row(g.low - 1.0), 0);
        assert_eq!(g.row(1e12), g.n - 1);
    }

    #[test]
    fn new_open_interest_sits_below_for_longs_and_above_for_shorts() {
        let grid = Grid { low: 0.0, step: 1.0, n: 300 };
        let minutes = [minute(60_000, 100.0, 100.0)];
        let (longs, shorts) = run(&minutes, &[(0, 10.0), (60_000, 14.0)], &grid, &[(10.0, 0.5), (20.0, 0.5)], 0.0, false);
        // 4 new contracts: 2 at 10× (90 / 110), 2 at 20× (95 / 105).
        assert_eq!((longs[90], longs[95], shorts[110], shorts[105]), (2.0, 2.0, 2.0, 2.0));
        assert_eq!(longs.iter().sum::<f64>(), 4.0);
        assert_eq!(shorts.iter().sum::<f64>(), 4.0);
    }

    #[test]
    fn price_through_a_level_liquidates_it_and_open_interest_it_took_is_not_closed_twice() {
        let grid = Grid { low: 0.0, step: 1.0, n: 300 };
        let minutes = [minute(60_000, 100.0, 100.0), minute(120_000, 89.0, 100.0)];
        // OI falls by the 5 the dip liquidated: nothing else closes.
        let (longs, shorts) = run(&minutes, &[(0, 0.0), (60_000, 10.0), (120_000, 5.0)], &grid, &[(10.0, 0.5), (20.0, 0.5)], 0.0, false);
        assert_eq!(longs.iter().sum::<f64>(), 0.0, "both long levels are above 89");
        assert_eq!(shorts.iter().sum::<f64>(), 10.0, "the shorts are untouched: 10 liquidated covers the fall of 5");
    }

    #[test]
    fn a_fall_in_open_interest_closes_every_level_alike() {
        let grid = Grid { low: 0.0, step: 1.0, n: 300 };
        let minutes = [minute(60_000, 100.0, 100.0), minute(120_000, 100.0, 100.0)];
        let (longs, shorts) = run(&minutes, &[(0, 0.0), (60_000, 8.0), (120_000, 6.0)], &grid, &[(10.0, 0.5), (20.0, 0.5)], 0.0, false);
        assert_eq!((longs[90], longs[95]), (3.0, 3.0));
        assert_eq!((shorts[105], shorts[110]), (3.0, 3.0));
    }

    #[test]
    fn new_contracts_open_where_the_volume_was() {
        let grid = Grid { low: 0.0, step: 1.0, n: 400 };
        let minutes = [Minute { t: 60_000, high: 100.0, low: 100.0, vwap: 100.0, volume: 3.0 }, Minute { t: 120_000, high: 200.0, low: 200.0, vwap: 200.0, volume: 1.0 }];
        // Five-minute readings: the rise of 4 between them spread by volume.
        let (longs, _) = run(&minutes, &[(0, 0.0), (300_000, 4.0)], &grid, &[(10.0, 1.0)], 0.0, false);
        assert_eq!((longs[90], longs[180]), (3.0, 1.0));
    }

    #[test]
    fn maintenance_margin_brings_the_level_nearer() {
        let grid = Grid { low: 0.0, step: 0.1, n: 3000 };
        let (longs, shorts) = run(&[minute(60_000, 100.0, 100.0)], &[(0, 0.0), (60_000, 1.0)], &grid, &[(100.0, 1.0)], 0.004, false);
        assert_eq!(longs.iter().position(|v| *v > 0.0), Some(grid.row(99.4)));
        assert_eq!(shorts.iter().position(|v| *v > 0.0), Some(grid.row(100.6)));
    }

    #[test]
    fn stored_minutes_are_read_from_the_last_unbroken_run() {
        use tradoor_codec::{Period, RawCandle, Tier, TickCandles};
        let root = std::env::temp_dir().join(format!("tradoor-liqmap-{}", std::process::id()));
        let data = DataDir::new(&root);
        let market = MarketRef::new(Venue::BinancePerp, "BTCUSDT").unwrap();
        let day = 1_796_688_000_000; // 2026-12-08 00:00 UTC
        let write = |times: &[i64]| {
            let rows: Vec<RawCandle<'_>> = times.iter().map(|&t| RawCandle { open_time: t, open: "100", high: "101", low: "99", close: "100.5", volume: "2", quote_volume: Some("201"), taker_buy_volume: None, trades: None }).collect();
            data.write(&market, Interval::M1, Period::containing(times[0], Tier::Day), &TickCandles::from_raw(Interval::M1, &rows).unwrap()).unwrap();
        };
        // Yesterday's two minutes, then an hour's gap today, then three.
        write(&[day - 2 * MINUTE, day - MINUTE]);
        write(&[day + HOUR, day + HOUR + MINUTE, day + HOUR + 2 * MINUTE]);
        let got = stored_minutes(&data, &market, day - DAY, day + DAY);
        assert_eq!(got.iter().map(|m| m.t).collect::<Vec<_>>(), [day + HOUR, day + HOUR + MINUTE, day + HOUR + 2 * MINUTE]);
        assert_eq!((got[0].vwap, got[0].low, got[0].high), (100.5, 99.0, 101.0));
        assert!(stored_minutes(&data, &MarketRef::new(Venue::BinancePerp, "ETHUSDT").unwrap(), 0, day).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn coin_margined_contracts_change_only_when_dollars_do() {
        let grid = Grid { low: 0.0, step: 1.0, n: 300 };
        // 1000 dollars of contracts throughout: 10 coins at 100, 8 at 125. No one opened anything.
        let minutes = [minute(60_000, 100.0, 100.0), minute(120_000, 125.0, 125.0)];
        let (longs, shorts) = run(&minutes, &[(60_000, 10.0), (120_000, 8.0)], &grid, &[(10.0, 1.0)], 0.0, true);
        assert_eq!((longs.iter().sum::<f64>(), shorts.iter().sum::<f64>()), (0.0, 0.0));
        // 1250 dollars at 125: 2 coins' worth opened.
        let (longs, _) = run(&minutes, &[(60_000, 10.0), (120_000, 10.0)], &grid, &[(10.0, 1.0)], 0.0, true);
        assert!((longs[112] - 2.0).abs() < 1e-9);
    }

    #[test]
    fn a_long_gap_opens_nothing() {
        let grid = Grid { low: 0.0, step: 1.0, n: 300 };
        let (longs, _) = run(&[minute(MAX_GAP_MS + 60_000, 100.0, 100.0)], &[(0, 0.0), (MAX_GAP_MS + 60_000, 5.0)], &grid, &[(10.0, 1.0)], 0.0, false);
        assert_eq!(longs.iter().sum::<f64>(), 0.0);
    }

    // Binance's shape: a busy minute and an empty one.
    #[test]
    fn binance_minutes_carry_their_vwap() {
        let body = r#"[[1797379200000,"92010.10","92050.00","91980.00","92040.20","120.500",1797379259999,"11089000.50",3010,"60.1","5531000.0","0"],[1797379260000,"92040.20","92040.20","92040.20","92040.20","0.000",1797379319999,"0.00",0,"0","0","0"]]"#;
        let m = parse_minutes(body).unwrap();
        assert_eq!(m.len(), 2);
        assert!((m[0].vwap - 11_089_000.5 / 120.5).abs() < 1e-6);
        assert_eq!(m[1].vwap, 92_040.2, "no volume: the close");
    }
}

#[cfg(test)]
mod measure {
    //! The map against what was really liquidated: each hour's map, worked out
    //! from what was known then, scored on the hour after it.
    use super::*;

    struct Score {
        hit_w: f64,
        base_w: f64,
        top_w: f64,
        all_w: f64,
        pairs: Vec<(f64, f64, f64)>,
    }

    async fn minutes_between(http: &reqwest::Client, from: i64, to: i64) -> Vec<Minute> {
        let mut out = Vec::new();
        let mut next = from;
        while next < to {
            let body = http.get(format!("https://fapi.binance.com/fapi/v1/klines?symbol=BTCUSDT&interval=1m&limit=1500&startTime={next}&endTime={to}")).send_limited().await.unwrap().text().await.unwrap();
            let page = parse_minutes(&body).unwrap();
            let Some(last) = page.last().map(|m| m.t) else { break };
            out.extend(page);
            next = last + MINUTE;
        }
        out
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn btc_maps_against_the_next_hour() {
        let url = std::env::var("DATABASE_URL").unwrap();
        let (client, conn) = tokio_postgres::connect(&url, tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(conn);
        // Each minute's liquidations on every exchange, long and short in dollars: the closed days
        // from the metric files (LIQ_DATA_DIR, "data" when absent), the open one from the database.
        let archive = crate::archive::Archive::new(std::path::Path::new(&std::env::var("LIQ_DATA_DIR").unwrap_or_else(|_| "data".into())));
        let kind = &crate::archive::LIQUIDATIONS;
        let mut sums: Vec<(i64, f64, f64)> = archive.read(kind, "BTC", 0, i64::MAX, MINUTE).into_iter().filter(|r| r.1 == MINUTE).map(|(t, _, v)| (t, v[2], v[3])).collect();
        let filed = sums.last().map_or(0, |r| r.0 + MINUTE);
        let open = client.query("SELECT time, long_usd, short_usd FROM liquidation_minute WHERE coin = 'BTC' AND time >= $1 ORDER BY time", &[&filed]).await.unwrap();
        sums.extend(open.iter().map(|r| (r.get(0), r.get(1), r.get(2))));
        let prints: Vec<(i64, bool, f64)> = sums.iter().flat_map(|&(t, l, s)| [(t, true, l), (t, false, s)]).filter(|p| p.2 > 0.0).collect();
        let first_print = prints.first().unwrap().0;
        let last_print = prints.last().unwrap().0;
        let oi_end: i64 = client.query_one("SELECT MAX(time) FROM open_interest WHERE coin = 'BTC' AND venue = 'binance-usdt'", &[]).await.unwrap().get(0);
        let end = last_print.min(oi_end);
        let start = first_print - first_print.rem_euclid(HOUR) + HOUR;
        let window: i64 = std::env::var("LIQ_WINDOW_H").ok().and_then(|v| v.parse().ok()).unwrap_or(24) * HOUR;
        let http = reqwest::Client::new();
        let minutes = minutes_between(&http, start - window - HOUR, end + HOUR).await;
        let mut oi: Vec<(OiVenue, Vec<(i64, f64)>)> = Vec::new();
        for v in OiVenue::ALL {
            let rows = client.query("SELECT time, oi FROM open_interest WHERE coin = 'BTC' AND venue = $1 AND time >= $2 ORDER BY time", &[&v.id(), &(start - window - HOUR)]).await.unwrap();
            oi.push((v, rows.iter().map(|r| (r.get(0), r.get(1))).collect()));
        }
        let (max_lev, mmr) = margins("BTC");
        let mixes: Vec<(&str, Vec<(f64, f64)>)> = vec![
            ("assumed", TIERS.iter().filter(|t| t.0 <= max_lev).copied().collect()),
            ("low 5-10x", vec![(5.0, 0.5), (10.0, 0.5)]),
            ("mid 20-25x", vec![(20.0, 0.5), (25.0, 0.5)]),
            ("high 50-100x", vec![(50.0, 0.5), (100.0, 0.5)]),
        ];
        println!("BTC, {} prints ${:.1}M, hours {} .. {}, window {}h", prints.len(), prints.iter().map(|p| p.2).sum::<f64>() / 1e6, (start - first_print) / MINUTE, (end - start) / HOUR, window / HOUR);
        for (name, tiers) in &mixes {
            let mut score = Score { hit_w: 0.0, base_w: 0.0, top_w: 0.0, all_w: 0.0, pairs: Vec::new() };
            let mut h = start;
            while h + HOUR <= end {
                let past: Vec<Minute> = minutes.iter().filter(|m| m.t >= h - window && m.t < h).copied().collect();
                let next: Vec<Minute> = minutes.iter().filter(|m| m.t >= h && m.t < h + HOUR).copied().collect();
                let (Some(now), false) = (past.last().copied(), next.is_empty()) else { h += HOUR; continue };
                let p0 = now.vwap;
                let (lo, hi) = past.iter().fold((f64::INFINITY, 0.0f64), |(l, x), m| (l.min(m.low), x.max(m.high)));
                let grid = Grid::around(p0, lo, hi).unwrap();
                let (mut longs, mut shorts) = (vec![0.0; grid.n], vec![0.0; grid.n]);
                for (v, rows) in &oi {
                    let rows: Vec<(i64, f64)> = rows.iter().filter(|r| r.0 >= h - window && r.0 <= h).copied().collect();
                    let (l, s) = run(&past, &rows, &grid, tiers, mmr, is_inverse(*v));
                    for r in 0..grid.n {
                        longs[r] += l[r] * grid.mid(r);
                        shorts[r] += s[r] * grid.mid(r);
                    }
                }
                // Scored in bins of 0.2% of the price: where a print falls inside a minute is not known finer.
                let bin = p0 * 0.002;
                let fold = |side: &[f64], from: f64, to: f64| -> Vec<f64> {
                    let n = ((to - from) / bin).ceil().max(1.0) as usize;
                    let mut out = vec![0.0; n];
                    for r in grid.row(from)..=grid.row(to) {
                        let at = ((grid.mid(r) - from) / bin).floor();
                        if at >= 0.0 && (at as usize) < n {
                            out[at as usize] += side[r];
                        }
                    }
                    out
                };
                let (n_lo, n_hi) = next.iter().fold((f64::INFINITY, 0.0f64), |(l, x), m| (l.min(m.low), x.max(m.high)));
                // Each print at the price of its minute: when it fired, price was at its level.
                let in_hour: Vec<(bool, f64, f64)> = prints
                    .iter()
                    .filter(|p| p.0 >= h && p.0 < h + HOUR)
                    .filter_map(|p| next.iter().find(|m| m.t <= p.0 && p.0 < m.t + MINUTE).map(|m| (p.1, m.vwap, p.2)))
                    .collect();
                for long in [true, false] {
                    let (from, to) = if long { (n_lo, p0) } else { (p0, n_hi) };
                    let actual: f64 = in_hour.iter().filter(|p| p.0 == long).map(|p| p.2).sum();
                    if to - from < bin {
                        score.pairs.push((0.0, actual, 0.0));
                        continue;
                    }
                    let d = fold(if long { &longs } else { &shorts }, from, to);
                    let mean = d.iter().sum::<f64>() / d.len() as f64;
                    let predicted: f64 = d.iter().sum();
                    score.pairs.push((predicted, actual, (to - from) / p0));
                    if mean <= 0.0 {
                        continue;
                    }
                    let mut ranked: Vec<f64> = d.clone();
                    ranked.sort_by(|a, b| b.total_cmp(a));
                    let top = ranked[(d.len() / 5).min(d.len() - 1)];
                    for p in in_hour.iter().filter(|p| p.0 == long) {
                        let at = (((p.1 - from) / bin).floor().max(0.0) as usize).min(d.len() - 1);
                        score.hit_w += p.2 * d[at] / mean;
                        score.base_w += p.2;
                        if d[at] >= top && d[at] > 0.0 {
                            score.top_w += p.2;
                        }
                        score.all_w += p.2;
                    }
                }
                h += HOUR;
            }
            let corr = |xs: Vec<f64>, ys: Vec<f64>| {
                let rank = |v: &[f64]| {
                    let mut idx: Vec<usize> = (0..v.len()).collect();
                    idx.sort_by(|a, b| v[*a].total_cmp(&v[*b]));
                    let mut r = vec![0.0; v.len()];
                    for (k, i) in idx.into_iter().enumerate() {
                        r[i] = k as f64;
                    }
                    r
                };
                let (a, b) = (rank(&xs), rank(&ys));
                let n = a.len() as f64;
                let (ma, mb) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
                let cov: f64 = a.iter().zip(&b).map(|(x, y)| (x - ma) * (y - mb)).sum();
                let va: f64 = a.iter().map(|x| (x - ma).powi(2)).sum();
                let vb: f64 = b.iter().map(|y| (y - mb).powi(2)).sum();
                cov / (va * vb).sqrt()
            };
            let pred: Vec<f64> = score.pairs.iter().map(|p| p.0).collect();
            let act: Vec<f64> = score.pairs.iter().map(|p| p.1).collect();
            let dist: Vec<f64> = score.pairs.iter().map(|p| p.2).collect();
            let ratio = act.iter().sum::<f64>() / pred.iter().sum::<f64>().max(1.0);
            println!(
                "{name:13} lift {:.2}  top-20% rows hold {:.0}% of liquidated $  | size: rank corr map {:.2} vs distance alone {:.2}  | real/map ${:.3}  ({} side-hours)",
                score.hit_w / score.base_w.max(1.0),
                100.0 * score.top_w / score.all_w.max(1.0),
                corr(pred.clone(), act.clone()),
                corr(dist, act),
                ratio,
                score.pairs.len()
            );
        }
    }
}
