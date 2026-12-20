//! Series this server works out itself, under the `index` venue: the crypto
//! market's capitalisation and its parts, under the names traders know them
//! by (TOTAL, TOTAL2, BTC.D…), and the VIX.
//!
//! CoinGecko's free `/global` gives what every coin it follows is worth
//! together and the share each of the ten largest holds, but moves only about
//! every ten minutes, and in steps of a percent or two as it recounts the
//! coins it follows. Its `/coins/markets` moves every minute: the 250 largest
//! coins' worth, each part scaled by the median of what CoinGecko's figures
//! were to it over the last day (`Scale`), so a recount moves no bar. Kept a row a minute
//! (`market_cap`), it is drawn as candles of any length, from when the
//! recording began, CoinGecko keeping its own history for paying subscribers;
//! the year before it is read once from CoinMarketCap's and DefiLlama's free
//! daily figures (`read_cap_history`).
//! The stablecoins' worth, for TOTALES, is read every ten minutes. The VIX is
//! Cboe's: its daily bars since 1990 from the CSV it publishes, read every
//! hour, and its delayed quote every minute — the day's own bar until the
//! history carries it (`index_bar`), and each new value as a point
//! (`index_tick`), from which its bars shorter than a day are drawn. IHSG is
//! kept apart, in files (`ihsg`).
//!
//! Made to answer fast however long the recording grows: the caps are rolled
//! up by the hour each minute (`index_hour`), so an hour's bars and longer
//! read those rather than every minute; and the bars a request asks for are
//! kept in memory until the next read moves anything, so the many watchlists
//! polling the same latest bars cost the database one query a minute, not one
//! each — and `latest` answers a whole watchlist's indices in one request.

use tradoor_limits::Limited;
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail};
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::Mutex;
use tradoor_core::time::{iso_date, parse_iso};
use tradoor_core::Interval;
use tradoor_store::now_ms;
use tradoor_venues::{Product, Venue};

use crate::api::{ApiError, ApiResult, AppState};
use crate::dns::Doh;
use crate::ihsg::{self, Ihsg};
use crate::rates::{self, Rates};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
/// The epoch began on a Thursday; weeks here begin on Monday, as the exchanges' do.
const MONDAY: i64 = 4 * DAY;

const GLOBAL: &str = "https://api.coingecko.com/api/v3/global";
const COINS: &str = "https://api.coingecko.com/api/v3/coins/markets?vs_currency=usd&order=market_cap_desc&per_page=250&page=1";
const STABLECOINS: &str = "https://api.coingecko.com/api/v3/coins/markets?vs_currency=usd&category=stablecoins&per_page=250&page=1";
const VIX_HISTORY: &str = "https://cdn.cboe.com/api/global/us_indices/daily_prices/VIX_History.csv";
const VIX_QUOTE: &str = "https://cdn.cboe.com/api/global/delayed_quotes/quotes/_VIX.json";
/// The year before the recording, read once: CoinMarketCap's keyless daily
/// figures (twelve months back at most) and DefiLlama's stablecoins.
const CAP_HISTORY: &str = "https://pro-api.coinmarketcap.com/public-api/v1/global-metrics/quotes/historical?interval=daily&count=400&time_start=";
const STABLE_HISTORY: &str = "https://stablecoins.llama.fi/stablecoincharts/all";
const USDT_HISTORY: &str = "https://stablecoins.llama.fi/stablecoincharts/all?stablecoin=1";
/// Days back CoinMarketCap's keyless history is asked from, inside its year.
const HISTORY_DAYS: i64 = 362;

const READ_EVERY: Duration = Duration::from_secs(60);
/// Reads between two of the stablecoins' worth, and of the VIX's history.
const STABLE_EVERY: u32 = 10;
const HISTORY_EVERY: u32 = 60;
/// Bars one request returns at most.
const MAX_BARS: i64 = 2000;
/// Minutes of the coins' worth kept, to pair CoinGecko's next figures with the minute they are of.
const RECENT: usize = 30;
/// A pairing further from CoinGecko's time than this is no pairing.
const PAIRED_WITHIN: i64 = 5 * MINUTE;
/// A part moved more than this in a minute is a bad read, not the market.
const STEP_AT_MOST: f64 = 0.05;
/// Minutes in a row held back before a move that large is taken as real.
const HELD_AT_MOST: u32 = 5;
/// Answers kept in memory at most; past it they all go, to be asked again.
const CACHED: usize = 512;
/// Indices one `latest` request may name.
const LATEST_AT_MOST: usize = 24;

/// One series: its symbol, what it is, and where its numbers come from.
struct Series {
    symbol: &'static str,
    name: &'static str,
    /// What it is counted in, for the search's `base/quote`.
    quote: &'static str,
    decimals: u8,
    source: Source,
}

enum Source {
    /// Worked out from each `market_cap` row: an expression of its columns.
    Cap(&'static str),
    /// Daily bars kept in `index_bar`, and the value through the day in `index_tick`.
    Quoted,
    /// Daily bars kept in files (`ihsg`).
    Filed,
    /// Daily bars of the Fed's target range and the Treasury's two-year yield, kept in files (`rates`).
    Rate,
}

/// Capitalisations in billions of dollars, so a chart's scale reads `2,756.79`
/// rather than thirteen digits; shares in percent.
const SERIES: [Series; 13] = [
    Series { symbol: "TOTAL", name: "Crypto total market cap, $B", quote: "USD", decimals: 2, source: Source::Cap("total / 1e9") },
    Series { symbol: "TOTAL2", name: "Crypto market cap less Bitcoin, $B", quote: "USD", decimals: 2, source: Source::Cap("(total - btc) / 1e9") },
    Series { symbol: "TOTAL3", name: "Crypto market cap less Bitcoin and Ether, $B", quote: "USD", decimals: 2, source: Source::Cap("(total - btc - eth) / 1e9") },
    Series { symbol: "TOTALES", name: "Crypto market cap less stablecoins, $B", quote: "USD", decimals: 2, source: Source::Cap("(total - stable) / 1e9") },
    Series { symbol: "OTHERS", name: "Crypto market cap less the ten largest, $B", quote: "USD", decimals: 2, source: Source::Cap("(total - top10) / 1e9") },
    Series { symbol: "OTHERS_D", name: "Share outside the ten largest, %", quote: "%", decimals: 2, source: Source::Cap("(total - top10) / total * 100") },
    Series { symbol: "BTC_D", name: "Bitcoin dominance, %", quote: "%", decimals: 2, source: Source::Cap("btc / total * 100") },
    Series { symbol: "ETH_D", name: "Ether dominance, %", quote: "%", decimals: 2, source: Source::Cap("eth / total * 100") },
    Series { symbol: "USDT_D", name: "Tether dominance, %", quote: "%", decimals: 2, source: Source::Cap("usdt / total * 100") },
    Series { symbol: "VIX", name: "Cboe Volatility Index, delayed", quote: "", decimals: 2, source: Source::Quoted },
    Series { symbol: ihsg::SYMBOL, name: "IDX Composite, Indonesia, daily", quote: "IDR", decimals: 2, source: Source::Filed },
    Series { symbol: rates::TARGET, name: "Fed funds target range, upper limit, daily, %", quote: "%", decimals: 2, source: Source::Rate },
    Series { symbol: rates::TWO_YEAR, name: "US 2-year Treasury yield, daily close, %", quote: "%", decimals: 2, source: Source::Rate },
];

fn series(symbol: &str) -> Option<&'static Series> {
    SERIES.iter().find(|s| s.symbol == symbol)
}

impl Series {
    /// A value at the series' own decimals: a chart reads its precision off the prices it is given.
    fn round(&self, v: f64) -> f64 {
        let scale = 10f64.powi(i32::from(self.decimals));
        (v * scale).round() / scale
    }
}

pub struct Indices {
    pool: deadpool_postgres::Pool,
    http: reqwest::Client,
    /// The stablecoins' worth as last read, carried into each row until the next.
    stable: Mutex<Option<f64>>,
    caps: Mutex<Caps>,
    ihsg: Ihsg,
    rates: Rates,
    /// Moves with every write: an answer worked out before it is stale.
    generation: AtomicU64,
    /// Answers by request, each with the generation it was worked out in.
    answers: std::sync::Mutex<HashMap<String, (u64, Bytes)>>,
}

/// The last minutes' worth to pair CoinGecko's next figures with, what its
/// figures were to the coins' worth over the last day, and the last minute
/// written, to hold back one out of line with it.
#[derive(Default)]
struct Caps {
    recent: VecDeque<(i64, Coins)>,
    scale: Scale,
    last: Option<(i64, Cap)>,
    held: u32,
}

impl Indices {
    pub fn start(pool: deadpool_postgres::Pool, doh: &Arc<Doh>, data_dir: &Path) -> anyhow::Result<Arc<Self>> {
        let http = reqwest::Client::builder().dns_resolver(doh.resolver()).user_agent(concat!("tradoor/", env!("CARGO_PKG_VERSION"))).timeout(Duration::from_secs(30)).build()?;
        let indices = Arc::new(Self {
            pool,
            http,
            stable: Mutex::new(None),
            caps: Mutex::new(Caps::default()),
            ihsg: Ihsg::open(data_dir)?,
            rates: Rates::open(data_dir)?,
            generation: AtomicU64::new(0),
            answers: std::sync::Mutex::new(HashMap::new()),
        });
        tokio::spawn(indices.clone().run());
        tokio::spawn(indices.clone().run_ihsg());
        tokio::spawn(indices.clone().run_rates());
        Ok(indices)
    }

    async fn run(self: Arc<Self>) {
        // The hours recorded before the rollup was kept, or while the server was down.
        if let Err(e) = self.roll_up(None).await {
            tracing::warn!(error = %e, "rolling the market cap up by the hour");
        }
        for read in 0u32.. {
            if read % STABLE_EVERY == 0 {
                if let Err(e) = self.read_stablecoins().await {
                    tracing::warn!(error = %e, "reading the stablecoins' worth");
                }
            }
            if let Err(e) = self.read_market_cap().await {
                tracing::warn!(error = %e, "reading the market cap");
            }
            if read % HISTORY_EVERY == 0 {
                if let Err(e) = self.read_vix_history().await {
                    tracing::warn!(error = %e, "reading the VIX's history");
                }
                if let Err(e) = self.read_cap_history().await {
                    tracing::warn!(error = %e, "reading the market cap's year before the recording");
                }
            }
            if let Err(e) = self.read_vix_quote().await {
                tracing::warn!(error = %e, "reading the VIX");
            }
            self.generation.fetch_add(1, Ordering::Relaxed);
            tokio::time::sleep(READ_EVERY).await;
        }
    }

    /// Apart from the rest, so a slow answer of Yahoo's holds up no other
    /// series: after Jakarta's close, and again a quarter hour after a read
    /// that failed.
    async fn run_ihsg(self: Arc<Self>) {
        loop {
            let mut wait = READ_EVERY;
            if self.ihsg.due(now_ms()) {
                match self.ihsg.refresh(&self.http).await {
                    Ok(()) => {
                        self.generation.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(e) => {
                        tracing::warn!(error = format!("{e:#}"), "reading IHSG");
                        wait = 15 * READ_EVERY;
                    }
                }
            }
            tokio::time::sleep(wait).await;
        }
    }

    /// Apart from the rest too: the Fed's range and the Treasury's curve move
    /// once a day, so they are read every few hours, and a quarter hour after a
    /// read that failed.
    async fn run_rates(self: Arc<Self>) {
        loop {
            let mut wait = READ_EVERY;
            if self.rates.due(now_ms()) {
                match self.rates.refresh(&self.http).await {
                    Ok(()) => {
                        self.generation.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(e) => {
                        tracing::warn!(error = format!("{e:#}"), "reading the Fed's range and the Treasury's yield");
                        wait = 15 * READ_EVERY;
                    }
                }
            }
            tokio::time::sleep(wait).await;
        }
    }

    async fn text(&self, url: &str) -> anyhow::Result<String> {
        let resp = self.http.get(url).send_limited().await?;
        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            bail!("{status} from {url}");
        }
        Ok(body)
    }

    async fn read_stablecoins(&self) -> anyhow::Result<()> {
        let list: Value = serde_json::from_str(&self.text(STABLECOINS).await?)?;
        let worth: f64 = list.as_array().ok_or_else(|| anyhow!("no stablecoin list"))?.iter().filter_map(|c| c["market_cap"].as_f64()).sum();
        if worth > 0.0 {
            *self.stable.lock().await = Some(worth);
        }
        Ok(())
    }

    /// This minute's market cap: the coins' worth at the scale of CoinGecko's
    /// figures — or its figures as they are, until they have been paired with the coins.
    async fn read_market_cap(&self) -> anyhow::Result<()> {
        let (global, list) = tokio::join!(self.text(GLOBAL), self.text(COINS));
        let global = global.ok().and_then(|b| serde_json::from_str::<Value>(&b).ok()).and_then(|v| market_cap(&v["data"]));
        let coins = list.ok().and_then(|b| serde_json::from_str::<Value>(&b).ok()).and_then(|v| coins_of(&v));
        let minute = now_ms().div_euclid(MINUTE) * MINUTE;
        let (at, cap) = {
            let mut caps = self.caps.lock().await;
            if let Some(c) = coins {
                caps.recent.push_back((minute, c));
                while caps.recent.len() > RECENT {
                    caps.recent.pop_front();
                }
            }
            if let Some((at, cap)) = global {
                // New figures, paired with the coins' worth nearest their time.
                if let Some(&(m, then)) = caps.recent.iter().min_by_key(|(m, _)| (m - at).abs()) {
                    if (m - at).abs() <= PAIRED_WITHIN {
                        caps.scale.add(at, &cap, &then);
                    }
                }
            }
            let (at, cap) = match (caps.scale.median(), coins) {
                (Some(scale), Some(c)) => (minute, scale.of(&c)),
                // Its figures as they are would step from the scaled ones: no minute rather than a step.
                (Some(_), None) => bail!("CoinGecko's coins did not answer"),
                (None, _) => global.ok_or_else(|| anyhow!("neither of CoinGecko's answers came"))?,
            };
            match caps.last {
                Some((t, last)) if at - t <= 10 * MINUTE && caps.held < HELD_AT_MOST && out_of_line(&last, &cap) => {
                    caps.held += 1;
                    tracing::warn!(?last, ?cap, "a market cap minute out of line with the last: held back");
                    return Ok(());
                }
                _ => {
                    caps.held = 0;
                    caps.last = Some((at, cap));
                }
            }
            (at, cap)
        };
        let stable = *self.stable.lock().await;
        let client = self.pool.get().await?;
        client
            .execute(
                "INSERT INTO market_cap (at, total, btc, eth, usdt, top10, stable) VALUES ($1, $2, $3, $4, $5, $6, $7)
                 ON CONFLICT (at) DO UPDATE SET total = EXCLUDED.total, btc = EXCLUDED.btc, eth = EXCLUDED.eth, usdt = EXCLUDED.usdt, top10 = EXCLUDED.top10, stable = EXCLUDED.stable",
                &[&at, &cap.total, &cap.btc, &cap.eth, &cap.usdt, &cap.top10, &stable],
            )
            .await?;
        drop(client);
        self.roll_up(Some(at.div_euclid(HOUR) * HOUR)).await
    }

    /// The days before the recording began, once: while the oldest row is
    /// younger than the year CoinMarketCap gives, each of its days before the
    /// first recorded minute, Bitcoin's and Ether's worth from their shares,
    /// Tether's and the stablecoins' from DefiLlama — each scaled to meet the
    /// recording where it begins, as these count a few coins otherwise than
    /// CoinGecko does.
    async fn read_cap_history(&self) -> anyhow::Result<()> {
        let client = self.pool.get().await?;
        let oldest: Option<i64> = client.query_one("SELECT min(at) FROM market_cap", &[]).await?.get(0);
        if oldest.is_none_or(|at| at < now_ms() - HISTORY_DAYS / 2 * DAY) {
            return Ok(());
        }
        let Some(first) = client.query_opt("SELECT at, total, btc, eth, usdt, stable FROM market_cap WHERE top10 IS NOT NULL ORDER BY at LIMIT 1", &[]).await? else { return Ok(()) };
        let recorded: i64 = first.get(0);
        let joint = (Cap { total: first.get(1), btc: first.get(2), eth: first.get(3), usdt: first.get(4), top10: 0.0 }, first.get::<_, Option<f64>>(5));
        drop(client);
        let from = (now_ms().div_euclid(DAY) - HISTORY_DAYS) * DAY;
        let url = format!("{CAP_HISTORY}{}T00:00:00Z", iso_date(from));
        let (caps, stable, usdt) = tokio::join!(
            self.text(&url),
            self.text(STABLE_HISTORY),
            self.text(USDT_HISTORY)
        );
        let days = cap_days(&serde_json::from_str(&caps?)?);
        let stable = pegged_days(&serde_json::from_str(&stable?)?);
        let usdt = pegged_days(&serde_json::from_str(&usdt?)?);
        let days: Vec<(i64, Cap, f64)> =
            days.into_iter().filter_map(|(at, cap)| Some((at, Cap { usdt: *usdt.get(&at.div_euclid(DAY))?, ..cap }, *stable.get(&at.div_euclid(DAY))?))).collect();
        let rows = met(days, recorded, joint);
        let Some(first) = rows.first().map(|r| r.0) else { bail!("no days before the recording in CoinMarketCap's answer") };
        let col = |f: fn(&(i64, Cap, f64)) -> f64| rows.iter().map(f).collect::<Vec<f64>>();
        let client = self.pool.get().await?;
        client
            .execute(
                "INSERT INTO market_cap (at, total, btc, eth, usdt, stable)
                 SELECT * FROM UNNEST($1::bigint[], $2::float8[], $3::float8[], $4::float8[], $5::float8[], $6::float8[]) ON CONFLICT (at) DO NOTHING",
                &[&rows.iter().map(|r| r.0).collect::<Vec<i64>>(), &col(|r| r.1.total), &col(|r| r.1.btc), &col(|r| r.1.eth), &col(|r| r.1.usdt), &col(|r| r.2)],
            )
            .await?;
        drop(client);
        self.roll_up_between(first, recorded.div_euclid(HOUR) * HOUR).await?;
        tracing::info!(days = rows.len(), from = iso_date(first), "read the market cap's year before the recording");
        Ok(())
    }

    /// Each cap series' hourly bar from the minutes: the hour opening at
    /// `hour`, or every hour since the last rolled up.
    async fn roll_up(&self, hour: Option<i64>) -> anyhow::Result<()> {
        let from = match hour {
            Some(h) => h,
            None => self.pool.get().await?.query_one("SELECT coalesce(max(open_time), 0) FROM index_hour", &[]).await?.get(0),
        };
        self.roll_up_between(from, hour.map_or(i64::MAX, |h| h + HOUR)).await
    }

    /// Each cap series' hourly bars from the moments from `from` to before `to`.
    async fn roll_up_between(&self, from: i64, to: i64) -> anyhow::Result<()> {
        let client = self.pool.get().await?;
        let values = SERIES
            .iter()
            .filter_map(|s| match s.source {
                Source::Cap(expr) => Some(format!("SELECT '{}' AS symbol, at, {expr} AS v FROM market_cap WHERE at >= $1 AND at < $2", s.symbol)),
                Source::Quoted | Source::Filed | Source::Rate => None,
            })
            .collect::<Vec<_>>()
            .join(" UNION ALL ");
        let sql = format!(
            "INSERT INTO index_hour (symbol, open_time, open, high, low, close)
             SELECT symbol, (at / {HOUR}) * {HOUR}, (array_agg(v ORDER BY at))[1], max(v), min(v), (array_agg(v ORDER BY at DESC))[1]
             FROM ({values}) s WHERE v IS NOT NULL GROUP BY symbol, (at / {HOUR}) * {HOUR}
             ON CONFLICT (symbol, open_time) DO UPDATE SET open = EXCLUDED.open, high = EXCLUDED.high, low = EXCLUDED.low, close = EXCLUDED.close"
        );
        client.execute(&sql, &[&from, &to]).await?;
        Ok(())
    }

    async fn read_vix_history(&self) -> anyhow::Result<()> {
        let bars = cboe_history(&self.text(VIX_HISTORY).await?);
        if bars.is_empty() {
            bail!("no bars in Cboe's VIX history");
        }
        let client = self.pool.get().await?;
        // The whole history the first time; after that the last week, which a correction may touch.
        let latest: Option<i64> = client.query_one("SELECT max(open_time) FROM index_bar WHERE symbol = 'VIX' AND final", &[]).await?.get(0);
        let from = latest.map_or(i64::MIN, |t| t - 7 * DAY);
        let fresh: Vec<&Bar> = bars.iter().filter(|b| b.open_time >= from).collect();
        let col = |f: fn(&Bar) -> f64| fresh.iter().map(|b| f(b)).collect::<Vec<f64>>();
        client
            .execute(
                "INSERT INTO index_bar (symbol, open_time, open, high, low, close, final)
                 SELECT 'VIX', *, true FROM UNNEST($1::bigint[], $2::float8[], $3::float8[], $4::float8[], $5::float8[])
                 ON CONFLICT (symbol, open_time) DO UPDATE SET open = EXCLUDED.open, high = EXCLUDED.high, low = EXCLUDED.low, close = EXCLUDED.close, final = true",
                &[&fresh.iter().map(|b| b.open_time).collect::<Vec<i64>>(), &col(|b| b.open), &col(|b| b.high), &col(|b| b.low), &col(|b| b.close)],
            )
            .await?;
        Ok(())
    }

    /// The delayed quote: a point at its own time, and the day's bar until
    /// Cboe's history carries the day.
    async fn read_vix_quote(&self) -> anyhow::Result<()> {
        let v: Value = serde_json::from_str(&self.text(VIX_QUOTE).await?)?;
        let bar = cboe_quote(&v["data"]).ok_or_else(|| anyhow!("no VIX quote in Cboe's answer"))?;
        let client = self.pool.get().await?;
        // A quote unchanged since — a weekend's, a night's — is the same point again.
        if let Some(at) = v["data"]["last_trade_time"].as_str().and_then(eastern_time) {
            client.execute("INSERT INTO index_tick (symbol, at, value) VALUES ('VIX', $1, $2) ON CONFLICT DO NOTHING", &[&at, &bar.close]).await?;
        }
        client
            .execute(
                "INSERT INTO index_bar (symbol, open_time, open, high, low, close, final) VALUES ('VIX', $1, $2, $3, $4, $5, false)
                 ON CONFLICT (symbol, open_time) DO UPDATE SET open = EXCLUDED.open, high = EXCLUDED.high, low = EXCLUDED.low, close = EXCLUDED.close
                 WHERE NOT index_bar.final",
                &[&bar.open_time, &bar.open, &bar.high, &bar.low, &bar.close],
            )
            .await?;
        Ok(())
    }

    /// The series as the symbol search lists them, each with its latest value
    /// and its change over a day.
    pub async fn products(&self) -> Vec<Product> {
        let Ok(client) = self.pool.get().await else { return Vec::new() };
        let mut out = Vec::new();
        for s in &SERIES {
            let quote = match s.source {
                Source::Cap(expr) => {
                    let sql = format!(
                        "SELECT (SELECT {expr} FROM market_cap ORDER BY at DESC LIMIT 1), (SELECT {expr} FROM market_cap WHERE at <= $1 ORDER BY at DESC LIMIT 1)"
                    );
                    client.query_one(&sql, &[&(now_ms() - DAY)]).await.ok().map(|r| (r.get::<_, Option<f64>>(0), r.get::<_, Option<f64>>(1)))
                }
                Source::Quoted => client
                    .query_one(
                        "SELECT (array_agg(close ORDER BY open_time DESC))[1], (array_agg(close ORDER BY open_time DESC))[2] FROM index_bar WHERE symbol = $1",
                        &[&s.symbol],
                    )
                    .await
                    .ok()
                    .map(|r| (r.get::<_, Option<f64>>(0), r.get::<_, Option<f64>>(1))),
                Source::Filed => {
                    let mut days = self.ihsg.bars(Interval::D1, None, None, 2).into_iter().rev().map(|c| c.close);
                    Some((days.next(), days.next()))
                }
                Source::Rate => {
                    let mut days = self.rates.bars(s.symbol, Interval::D1, None, None, 2).into_iter().rev().map(|c| c.close);
                    Some((days.next(), days.next()))
                }
            };
            let (last, before) = quote.unwrap_or((None, None));
            let last = last.map(|v| s.round(v));
            out.push(Product {
                market: format!("{}:{}", Venue::Index.id(), s.symbol),
                venue: Venue::Index.id(),
                symbol: s.symbol.to_string(),
                base: s.symbol.to_string(),
                quote: s.quote.to_string(),
                kind: "index",
                native: None,
                name: Some(s.name.to_string()),
                price_decimals: Some(s.decimals),
                quote_volume_24h: None,
                last_price: last,
                change_pct: last.zip(before).filter(|(_, b)| *b != 0.0).map(|(l, b)| (l / b - 1.0) * 100.0),
                class: Some("index"),
            });
        }
        out
    }
}

/// What CoinGecko's `/global` says, in dollars, and when it says it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cap {
    total: f64,
    btc: f64,
    eth: f64,
    usdt: f64,
    top10: f64,
}

fn market_cap(data: &Value) -> Option<(i64, Cap)> {
    let counted = data["total_market_cap"]["usd"].as_f64().filter(|t| *t > 0.0)?;
    let shares = data["market_cap_percentage"].as_object()?;
    // What CoinGecko counts some hours of the day and not others, taken out whenever it is in.
    let left_out: f64 = NO_COINS.iter().filter_map(|(_, key)| shares.get(*key).and_then(Value::as_f64)).sum::<f64>() * counted / 100.0;
    let total = counted - left_out;
    let part = |coin: &str| shares.get(coin).and_then(Value::as_f64).unwrap_or(0.0) * counted / 100.0;
    let mut largest: Vec<f64> = shares.iter().filter(|(k, _)| NO_COINS.iter().all(|(_, key)| key != k)).filter_map(|(_, v)| v.as_f64()).collect();
    largest.sort_by(|a, b| b.total_cmp(a));
    let top10 = largest.iter().take(10).sum::<f64>() * counted / 100.0;
    let at = data["updated_at"].as_i64().map_or_else(now_ms, |s| s * 1000);
    Some((at, Cap { total, btc: part("btc"), eth: part("eth"), usdt: part("usdt"), top10 }))
}

/// Listed by CoinGecko but no crypto market's: tokenised loans and the like,
/// by their id in `/coins/markets` and their key in `/global`'s shares.
/// Figure's HELOC pool (29 billion) comes and goes from CoinGecko's total
/// through the day: counted, it stepped TOTAL 2% and BTC.D a point.
const NO_COINS: [(&str, &str); 1] = [("figure-heloc", "figr_heloc")];

/// What `/coins/markets` says the 250 largest coins are worth, by the parts
/// CoinGecko's figures are made of.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Coins {
    all: f64,
    btc: f64,
    eth: f64,
    usdt: f64,
    top10: f64,
}

/// The list without Bitcoin, Ether or Tether is no list; a coin listed above
/// Bitcoin's worth is a bad figure of CoinGecko's (one was, at hundreds of
/// trillions, for four minutes) and is left out.
fn coins_of(list: &Value) -> Option<Coins> {
    let list = list.as_array()?;
    let cap = |c: &Value| c["market_cap"].as_f64().filter(|v| *v > 0.0);
    let of = |id: &str| list.iter().find(|c| c["id"] == id).and_then(cap);
    let (btc, eth, usdt) = (of("bitcoin")?, of("ethereum")?, of("tether")?);
    let mut caps: Vec<f64> = list
        .iter()
        .filter(|c| NO_COINS.iter().all(|(id, _)| c["id"] != *id))
        .filter(|c| c["id"] == "bitcoin" || cap(c).is_some_and(|v| v < btc))
        .filter_map(cap)
        .collect();
    caps.sort_by(|a, b| b.total_cmp(a));
    Some(Coins { all: caps.iter().sum(), btc, eth, usdt, top10: caps.iter().take(10).sum() })
}

/// What CoinGecko's figures were to the coins' worth at each of its updates
/// of the last day. Each part of a minute is its coins' worth times the
/// median of these: CoinGecko's level, without its steps — a recount it
/// keeps for a few hours of the day moves no bar.
#[derive(Default)]
struct Scale {
    ratios: VecDeque<(i64, Cap)>,
}

impl Scale {
    fn add(&mut self, at: i64, cap: &Cap, coins: &Coins) {
        if self.ratios.back().is_some_and(|(t, _)| *t >= at) {
            return;
        }
        let r = |figure: f64, worth: f64| if figure > 0.0 && worth > 0.0 { Some(figure / worth) } else { None };
        let (Some(total), Some(btc), Some(eth), Some(usdt), Some(top10)) =
            (r(cap.total, coins.all), r(cap.btc, coins.btc), r(cap.eth, coins.eth), r(cap.usdt, coins.usdt), r(cap.top10, coins.top10))
        else {
            return;
        };
        self.ratios.push_back((at, Cap { total, btc, eth, usdt, top10 }));
        while self.ratios.front().is_some_and(|(t, _)| *t < at - DAY) {
            self.ratios.pop_front();
        }
    }

    fn median(&self) -> Option<Ratios> {
        if self.ratios.is_empty() {
            return None;
        }
        let of = |f: fn(&Cap) -> f64| {
            let mut v: Vec<f64> = self.ratios.iter().map(|(_, c)| f(c)).collect();
            v.sort_by(f64::total_cmp);
            let n = v.len();
            if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
        };
        Some(Ratios(Cap { total: of(|c| c.total), btc: of(|c| c.btc), eth: of(|c| c.eth), usdt: of(|c| c.usdt), top10: of(|c| c.top10) }))
    }
}

/// The median ratios: CoinGecko's figure for each part over its coins' worth.
#[derive(Clone, Copy, Debug)]
struct Ratios(Cap);

impl Ratios {
    fn of(&self, c: &Coins) -> Cap {
        let r = self.0;
        Cap { total: c.all * r.total, btc: c.btc * r.btc, eth: c.eth * r.eth, usdt: c.usdt * r.usdt, top10: c.top10 * r.top10 }
    }
}

/// Whether a part moved further than a minute moves it.
fn out_of_line(last: &Cap, now: &Cap) -> bool {
    let far = |a: f64, b: f64| a > 0.0 && (b / a - 1.0).abs() > STEP_AT_MOST;
    far(last.total, now.total) || far(last.btc, now.btc) || far(last.eth, now.eth) || far(last.usdt, now.usdt) || far(last.top10, now.top10)
}

/// A worth has no session to open: each bar opens where the one before
/// closed, so the days before the recording, one figure each, are bars that
/// move rather than dashes.
fn from_last_close(bars: &mut [(i64, f64, f64, f64, f64)]) {
    for i in 1..bars.len() {
        let close = bars[i - 1].4;
        let b = &mut bars[i];
        b.1 = close;
        b.2 = b.2.max(close);
        b.3 = b.3.min(close);
    }
}

/// The days before `recorded`, each part scaled by what the recording's first
/// figures are to the day they fall in (the last before them, if it is not
/// there): the history meets the recording rather than stepping to it.
fn met(days: Vec<(i64, Cap, f64)>, recorded: i64, (cap, stable): (Cap, Option<f64>)) -> Vec<(i64, Cap, f64)> {
    let Some(&(_, then, then_stable)) = days.iter().filter(|d| d.0 <= recorded).next_back() else { return Vec::new() };
    let ratio = |now: f64, then: f64| if now > 0.0 && then > 0.0 { now / then } else { 1.0 };
    let r = Cap {
        total: ratio(cap.total, then.total),
        btc: ratio(cap.btc, then.btc),
        eth: ratio(cap.eth, then.eth),
        usdt: ratio(cap.usdt, then.usdt),
        top10: 1.0,
    };
    let rs = stable.map_or(1.0, |s| ratio(s, then_stable));
    days.into_iter()
        .filter(|d| d.0 < recorded)
        .map(|(at, c, s)| (at, Cap { total: c.total * r.total, btc: c.btc * r.btc, eth: c.eth * r.eth, usdt: c.usdt * r.usdt, top10: 0.0 }, s * rs))
        .collect()
}

/// CoinMarketCap's daily figures: each day's total worth, and Bitcoin's and
/// Ether's from their shares (Tether's is filled in from DefiLlama).
fn cap_days(v: &Value) -> Vec<(i64, Cap)> {
    let Some(quotes) = v["data"]["quotes"].as_array() else { return Vec::new() };
    quotes
        .iter()
        .filter_map(|q| {
            let at = parse_iso(q["timestamp"].as_str()?.get(..19)?)?;
            let total = q["quote"]["USD"]["total_market_cap"].as_f64().filter(|t| *t > 0.0)?;
            let share = |key: &str| q[key].as_f64().map(|p| p * total / 100.0);
            Some((at, Cap { total, btc: share("btc_dominance")?, eth: share("eth_dominance")?, usdt: 0.0, top10: 0.0 }))
        })
        .collect()
}

/// DefiLlama's stablecoin history: dollars in circulation by day since the epoch.
fn pegged_days(v: &Value) -> HashMap<i64, f64> {
    let Some(days) = v.as_array() else { return HashMap::new() };
    days.iter()
        .filter_map(|d| {
            let at = d["date"].as_str().and_then(|t| t.parse::<i64>().ok()).or_else(|| d["date"].as_i64())?;
            let worth = d["totalCirculatingUSD"]["peggedUSD"].as_f64().filter(|w| *w > 0.0)?;
            Some((at.div_euclid(86_400), worth))
        })
        .collect()
}

#[derive(Debug, PartialEq)]
struct Bar {
    open_time: i64,
    open: f64,
    high: f64,
    low: f64,
    close: f64,
}

/// Days since the epoch of a date in the proleptic Gregorian calendar.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// New York's wall-clock `YYYY-MM-DDTHH:MM:SS` as a moment: Eastern Daylight
/// Time from 2 a.m. on the second Sunday of March to 2 a.m. on the first
/// Sunday of November, Eastern Standard Time otherwise.
fn eastern_time(text: &str) -> Option<i64> {
    let (date, time) = text.get(..19)?.split_once('T')?;
    let mut d = date.split('-').map(|p| p.parse::<i64>().ok());
    let (year, month, day) = (d.next()??, d.next()??, d.next()??);
    let mut t = time.split(':').map(|p| p.parse::<i64>().ok());
    let local = days_from_civil(year, month, day) * DAY + t.next()?? * HOUR + t.next()?? * MINUTE + t.next()?? * 1000;
    let sunday_from = |day: i64| day + (7 - (day + 4).rem_euclid(7)) % 7;
    let summer = (sunday_from(days_from_civil(year, 3, 1)) + 7) * DAY + 2 * HOUR..sunday_from(days_from_civil(year, 11, 1)) * DAY + 2 * HOUR;
    Some(local + if summer.contains(&local) { 4 * HOUR } else { 5 * HOUR })
}

/// `DATE,OPEN,HIGH,LOW,CLOSE` with dates as `MM/DD/YYYY`, oldest first.
fn cboe_history(text: &str) -> Vec<Bar> {
    text.lines()
        .filter_map(|line| {
            let mut cols = line.trim().split(',');
            let mut date = cols.next()?.split('/').map(|p| p.parse::<i64>().ok());
            let (month, day, year) = (date.next()??, date.next()??, date.next()??);
            let mut num = || cols.next()?.parse::<f64>().ok().filter(|v| *v > 0.0);
            Some(Bar { open_time: days_from_civil(year, month, day) * DAY, open: num()?, high: num()?, low: num()?, close: num()? })
        })
        .collect()
}

/// The day's bar from Cboe's delayed quote: its day is the last trade's, as
/// Chicago and New York date it.
fn cboe_quote(data: &Value) -> Option<Bar> {
    let price = data["current_price"].as_f64().filter(|p| *p > 0.0)?;
    let day = data["last_trade_time"].as_str()?.get(..10)?;
    let mut parts = day.split('-').map(|p| p.parse::<i64>().ok());
    let (year, month, date) = (parts.next()??, parts.next()??, parts.next()??);
    let at = |key: &str| data[key].as_f64().filter(|v| *v > 0.0);
    let open = at("open").unwrap_or(price);
    Some(Bar {
        open_time: days_from_civil(year, month, date) * DAY,
        open,
        high: at("high").unwrap_or(price).max(price).max(open),
        low: at("low").unwrap_or(price).min(price).min(open),
        close: price,
    })
}

/// A bar length: so many milliseconds, from an offset; or the calendar month.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Fixed(i64, i64),
    Month,
}

fn step_of(interval: &str) -> Option<Step> {
    let ms = match interval {
        "1m" => MINUTE,
        "5m" => 5 * MINUTE,
        "15m" => 15 * MINUTE,
        "30m" => 30 * MINUTE,
        "1h" => 60 * MINUTE,
        "2h" => 120 * MINUTE,
        "4h" => 240 * MINUTE,
        "6h" => 360 * MINUTE,
        "12h" => 720 * MINUTE,
        "1d" => DAY,
        "1w" => return Some(Step::Fixed(7 * DAY, MONDAY)),
        "1M" => return Some(Step::Month),
        _ => return None,
    };
    Some(Step::Fixed(ms, 0))
}

impl Step {
    /// Roughly how long a bar is, for the span a number of them takes.
    fn span(self) -> i64 {
        match self {
            Step::Fixed(ms, _) => ms,
            Step::Month => 31 * DAY,
        }
    }

    /// SQL for the opening of the bar a moment `at` (in milliseconds) falls in.
    fn opening(self, at: &str) -> String {
        match self {
            Step::Fixed(ms, offset) => format!("(({at} - {offset}) / {ms}) * {ms} + {offset}"),
            Step::Month => format!("(extract(epoch FROM date_trunc('month', to_timestamp({at} / 1000.0) AT TIME ZONE 'UTC')) * 1000)::bigint"),
        }
    }
}

impl Indices {
    /// An index's bars as JSON, `[open time, open, high, low, close, volume]`,
    /// oldest first, the forming one with them — from `start` on when it is
    /// given, else the newest up to `end` — kept until the next write.
    async fn bars(&self, s: &'static Series, interval: &str, start: Option<i64>, end: Option<i64>, limit: i64) -> Result<Bytes, ApiError> {
        let step = step_of(interval).ok_or_else(|| ApiError::bad_request("no such bar length"))?;
        let limit = limit.clamp(1, MAX_BARS);
        // An end at or past the forming bar's opening asks for the latest bars:
        // asked as one, a chart's `end=now` is answered from memory with the rest.
        let end = end.filter(|&e| match step {
            Step::Fixed(ms, offset) => e < (now_ms() - offset).div_euclid(ms) * ms + offset,
            Step::Month => true,
        });
        let key = format!("{}|{interval}|{start:?}|{end:?}|{limit}", s.symbol);
        let generation = self.generation.load(Ordering::Relaxed);
        if let Some((g, body)) = self.answers.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            if *g == generation {
                return Ok(body.clone());
            }
        }
        // The moments the bars asked for can hold: a bar more either side, cut to `limit` below.
        let (from, to) = match (start, end) {
            (Some(start), end) => (start, end.unwrap_or(i64::MAX / 2).min(start + (limit + 1) * step.span())),
            (None, end) => {
                let end = end.unwrap_or_else(now_ms);
                (end - (limit + 1) * step.span(), end + step.span())
            }
        };
        let hourly = match step {
            Step::Fixed(ms, _) => ms >= HOUR && ms % HOUR == 0,
            Step::Month => true,
        };
        let intraday = matches!(step, Step::Fixed(ms, _) if ms < DAY);
        // Bars of points in time — each its first and last value and its
        // extremes — or of shorter bars, which carry their own.
        let points = |table: &str, value: &str, symbol: &str| {
            format!(
                "SELECT b, (array_agg(v ORDER BY at))[1], max(v), min(v), (array_agg(v ORDER BY at DESC))[1]
                 FROM (SELECT {} AS b, at, {value} AS v FROM {table} WHERE at >= $1 AND at < $2 {symbol}) s
                 WHERE v IS NOT NULL GROUP BY b ORDER BY b",
                step.opening("at")
            )
        };
        let rolled = |table: &str| {
            format!(
                "SELECT {} AS b, (array_agg(open ORDER BY open_time))[1], max(high), min(low), (array_agg(close ORDER BY open_time DESC))[1]
                 FROM {table} WHERE symbol = $3 AND open_time >= $1 AND open_time < $2 GROUP BY b ORDER BY b",
                step.opening("open_time")
            )
        };
        if let Source::Filed = s.source {
            let length = Interval::parse(interval).ok_or_else(|| ApiError::bad_request("no such bar length"))?;
            let bars = self.ihsg.bars(length, start, end, limit as usize);
            let bars = bars.iter().map(|c| Value::from(vec![c.open_time as f64, s.round(c.open), s.round(c.high), s.round(c.low), s.round(c.close), c.volume])).collect();
            return Ok(self.answer(key, generation, bars));
        }
        if let Source::Rate = s.source {
            let length = Interval::parse(interval).ok_or_else(|| ApiError::bad_request("no such bar length"))?;
            let bars = self.rates.bars(s.symbol, length, start, end, limit as usize);
            let bars = bars.iter().map(|c| Value::from(vec![c.open_time as f64, s.round(c.open), s.round(c.high), s.round(c.low), s.round(c.close), c.volume])).collect();
            return Ok(self.answer(key, generation, bars));
        }
        let client = self.pool.get().await?;
        let rows = match s.source {
            Source::Cap(_) if hourly => client.query(&rolled("index_hour"), &[&from, &to, &s.symbol]).await?,
            Source::Cap(expr) => client.query(&points("market_cap", expr, ""), &[&from, &to]).await?,
            Source::Quoted if intraday => client.query(&points("index_tick", "value", "AND symbol = $3"), &[&from, &to, &s.symbol]).await?,
            Source::Quoted => client.query(&rolled("index_bar"), &[&from, &to, &s.symbol]).await?,
            Source::Filed | Source::Rate => unreachable!("answered from memory above"),
        };
        let mut ohlc: Vec<(i64, f64, f64, f64, f64)> = rows.iter().map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4))).collect();
        if let Source::Cap(_) = s.source {
            from_last_close(&mut ohlc);
        }
        let mut bars: Vec<Value> = ohlc
            .iter()
            .filter(|b| start.is_none_or(|start| b.0 >= start) && end.is_none_or(|end| b.0 <= end))
            .map(|b| Value::from(vec![b.0 as f64, s.round(b.1), s.round(b.2), s.round(b.3), s.round(b.4), 0.0]))
            .collect();
        let keep = limit as usize;
        if start.is_some() {
            bars.truncate(keep);
        } else if bars.len() > keep {
            bars.drain(..bars.len() - keep);
        }
        Ok(self.answer(key, generation, bars))
    }

    /// `bars` as JSON, kept for the next to ask the same.
    fn answer(&self, key: String, generation: u64, bars: Vec<Value>) -> Bytes {
        // A tree of numbers always serialises.
        let body = Bytes::from(serde_json::to_vec(&Value::Array(bars)).unwrap_or_default());
        let mut answers = self.answers.lock().unwrap_or_else(|e| e.into_inner());
        if answers.len() >= CACHED {
            answers.clear();
        }
        answers.insert(key, (generation, body.clone()));
        body
    }
}

/// An index's bars may be kept a little: they move once a minute at most, so
/// fifteen seconds at Cloudflare's edge (a Cache Rule makes `/api/index/`
/// cacheable there) answers the visitors near it without the trip here, and a
/// browser polling every fifteen asks afresh each time.
fn json(body: Bytes) -> Response {
    ([(header::CONTENT_TYPE, "application/json"), (header::CACHE_CONTROL, "public, max-age=10, s-maxage=15")], body).into_response()
}

#[derive(Deserialize)]
pub struct Ask {
    symbol: String,
    interval: String,
    start: Option<i64>,
    end: Option<i64>,
    limit: Option<i64>,
}

/// `GET /api/index/candles?symbol=TOTAL2&interval=1h&end=&limit=`: an index's
/// bars, as the exchanges answer theirs (see `Indices::bars`).
pub async fn candles(State(state): State<AppState>, Query(ask): Query<Ask>) -> ApiResult<Response> {
    let s = series(&ask.symbol).ok_or_else(|| ApiError::bad_request("no such index"))?;
    // Told to a chart; `latest` answers a watchlist's other indices instead, with none of its bars.
    if matches!(s.source, Source::Filed | Source::Rate) && !matches!(ask.interval.as_str(), "1d" | "1w" | "1M") {
        return Err(ApiError::bad_request(format!("{} has daily bars only: choose 1D or longer", s.symbol)));
    }
    Ok(json(state.indices.bars(s, &ask.interval, ask.start, ask.end, ask.limit.unwrap_or(500)).await?))
}

#[derive(Deserialize)]
pub struct Latest {
    symbols: String,
    interval: String,
}

/// `GET /api/index/latest?symbols=TOTAL,VIX&interval=1d`: each index's last
/// two bars, the forming one last, by symbol — every index a watchlist shows,
/// in one request. A symbol that is no index is left out.
pub async fn latest(State(state): State<AppState>, Query(ask): Query<Latest>) -> ApiResult<Response> {
    let mut body = b"{".to_vec();
    for (i, s) in ask.symbols.split(',').filter_map(series).take(LATEST_AT_MOST).enumerate() {
        let bars = state.indices.bars(s, &ask.interval, None, None, 2).await?;
        if i > 0 {
            body.push(b',');
        }
        body.extend_from_slice(format!("\"{}\":", s.symbol).as_bytes());
        body.extend_from_slice(&bars);
    }
    body.push(b'}');
    Ok(json(Bytes::from(body)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_year_before_reads_coinmarketcap_and_defillama() {
        let caps: Value = serde_json::from_str(
            r#"{"data": {"quotes": [{"timestamp": "2025-12-10T00:00:00.000Z", "btc_dominance": 60.0, "eth_dominance": 10.0,
                "quote": {"USD": {"total_market_cap": 2000.0}}}, {"timestamp": "2025-12-11T00:00:00.000Z", "quote": {"USD": {}}}]}}"#,
        )
        .unwrap();
        let days = cap_days(&caps);
        assert_eq!(days.len(), 1);
        assert_eq!(days[0].0, parse_iso("2025-12-10").unwrap());
        assert_eq!((days[0].1.total, days[0].1.btc, days[0].1.eth), (2000.0, 1200.0, 200.0));
        let pegged: Value = serde_json::from_str(r#"[{"date": "1765324800", "totalCirculatingUSD": {"peggedUSD": 180.5}}, {"date": "1765411200", "totalCirculatingUSD": {}}]"#).unwrap();
        let pegged = pegged_days(&pegged);
        assert_eq!(pegged.get(&(parse_iso("2025-12-10").unwrap() / DAY)), Some(&180.5));
        assert_eq!(pegged.len(), 1);
    }

    #[test]
    fn the_year_before_meets_the_recording() {
        let cap = |total: f64| Cap { total, btc: total / 2.0, eth: total / 10.0, usdt: total / 20.0, top10: 0.0 };
        let days = vec![(0, cap(100.0), 10.0), (DAY, cap(200.0), 20.0), (2 * DAY, cap(400.0), 40.0)];
        let joint = (Cap { total: 300.0, btc: 150.0, eth: 30.0, usdt: 15.0, top10: 1.0 }, Some(30.0));
        let rows = met(days, DAY + HOUR, joint);
        assert_eq!(rows.len(), 2);
        let (at, c, s) = rows[1];
        assert_eq!((at, c.total, c.btc, c.eth, c.usdt, s), (DAY, 300.0, 150.0, 30.0, 15.0, 30.0));
        assert_eq!((rows[0].1.total, rows[0].1.btc, rows[0].2), (150.0, 75.0, 15.0));
    }

    #[test]
    fn a_worth_opens_where_it_last_closed() {
        let mut bars = vec![(0, 5.0, 5.0, 5.0, 5.0), (1, 7.0, 7.0, 7.0, 7.0), (2, 6.0, 6.5, 5.5, 6.0)];
        from_last_close(&mut bars);
        assert_eq!(bars, vec![(0, 5.0, 5.0, 5.0, 5.0), (1, 5.0, 7.0, 5.0, 7.0), (2, 7.0, 7.0, 5.5, 6.0)]);
    }

    #[test]
    fn dates_count_from_the_epoch() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
        assert_eq!(days_from_civil(2026, 10, 16) * DAY, 1_792_108_800_000);
        assert_eq!((days_from_civil(2026, 10, 12) * DAY - MONDAY) % (7 * DAY), 0, "a Monday opens a week");
    }

    #[test]
    fn cboe_s_history_reads_as_daily_bars() {
        let text = "DATE,OPEN,HIGH,LOW,CLOSE\n01/02/1990,17.240000,17.240000,17.240000,17.240000\n10/16/2026,16.020000,22.310000,15.720000,19.990000\n";
        let bars = cboe_history(text);
        assert_eq!(bars.len(), 2, "the header is no bar");
        assert_eq!(bars[1], Bar { open_time: 1_792_108_800_000, open: 16.02, high: 22.31, low: 15.72, close: 19.99 });
    }

    #[test]
    fn the_quote_is_the_day_of_its_last_trade() {
        let data: Value = serde_json::from_str(r#"{"current_price": 19.99, "open": 15.81, "high": 22.31, "low": 15.72, "last_trade_time": "2026-10-16T16:15:01"}"#).unwrap();
        assert_eq!(cboe_quote(&data), Some(Bar { open_time: 1_792_108_800_000, open: 15.81, high: 22.31, low: 15.72, close: 19.99 }));
        let early: Value = serde_json::from_str(r#"{"current_price": 18.5, "open": 0, "high": 0, "low": 0, "last_trade_time": "2026-10-19T03:20:00"}"#).unwrap();
        let bar = cboe_quote(&early).unwrap();
        assert_eq!((bar.open, bar.high, bar.low), (18.5, 18.5, 18.5), "before the open, the price is all of the bar");
    }

    #[test]
    fn coingecko_s_shares_become_dollars() {
        let data: Value = serde_json::from_str(
            r#"{"total_market_cap": {"usd": 2000.0}, "updated_at": 1792235000,
                "market_cap_percentage": {"btc": 60.0, "eth": 10.0, "usdt": 5.0, "bnb": 3.0, "xrp": 2.0, "usdc": 2.0, "sol": 2.0, "trx": 1.0, "doge": 1.0, "steth": 1.0}}"#,
        )
        .unwrap();
        let (at, cap) = market_cap(&data).unwrap();
        assert_eq!(at, 1_792_235_000_000);
        assert_eq!(cap, Cap { total: 2000.0, btc: 1200.0, eth: 200.0, usdt: 100.0, top10: 1740.0 });
        // The hours CoinGecko counts the loan pool in: out of the total and the ten largest.
        let counted: Value = serde_json::from_str(
            r#"{"total_market_cap": {"usd": 2000.0}, "updated_at": 1792235000,
                "market_cap_percentage": {"btc": 60.0, "eth": 10.0, "usdt": 5.0, "figr_heloc": 4.0, "bnb": 3.0, "xrp": 2.0, "usdc": 2.0, "sol": 2.0, "trx": 1.0, "doge": 1.0}}"#,
        )
        .unwrap();
        assert_eq!(market_cap(&counted).unwrap().1, Cap { total: 1920.0, btc: 1200.0, eth: 200.0, usdt: 100.0, top10: 1720.0 });
    }

    #[test]
    fn a_coin_listed_above_bitcoin_is_left_out() {
        let list: Value = serde_json::from_str(
            r#"[{"id": "bitcoin", "market_cap": 1600.0}, {"id": "ethereum", "market_cap": 300.0}, {"id": "tether", "market_cap": 100.0},
                {"id": "dust", "market_cap": null}, {"id": "glitch", "market_cap": 235000000.0}, {"id": "figure-heloc", "market_cap": 29.0}]"#,
        )
        .unwrap();
        assert_eq!(coins_of(&list), Some(Coins { all: 2000.0, btc: 1600.0, eth: 300.0, usdt: 100.0, top10: 2000.0 }));
        let no_tether: Value = serde_json::from_str(r#"[{"id": "bitcoin", "market_cap": 1600.0}, {"id": "ethereum", "market_cap": 300.0}]"#).unwrap();
        assert_eq!(coins_of(&no_tether), None, "a list missing a part is no list");
    }

    #[test]
    fn coingecko_s_recounts_move_no_bar() {
        let coins = Coins { all: 2000.0, btc: 1000.0, eth: 200.0, usdt: 100.0, top10: 1600.0 };
        let figures = |total: f64, btc: f64| Cap { total, btc, eth: 200.0, usdt: 100.0, top10: 1600.0 };
        let mut scale = Scale::default();
        // Most of the day CoinGecko counts the whole at 0.97 of the coins; for a few hours at 0.99.
        for (i, total) in [1940.0, 1940.0, 1980.0, 1940.0, 1980.0, 1940.0, 1940.0].into_iter().enumerate() {
            scale.add(i as i64 * 10 * MINUTE, &figures(total, 1000.0), &coins);
        }
        let cap = scale.median().unwrap().of(&Coins { all: 2200.0, btc: 1100.0, ..coins });
        assert!((cap.total - 2134.0).abs() < 1e-9 && (cap.btc - 1100.0).abs() < 1e-9, "{cap:?}");
        // The same figures again are no new update; a day on, the first are let go.
        scale.add(6 * 10 * MINUTE, &figures(2000.0, 1000.0), &coins);
        assert_eq!(scale.ratios.len(), 7);
        scale.add(DAY + 25 * MINUTE, &figures(1980.0, 1000.0), &coins);
        assert_eq!(scale.ratios.len(), 5);
    }

    #[test]
    fn a_minute_far_from_the_last_is_out_of_line() {
        let last = Cap { total: 1750.0, btc: 968.0, eth: 180.0, usdt: 171.0, top10: 1500.0 };
        assert!(!out_of_line(&last, &Cap { total: 1760.0, btc: 975.0, ..last }));
        assert!(out_of_line(&last, &Cap { total: 237_553.0, ..last }));
        assert!(out_of_line(&last, &Cap { btc: 11.0, ..last }));
    }

    #[test]
    fn new_york_s_clock_reads_as_utc() {
        assert_eq!(eastern_time("2026-10-16T16:15:01"), Some(days_from_civil(2026, 10, 16) * DAY + 20 * HOUR + 15 * MINUTE + 1000), "October: daylight time, four hours behind");
        assert_eq!(eastern_time("2026-12-01T09:30:00"), Some(days_from_civil(2026, 12, 1) * DAY + 14 * HOUR + 30 * MINUTE), "December: standard time, five behind");
        assert_eq!(eastern_time("2026-03-08T01:59:00"), Some(days_from_civil(2026, 3, 8) * DAY + 6 * HOUR + 59 * MINUTE), "just before the clocks go forward");
        assert_eq!(eastern_time("2026-03-08T03:00:00"), Some(days_from_civil(2026, 3, 8) * DAY + 7 * HOUR), "and after");
        assert_eq!(eastern_time("2026-11-01T02:30:00"), Some(days_from_civil(2026, 11, 1) * DAY + 7 * HOUR + 30 * MINUTE), "back on standard time");
        assert_eq!(eastern_time("yesterday"), None);
    }

    #[test]
    fn bars_open_on_their_boundaries() {
        assert_eq!(step_of("4h"), Some(Step::Fixed(4 * 3_600_000, 0)));
        assert_eq!(step_of("1w"), Some(Step::Fixed(7 * DAY, MONDAY)));
        assert_eq!(step_of("3d"), None, "folded by the page from days");
        assert_eq!(Step::Fixed(7 * DAY, MONDAY).opening("at"), format!("((at - {MONDAY}) / {}) * {} + {MONDAY}", 7 * DAY, 7 * DAY));
        assert!(SERIES.iter().all(|s| tradoor_venues::MarketRef::new(Venue::Index, s.symbol).is_some()), "every symbol is a market's");
        assert_eq!(series("BTC_D").unwrap().round(59.30406459), 59.3);
    }
}
