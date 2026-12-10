//! Hyperliquid's liquidations, which it does not stream (see
//! `tradoor_venues::hyperliquid`): one socket for the followed coins' trades
//! and the liquidator vault's fills, and a few questions a minute about the
//! largest takers.
//!
//! Kept light on purpose. Only orders of `CHECK_USD` and up are asked about,
//! the largest first, at most `CHECKS_A_MINUTE` a minute — a third of what
//! Hyperliquid allows one address — and an order not asked about within a
//! minute is let go. Small liquidations are missed; the large ones that move a
//! market are not.

use tradoor_limits::Limited;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::time::{sleep, sleep_until, Instant};
use tokio_tungstenite::tungstenite::Message;
use tradoor_venues::hyperliquid::{self, TakerOrder, LIQUIDATION_VENUE};

use crate::liquidations::{coin_of, Collector, Hit};

const SOCKET: &str = "wss://api.hyperliquid.xyz/ws";
/// The smallest order asked about, in dollars.
const CHECK_USD: f64 = 10_000.0;
/// Questions a minute: each weighs about 20 of the 1,200 an address may spend.
const CHECKS_A_MINUTE: usize = 20;
/// How long an order's fills are gathered, and its account's fills given to
/// settle, before it is asked about.
const SETTLE: Duration = Duration::from_secs(2);
/// An order still waiting after this is dropped.
const STALE: Duration = Duration::from_secs(60);
/// Hyperliquid closes a socket quiet for a minute.
const PING: Duration = Duration::from_secs(30);
const SILENCE: Duration = Duration::from_secs(120);
const RETRY_SECS: [u64; 5] = [1, 3, 5, 10, 30];
/// How often what was asked and found is logged.
const REPORT: Duration = Duration::from_secs(600);

type Tx = tokio::sync::mpsc::Sender<(String, Hit)>;

/// Keeps Hyperliquid followed for as long as the writer is there.
pub async fn follow(collector: Arc<Collector>, tx: Tx) {
    let mut attempt = 0;
    while !tx.is_closed() {
        collector.set(LIQUIDATION_VENUE, "connecting", None);
        let started = Instant::now();
        let error = match session(&collector, &tx).await {
            Ok(()) => "the exchange closed the connection".to_string(),
            Err(e) => e.to_string(),
        };
        tracing::warn!(venue = LIQUIDATION_VENUE, error = %error, "liquidation stream lost");
        collector.set(LIQUIDATION_VENUE, "retrying", Some(error));
        if started.elapsed() > STALE {
            attempt = 0;
        }
        sleep(Duration::from_secs(RETRY_SECS[attempt.min(RETRY_SECS.len() - 1)])).await;
        attempt += 1;
    }
}

/// Passes a hit on as the other exchanges' are, to the ticker it belongs to.
async fn pass(collector: &Collector, tx: &Tx, hit: Hit) {
    let Some(ticker) = collector.tickers.iter().find(|t| coin_of(t) == hit.symbol) else { return };
    let _ = collector.live.send((ticker.clone(), hit.clone()));
    let _ = tx.send((ticker.clone(), hit)).await;
}

async fn session(collector: &Arc<Collector>, tx: &Tx) -> anyhow::Result<()> {
    // Hyperliquid resets the socket on a coin it does not list (XAU), so
    // only those it lists are asked for, looked up on every connection.
    let listed = listed(collector).await?;
    let mut coins: Vec<&str> = collector.tickers.iter().map(|t| coin_of(t)).filter(|c| listed.iter().any(|l| l == c)).collect();
    coins.sort_unstable();
    coins.dedup();
    let connect = collector.connect_ws(SOCKET);
    let mut ws = tokio::time::timeout(Duration::from_secs(15), connect).await.map_err(|_| anyhow::anyhow!("connecting timed out"))??;
    for frame in hyperliquid::liquidation_subscribe(&coins) {
        ws.send(Message::text(frame)).await?;
    }
    collector.set(LIQUIDATION_VENUE, "connected", None);

    // Orders gathering their fills, and those ready to be asked about.
    let mut gathering: HashMap<(String, String, i64), (f64, Instant)> = HashMap::new();
    let mut ready: Vec<(TakerOrder, Instant)> = Vec::new();
    let mut asked: Vec<Instant> = Vec::new();
    let mut heard = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut ping = tokio::time::interval(PING);
    let mut report = tokio::time::interval(REPORT);
    report.tick().await;
    // Liquidations found and questions that failed, since the last report.
    let found = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let failed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut checked = 0;
    loop {
        tokio::select! {
            frame = ws.next() => {
                let Some(frame) = frame else { return Ok(()) };
                heard = Instant::now();
                let Message::Text(text) = frame? else { continue };
                let Ok(value) = serde_json::from_str::<Value>(&text) else { continue };
                if value["channel"] == "userFills" {
                    for hit in hyperliquid::liquidation_hits(&value, false) {
                        pass(collector, tx, hit).await;
                    }
                    continue;
                }
                for o in hyperliquid::taker_orders(&value) {
                    gathering.entry((o.coin, o.taker, o.time)).or_insert((0.0, Instant::now())).0 += o.usd;
                }
            }
            _ = tick.tick() => {
                let now = Instant::now();
                gathering.retain(|(coin, taker, time), (usd, since)| {
                    if now.duration_since(*since) < SETTLE {
                        return true;
                    }
                    if *usd >= CHECK_USD {
                        ready.push((TakerOrder { coin: coin.clone(), taker: taker.clone(), time: *time, usd: *usd }, *since));
                    }
                    false
                });
                ready.retain(|(_, since)| now.duration_since(*since) < STALE);
                asked.retain(|at| now.duration_since(*at) < Duration::from_secs(60));
                // Largest last, to be taken first.
                ready.sort_by(|a, b| a.0.usd.total_cmp(&b.0.usd));
                while asked.len() < CHECKS_A_MINUTE {
                    let Some((order, _)) = ready.pop() else { break };
                    asked.push(now);
                    checked += 1;
                    let (collector, tx, found, failed) = (collector.clone(), tx.clone(), found.clone(), failed.clone());
                    tokio::spawn(async move {
                        match ask(&collector, &order).await {
                            Ok(hits) => {
                                found.fetch_add(hits.len(), std::sync::atomic::Ordering::Relaxed);
                                for hit in hits {
                                    pass(&collector, &tx, hit).await;
                                }
                            }
                            Err(e) => {
                                failed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                tracing::debug!(error = %e, "asking hyperliquid for fills");
                            }
                        }
                    });
                }
            }
            _ = ping.tick() => ws.send(Message::text("{\"method\":\"ping\"}")).await?,
            _ = report.tick() => {
                let found = found.swap(0, std::sync::atomic::Ordering::Relaxed);
                let failed = failed.swap(0, std::sync::atomic::Ordering::Relaxed);
                tracing::info!(venue = LIQUIDATION_VENUE, checked, found, failed, minutes = REPORT.as_secs() / 60, "liquidations asked after");
                checked = 0;
            }
            () = sleep_until(heard + SILENCE) => anyhow::bail!("nothing heard for {} seconds", SILENCE.as_secs()),
        }
    }
}

/// The taker's fills at that moment, and the liquidation among them, if any.
async fn ask(collector: &Collector, order: &TakerOrder) -> anyhow::Result<Vec<Hit>> {
    let http = collector.http().ok_or_else(|| anyhow::anyhow!("no http client"))?;
    let body = http.post(hyperliquid::INFO).header("content-type", "application/json").body(hyperliquid::fills_at(&order.taker, order.time)).send_limited().await?.error_for_status()?.text().await?;
    let fills: Value = serde_json::from_str(&body)?;
    Ok(hyperliquid::liquidation_hits(&fills, true).into_iter().filter(|h| h.symbol == order.coin).collect())
}

/// The coins Hyperliquid lists, by its own names.
async fn listed(collector: &Collector) -> anyhow::Result<Vec<String>> {
    let http = collector.http().ok_or_else(|| anyhow::anyhow!("no http client"))?;
    let body = http.post(hyperliquid::INFO).header("content-type", "application/json").body(r#"{"type":"meta"}"#).send_limited().await?.error_for_status()?.text().await?;
    let meta: Value = serde_json::from_str(&body)?;
    Ok(meta["universe"].as_array().into_iter().flatten().filter(|c| c["isDelisted"] != true).filter_map(|c| Some(c["name"].as_str()?.to_string())).collect())
}
