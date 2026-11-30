//! Rule alerts (`tradoor_core::rules`) weighed here at each bar's close, so one
//! fires with no browser open. The page weighs them too while it is open; the
//! trigger is recorded once a bar however many tell it (`alerts::record_rule_trigger`).
//!
//! Nothing here follows a trade. A market's bars at one base interval are kept
//! in memory, read whole once over REST and then, a few seconds after each of
//! that interval's closes, topped up with the last three: one small request a
//! close, shared by every timeframe folded from that base and every alert on
//! it. At a timeframe's close its bars are folded, every study its rules read
//! is worked out once, and each rule is weighed on them.
//!
//! A script alert's script is run again over the bars at each close, under
//! its own step limit (`tradoor_frost_script::ALERT_STEPS`), and fires on its
//! alert(…) calls that held on the newest; the same script with the same
//! settings runs once a market and timeframe however many alerts ask. One
//! that errs or runs too long is stopped with why. Scripts are weighed here
//! on timeframes from `SCRIPT_MIN` up, and count `SCRIPT_WEIGHT` markets each.
//!
//! What the server weighs is bounded: an account's alerts (a browser that has
//! not signed in keeps them in its page), on the exchanges whose history it
//! reads over REST (Binance, Bybit), up to `QUOTA` markets an account, counted
//! over its alerts oldest first: a watchlist alert on 30 markets is 30. The
//! rest run while a page is open, and the alert list says which. Each market
//! of a watchlist alert is weighed as an alert of its own, and fires alone.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::bail;
use tradoor_core::rules::Rule;
use tradoor_core::studies::{compute_study_with, StudyInputs};
use tradoor_core::timeframe::fold;
use tradoor_core::{Candle, ChartTimeframe, Interval};
use tradoor_store::now_ms;
use tradoor_venues::{binance, bybit, Exchange, MarketRef};

use crate::alerts;
use crate::dns::Doh;
use crate::signals::candles_of;
use crate::notify::Notifier;
use crate::telegram;

/// Markets an account's rule alerts have weighed here, a watchlist alert's
/// each counted; the rest run in its page.
pub const QUOTA: usize = 100;
/// The shortest timeframe a script alert is weighed on here: a script is run
/// again over its bars, so 1m scripts run in the page alone.
pub const SCRIPT_MIN_MS: i64 = 5 * 60_000;
/// What a script alert's market counts for against `QUOTA`.
pub const SCRIPT_WEIGHT: usize = 2;
/// Bars of an alert's timeframe a rule is weighed over: as many as the page weighs.
const LOOKBACK: usize = 1000;
/// Base bars kept a market at most, for a timeframe folded from many.
const MAX_BASE: usize = 6000;
/// After a base bar closes, how long before it is read: the exchange's REST has it by then.
const SETTLE_MS: i64 = 3_000;
/// A bar that closed longer ago than this is not told: a restart does not wake old news.
const STALE_MS: i64 = 10 * 60_000;
/// After a failed read, how long before the next.
const RETRY_MS: i64 = 30_000;
/// Markets and base intervals kept at once, whatever the alerts ask.
const MAX_SERIES: usize = 400;
/// Reads in flight at once: a watchlist's markets close together.
const READS_AT_ONCE: usize = 8;
const TICK: Duration = Duration::from_secs(2);
const REFRESH_MS: i64 = 15_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Watched {
    pub id: i64,
    pub owner: String,
    /// The market weighed: the alert's, or one of its watchlist's.
    pub market: String,
    /// Whether it is one market of a watchlist alert, fired by its market.
    pub watchlist: bool,
    /// A rule alert's rule; empty for a script alert.
    pub rule: String,
    /// A script alert's script: its name, text and settings.
    pub script: Option<Script>,
    pub timeframe: String,
    pub created_at: i64,
    pub last_bar: Option<i64>,
}

/// Whether the server reads this market's history: Binance's and Bybit's.
pub fn readable(market: &str) -> bool {
    MarketRef::parse(market).is_some_and(|m| matches!(m.venue.exchange(), Exchange::Binance | Exchange::Bybit))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Script {
    pub name: String,
    pub source: String,
    pub inputs: Vec<f64>,
}

/// An active alert weighed at closes, as the quota sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    pub id: i64,
    pub markets: Vec<String>,
    pub script: bool,
    pub timeframe: String,
}

impl Asked {
    /// From an alert row (`alerts::COLUMNS`).
    pub fn of(r: &tokio_postgres::Row) -> Self {
        Self { id: r.get(0), markets: alerts::markets(r), script: r.get::<_, String>(2) == "script", timeframe: r.get::<_, Option<String>>(12).unwrap_or_default() }
    }
}

/// Which markets of one owner's active alerts weighed at closes, oldest first,
/// the server weighs: none unless they are an account; then each alert's
/// markets it reads while they fit in `QUOTA`, a script's counted
/// `SCRIPT_WEIGHT` each and only from `SCRIPT_MIN_MS` up. An alert whose
/// markets do not all fit is left to the page whole, and a later, smaller one
/// may fit.
pub fn served(alerts: &[Asked], account: bool) -> HashMap<i64, Vec<String>> {
    let mut out = HashMap::new();
    if !account {
        return out;
    }
    let mut used = 0;
    for a in alerts {
        if a.script && !ChartTimeframe::parse(&a.timeframe).is_some_and(|tf| tf.approx_ms() >= SCRIPT_MIN_MS) {
            continue;
        }
        let mine: Vec<String> = a.markets.iter().filter(|m| readable(m)).cloned().collect();
        let cost = mine.len() * if a.script { SCRIPT_WEIGHT } else { 1 };
        if mine.is_empty() || used + cost > QUOTA {
            continue;
        }
        used += cost;
        out.insert(a.id, mine);
    }
    out
}

/// A market's bars at one base interval, oldest first.
#[derive(Default)]
struct Series {
    bars: Vec<Candle>,
    /// How many the alerts on it need.
    need: usize,
    /// Read whole for `need`: from then on only topped up. A market with less
    /// history than asked is not read whole again at every close.
    warmed: usize,
    /// When it is next read.
    due: i64,
}

/// The base interval's own timeframe, for when its bars close.
fn base_frame(interval: Interval) -> ChartTimeframe {
    ChartTimeframe::parse(interval.as_str()).expect("every interval is a timeframe")
}

/// Bars at the base needed for `LOOKBACK` bars of `tf`.
fn base_need(tf: ChartTimeframe) -> usize {
    let per = (tf.approx_ms() / tf.source().interval.ms().unwrap_or(tf.approx_ms()).max(1)).max(1) as usize;
    (LOOKBACK * per + per).min(MAX_BASE)
}

/// `fresh` laid over `bars` by open time: a bar read again replaces the one held.
fn merge(bars: &mut Vec<Candle>, fresh: Vec<Candle>, keep: usize) {
    for c in fresh {
        match bars.binary_search_by_key(&c.open_time, |b| b.open_time) {
            Ok(i) => bars[i] = c,
            Err(i) => bars.insert(i, c),
        }
    }
    if bars.len() > keep {
        bars.drain(..bars.len() - keep);
    }
}

pub fn start(pool: deadpool_postgres::Pool, doh: &Arc<Doh>, notify: Option<Arc<Notifier>>) {
    let http = reqwest::Client::builder().dns_resolver(doh.resolver()).timeout(Duration::from_secs(20)).build().unwrap_or_default();
    tokio::spawn(run(pool, http, notify));
}

async fn read(pool: &deadpool_postgres::Pool) -> anyhow::Result<Vec<Watched>> {
    let client = pool.get().await?;
    let rows = client
        .query(
            "SELECT a.id, a.owner, a.market, a.rule, a.timeframe, a.created_at, a.last_bar, a.markets, a.repeat, a.condition, a.script_name, a.source, a.inputs FROM alert a
             WHERE a.active AND a.timeframe IS NOT NULL
               AND ((a.condition = 'rule' AND a.rule IS NOT NULL) OR (a.condition = 'script' AND a.source IS NOT NULL))
               AND EXISTS (SELECT 1 FROM account c WHERE c.owner = a.owner)
             ORDER BY a.owner, a.id",
            &[],
        )
        .await?;
    // A watchlist market's newest firing: a bar not after it is not weighed, and
    // a market of an alert running once that has fired is done.
    let fired = client
        .query(
            "SELECT f.alert_id, f.market, max(f.bar) FROM alert_fired f JOIN alert a ON a.id = f.alert_id WHERE a.active AND a.markets IS NOT NULL GROUP BY f.alert_id, f.market",
            &[],
        )
        .await?;
    let fired: HashMap<(i64, String), i64> = fired.iter().map(|r| ((r.get(0), r.get(1)), r.get(2))).collect();
    let mut by_owner: HashMap<String, Vec<Asked>> = HashMap::new();
    for r in &rows {
        let markets: Vec<String> = r.get::<_, Option<Vec<String>>>(7).unwrap_or_else(|| vec![r.get(2)]);
        by_owner.entry(r.get(1)).or_default().push(Asked { id: r.get(0), markets, script: r.get::<_, String>(9) == "script", timeframe: r.get(4) });
    }
    let keep: HashMap<i64, Vec<String>> = by_owner.values().flat_map(|list| served(list, true)).collect();
    let mut out = Vec::new();
    for r in &rows {
        let id: i64 = r.get(0);
        let Some(markets) = keep.get(&id) else { continue };
        let watchlist = r.get::<_, Option<Vec<String>>>(7).is_some();
        let repeat: bool = r.get(8);
        for market in markets {
            let done = fired.get(&(id, market.clone())).copied();
            if watchlist && !repeat && done.is_some() {
                continue;
            }
            out.push(Watched {
                id,
                owner: r.get(1),
                market: market.clone(),
                watchlist,
                rule: r.get::<_, Option<String>>(3).unwrap_or_default(),
                script: r.get::<_, Option<String>>(11).map(|source| Script { name: r.get::<_, Option<String>>(10).unwrap_or_default(), source, inputs: r.get::<_, Option<Vec<f64>>>(12).unwrap_or_default() }),
                timeframe: r.get(4),
                created_at: r.get(5),
                last_bar: r.get::<_, Option<i64>>(6).max(done),
            });
        }
    }
    Ok(out)
}

/// A market's bars at `interval`, `limit` of them ending at `end` (or now), oldest first.
async fn fetch(http: &reqwest::Client, market: &MarketRef, interval: Interval, end: Option<i64>, limit: u32) -> anyhow::Result<Vec<Candle>> {
    let exchange = market.venue.exchange();
    let url = match exchange {
        Exchange::Binance => binance::klines_url(binance::default_rest(market.venue), market, interval, None, end, limit),
        Exchange::Bybit => bybit::klines_url(bybit::REST, market, interval, None, end, limit),
        _ => bail!("{} history is not read here", market.venue.id()),
    };
    let resp = http.get(&url).send().await?;
    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        bail!("{status} from {url}");
    }
    let klines = if exchange == Exchange::Binance { binance::parse_klines(&body)? } else { bybit::parse_klines(&body)? };
    let (mut candles, taker) = candles_of(&klines)?;
    if let Some(taker) = taker {
        for (c, t) in candles.iter_mut().zip(taker) {
            c.taker_buy = Some(t);
        }
    }
    Ok(candles)
}

/// The series read whole when it holds too few, else its last three bars.
async fn top_up(http: &reqwest::Client, market: &str, interval: Interval, series: &mut Series) -> anyhow::Result<()> {
    let m = MarketRef::parse(market).ok_or_else(|| anyhow::anyhow!("{market} is not a market"))?;
    if series.warmed >= series.need {
        let fresh = fetch(http, &m, interval, None, 3).await?;
        merge(&mut series.bars, fresh, series.need);
        return Ok(());
    }
    let page = if m.venue.exchange() == Exchange::Binance { binance::max_klines(m.venue) } else { 1000 };
    let mut bars = fetch(http, &m, interval, None, page).await?;
    // Back a page at a time, while the exchange has more.
    while bars.len() < series.need {
        let Some(oldest) = bars.first().map(|c| c.open_time) else { break };
        let older = fetch(http, &m, interval, Some(oldest - 1), page).await?;
        if older.is_empty() {
            break;
        }
        let n = older.len();
        merge(&mut bars, older, usize::MAX);
        if n < page as usize {
            break;
        }
    }
    let keep = series.need;
    series.bars.clear();
    merge(&mut series.bars, bars, keep);
    series.warmed = keep;
    Ok(())
}

/// How many decimals a price near `close` is written with, for a script's `price(x)` and `tick`.
fn decimals_of(close: f64) -> u8 {
    match close.abs() {
        c if c >= 1000.0 => 2,
        c if c >= 10.0 => 3,
        c if c >= 1.0 => 4,
        c if c >= 0.01 => 6,
        _ => 8,
    }
}

/// What a script run on `bars` says of its newest bar: the texts of the
/// alert(…) calls that held there, a line each (`Some` though empty when they
/// give none), `None` where none held, or why it could not run.
pub fn run_script(bars: &[Candle], script: &Script) -> Result<Option<String>, String> {
    let col = |f: fn(&Candle) -> f64| bars.iter().map(f).collect::<Vec<f64>>();
    let (time, open, high, low, close, volume) = (col(|c| c.open_time as f64), col(|c| c.open), col(|c| c.high), col(|c| c.low), col(|c| c.close), col(|c| c.volume));
    let buy = col(|c| c.taker_buy.unwrap_or(-1.0));
    let decimals = decimals_of(close.last().copied().unwrap_or(1.0));
    let given = tradoor_frost_script::Bars { time: &time, open: &open, high: &high, low: &low, close: &close, volume: &volume, buy: &buy, others: &[] };
    let out = tradoor_frost_script::run_alerts(&script.source, &script.inputs, &given, decimals, tradoor_frost_script::ALERT_STEPS).map_err(|e| e.to_string())?;
    let held: Vec<String> = out.alerts.into_iter().filter_map(|a| a.text).collect();
    Ok((!held.is_empty()).then(|| held.iter().map(|t| t.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n")))
}

/// Each script run on the newest closed bar of `bars`, the same script with the
/// same settings once: by id, what it said (see `run_script`).
pub fn weigh_scripts(bars: &[Candle], scripts: &[(i64, Script)]) -> Vec<(i64, Result<Option<String>, String>)> {
    let mut runs: Vec<(&Script, Result<Option<String>, String>)> = Vec::new();
    scripts
        .iter()
        .map(|(id, s)| {
            let got = match runs.iter().find(|(r, _)| r.source == s.source && r.inputs == s.inputs) {
                Some((_, got)) => got.clone(),
                None => {
                    let got = run_script(bars, s);
                    runs.push((s, got.clone()));
                    got
                }
            };
            (*id, got)
        })
        .collect()
}

/// Each rule weighed on the newest closed bar of `bars`, the studies they read
/// worked out once: the ids that fired.
pub fn weigh(bars: &[Candle], rules: &[(i64, String)]) -> Vec<i64> {
    let parsed: Vec<(i64, Rule)> = rules.iter().filter_map(|(id, r)| Rule::parse(r).ok().map(|r| (*id, r))).collect();
    let mut specs = Vec::new();
    for (_, rule) in &parsed {
        for spec in rule.studies() {
            if !specs.contains(&spec) {
                specs.push(spec);
            }
        }
    }
    let studies: Vec<_> = specs.iter().map(|s| compute_study_with(s, bars, &StudyInputs::default())).collect();
    parsed.iter().filter(|(_, rule)| rule.evaluate(bars, &studies).is_ok_and(|f| f.last() == Some(&true))).map(|(id, _)| *id).collect()
}

async fn run(pool: deadpool_postgres::Pool, http: reqwest::Client, notify: Option<Arc<Notifier>>) {
    // A moment after a start for the database.
    tokio::time::sleep(Duration::from_secs(10)).await;
    let mut alerts: Vec<Watched> = Vec::new();
    let mut read_at = 0;
    let mut series: HashMap<(String, Interval), Series> = HashMap::new();
    // The newest closed bar weighed, a market and timeframe.
    let mut weighed: HashMap<(String, String), i64> = HashMap::new();
    loop {
        let now = now_ms();
        if now - read_at >= REFRESH_MS {
            match read(&pool).await {
                Ok(list) => {
                    if list.len() != alerts.len() {
                        tracing::info!(alerts = list.len(), "weighing rule alerts");
                    }
                    alerts = list;
                    read_at = now;
                }
                Err(e) => tracing::warn!(error = %e, "reading rule alerts"),
            }
        }

        // The series the alerts need, each as deep as its deepest timeframe asks.
        let mut need: HashMap<(String, Interval), usize> = HashMap::new();
        for a in &alerts {
            let Some(tf) = ChartTimeframe::parse(&a.timeframe) else { continue };
            let n = need.entry((a.market.clone(), tf.source().interval)).or_default();
            *n = (*n).max(base_need(tf));
        }
        series.retain(|k, _| need.contains_key(k));
        weighed.retain(|(m, tf), _| alerts.iter().any(|a| &a.market == m && &a.timeframe == tf));
        for (key, n) in need.into_iter().take(MAX_SERIES) {
            series.entry(key).or_default().need = n;
        }

        // Read what is due, a few at once, then weigh the timeframes on what was read.
        let mut read_now: Vec<(String, Interval)> = Vec::new();
        let due: Vec<(String, Interval)> = series.iter().filter(|(_, s)| s.due <= now).map(|(k, _)| k.clone()).collect();
        for batch in due.chunks(READS_AT_ONCE) {
            let mut taken: Vec<((String, Interval), Series)> = batch.iter().map(|k| (k.clone(), series.remove(k).unwrap_or_default())).collect();
            let results = futures_util::future::join_all(taken.iter_mut().map(|((market, interval), s)| top_up(&http, market, *interval, s))).await;
            for (((market, interval), mut s), result) in taken.into_iter().zip(results) {
                match result {
                    Ok(()) => {
                        let frame = base_frame(interval);
                        s.due = frame.end(frame.align(now_ms())) + SETTLE_MS;
                        read_now.push((market.clone(), interval));
                    }
                    Err(e) => {
                        tracing::warn!(market = %market, interval = interval.as_str(), error = %e, "reading bars for rule alerts");
                        s.due = now + RETRY_MS;
                    }
                }
                series.insert((market, interval), s);
            }
        }

        let mut told: HashMap<String, Vec<telegram::RuleFired>> = HashMap::new();
        for (market, interval) in read_now {
            let Some(s) = series.get(&(market.clone(), interval)) else { continue };
            let mut frames: Vec<&str> = alerts.iter().filter(|a| a.market == market && ChartTimeframe::parse(&a.timeframe).is_some_and(|t| t.source().interval == interval)).map(|a| a.timeframe.as_str()).collect();
            frames.sort_unstable();
            frames.dedup();
            for name in frames {
                let Some(tf) = ChartTimeframe::parse(name) else { continue };
                let now = now_ms();
                let mut closed = fold(&s.bars, tf, now);
                let Some(last) = closed.last().copied() else { continue };
                let key = (market.clone(), name.to_string());
                if weighed.get(&key).is_some_and(|&t| t >= last.open_time) {
                    continue;
                }
                weighed.insert(key, last.open_time);
                let closed_at = tf.end(last.open_time);
                if now - closed_at > STALE_MS {
                    continue;
                }
                if closed.len() > LOOKBACK {
                    closed.drain(..closed.len() - LOOKBACK);
                }
                let due: Vec<&Watched> = alerts.iter().filter(|a| a.market == market && a.timeframe == name && a.created_at < closed_at && a.last_bar.is_none_or(|b| b < last.open_time)).collect();
                let rules: Vec<(i64, String)> = due.iter().filter(|a| a.script.is_none()).map(|a| (a.id, a.rule.clone())).collect();
                let scripts: Vec<(i64, Script)> = due.iter().filter_map(|a| a.script.clone().map(|s| (a.id, s))).collect();
                if rules.is_empty() && scripts.is_empty() {
                    continue;
                }
                let (fired, ran) = match tokio::task::spawn_blocking(move || (weigh(&closed, &rules), weigh_scripts(&closed, &scripts))).await {
                    Ok(f) => f,
                    Err(e) => {
                        tracing::warn!(error = %e, "weighing rule alerts");
                        continue;
                    }
                };
                let mut fired: Vec<(i64, Option<String>)> = fired.into_iter().map(|id| (id, None)).collect();
                for (id, got) in ran {
                    match got {
                        Ok(Some(text)) => fired.push((id, Some(text))),
                        Ok(None) => {}
                        Err(why) => {
                            tracing::info!(alert = id, market = %market, error = %why, "script alert stopped");
                            if let Ok(client) = pool.get().await {
                                let _ = alerts::record_error(&client, id, &why).await;
                            }
                            read_at = 0;
                        }
                    }
                }
                for (id, text) in fired {
                    let Some(a) = alerts.iter().find(|a| a.id == id && a.market == market) else { continue };
                    let text = text.filter(|t| !t.is_empty());
                    match record(&pool, a, last.close, last.open_time, text.as_deref()).await {
                        Ok(Some(row)) => {
                            tracing::info!(alert = id, market = %market, timeframe = name, "rule alert fired");
                            told.entry(a.owner.clone()).or_default().push(telegram::RuleFired {
                                market: market.clone(),
                                title: a.script.as_ref().map_or_else(|| alerts::rule_title(Some(&a.rule)).unwrap_or_default(), |s| s.name.clone()),
                                timeframe: name.to_string(),
                                close: last.close,
                                message: telegram::joined(text.as_deref(), row.get::<_, Option<String>>(4).as_deref()),
                            });
                        }
                        Ok(None) => {}
                        Err(e) => tracing::warn!(alert = id, error = %e, "recording a rule alert"),
                    }
                }
            }
        }
        if !told.is_empty() {
            // Taken again at once: a fired alert may have stopped, or moved its last bar.
            read_at = 0;
        }
        if let Some(t) = notify.as_ref() {
            let at = now_ms();
            for (owner, fired) in told {
                t.send_to_owner(&owner, |offset| telegram::rule_batch_text(&fired, at, offset)).await;
            }
        }
        tokio::time::sleep(TICK).await;
    }
}

async fn record(pool: &deadpool_postgres::Pool, a: &Watched, close: f64, bar: i64, text: Option<&str>) -> anyhow::Result<Option<tokio_postgres::Row>> {
    let client = pool.get().await?;
    let market = a.watchlist.then_some(a.market.as_str());
    Ok(alerts::record_rule_trigger(&client, &a.owner, a.id, market, close, bar, now_ms(), text).await?.map(|(row, _)| row))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_has_its_oldest_markets_read_here_weighed() {
        let one = |m: &str| vec![m.to_string()];
        let many = |n: usize| (0..n).map(|i| format!("binance-perp:C{i}USDT")).collect::<Vec<_>>();
        let asked = |id: i64, markets: Vec<String>| Asked { id, markets, script: false, timeframe: "1h".into() };
        let mut list: Vec<Asked> = (1..=QUOTA as i64 + 5).map(|i| asked(i, one(if i == 2 { "kraken-spot:BTCUSD" } else { "binance-perp:BTCUSDT" }))).collect();
        let got = served(&list, true);
        assert_eq!(got.len(), QUOTA);
        assert!(!got.contains_key(&2), "kraken's history is the page's to read");
        assert!(got.contains_key(&(QUOTA as i64 + 1)) && !got.contains_key(&(QUOTA as i64 + 2)), "the oldest on markets read here");
        assert!(served(&list, false).is_empty(), "a browser that has not signed in keeps them in its page");

        // A watchlist counts its markets, those read here only.
        list.truncate(3);
        let mut mixed = many(QUOTA - 3);
        mixed.push("okx-perp:BTCUSDT".into());
        list.push(asked(4, mixed));
        list.push(asked(5, many(2)));
        list.push(asked(6, one("binance-perp:ETHUSDT")));
        let got = served(&list, true);
        assert_eq!(got[&4].len(), QUOTA - 3, "okx's market is left to the page");
        assert!(!got.contains_key(&5), "two more markets do not fit");
        assert!(got.contains_key(&6), "one more does");

        // A script counts twice, and only from 5m up.
        let script = |id: i64, n: usize, tf: &str| Asked { id, markets: many(n), script: true, timeframe: tf.into() };
        let got = served(&[script(1, 3, "1m"), script(2, QUOTA / SCRIPT_WEIGHT, "5m"), script(3, 1, "1h"), asked(4, one("binance-perp:BTCUSDT"))], true);
        assert!(!got.contains_key(&1), "a 1m script runs in the page");
        assert_eq!(got[&2].len(), QUOTA / SCRIPT_WEIGHT);
        assert!(!got.contains_key(&3) && !got.contains_key(&4), "the quota is spent");
        assert!(readable("bybit-spot:ETHUSDT") && readable("binance-spot:ETHUSDT") && !readable("okx-perp:BTCUSDT"));
    }

    #[test]
    fn bars_read_again_replace_those_held() {
        let bar = |t: i64, c: f64| Candle { open_time: t, open: c, high: c, low: c, close: c, volume: 1.0, quote_volume: None, taker_buy: None };
        let mut bars = vec![bar(1, 1.0), bar(2, 2.0), bar(3, 3.0)];
        merge(&mut bars, vec![bar(3, 3.5), bar(4, 4.0)], 3);
        assert_eq!(bars.iter().map(|b| (b.open_time, b.close)).collect::<Vec<_>>(), [(2, 2.0), (3, 3.5), (4, 4.0)]);
    }

    #[test]
    fn a_timeframe_folded_from_many_asks_for_as_many_base_bars() {
        assert_eq!(base_need(ChartTimeframe::parse("1h").unwrap()), LOOKBACK + 1);
        assert_eq!(base_need(ChartTimeframe::parse("3h").unwrap()), 3 * LOOKBACK + 3);
        assert_eq!(base_need(ChartTimeframe::parse("7m").unwrap()), MAX_BASE);
    }

    #[test]
    fn each_rule_is_weighed_on_the_newest_closed_bar() {
        let closes = [10.0, 12.0, 9.0, 8.0, 11.0];
        let bars: Vec<Candle> = closes.iter().enumerate().map(|(i, &c)| Candle { open_time: i as i64, open: c, high: c, low: c, close: c, volume: 1.0, quote_volume: None, taker_buy: None }).collect();
        let rules = vec![(1, "close crossing_up 10".to_string()), (2, "close less 9".to_string()), (3, "nonsense".to_string()), (4, "close greater 10.5 & rsi:2/rsi greater 0".to_string())];
        assert_eq!(weigh(&bars, &rules), [1, 4]);
    }

    #[test]
    fn a_script_alert_says_what_its_alerts_held_on_the_newest_bar_and_why_it_cannot_run() {
        let bars: Vec<Candle> = [10.0, 12.0, 9.0, 8.0, 11.0].iter().enumerate().map(|(i, &c)| Candle { open_time: i as i64 * 60_000, open: c, high: c, low: c, close: c, volume: 1.0, quote_volume: None, taker_buy: None }).collect();
        let script = |source: &str| Script { name: "S".into(), source: source.into(), inputs: vec![] };
        assert_eq!(run_script(&bars, &script("alert(close > close[1], \"Up \" + str(close))\nalert(close > 100, \"Never\")")), Ok(Some("Up 11".into())));
        assert_eq!(run_script(&bars, &script("alert(close < close[1], \"Down\")")), Ok(None), "it held before, not on the newest");
        assert_eq!(run_script(&bars, &script("alert(close > 0)")), Ok(Some(String::new())), "held, with no text");
        assert!(run_script(&bars, &script("alert(close(\"okx-spot\") > 0)")).unwrap_err().contains("its own market"));
        let heavy = script("s = 0\nfor i = 0 to 9999 {\n  for j = 0 to 999 {\n    s = s + j\n  }\n}\nalert(s > 0)");
        assert!(run_script(&bars, &heavy).unwrap_err().contains("too long"));
        let same = weigh_scripts(&bars, &[(1, script("alert(close > 10)")), (2, script("alert(close > 10)")), (3, script("alert(close > 99)"))]);
        assert_eq!(same, [(1, Ok(Some(String::new()))), (2, Ok(Some(String::new()))), (3, Ok(None))]);
    }
}
