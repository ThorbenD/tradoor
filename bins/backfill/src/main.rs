//! `tradoor-backfill binance-perp:BTCUSDT --from 2021-09-01 --track`
//!
//! Downloads every closed minute since `--from`, rolls it up into hours and
//! days, and writes the partitions and manifest. Safe to re-run: anything already
//! on disk is skipped.

mod hydromancer;

use std::path::PathBuf;
use std::time::Instant;

use anyhow::Context;
use clap::Parser;
use tradoor_ingest::{Config, Ingest};
use tradoor_store::{now_ms, DataDir, Db};
use tradoor_venues::{binance, MarketRef};

#[derive(Parser)]
#[command(about = "Download and store candle history")]
struct Args {
    /// Markets as venue:SYMBOL, e.g. binance-perp:BTCUSDT.
    #[arg(required = true)]
    markets: Vec<String>,
    /// First UTC day to keep, YYYY-MM-DD.
    #[arg(long, required_unless_present = "lean")]
    from: Option<String>,
    #[arg(long, env = "TRADOOR_DATA_DIR", default_value = "./data")]
    data_dir: PathBuf,
    /// Index partitions and log runs in Postgres. Without it only files are written.
    #[arg(long, env = "DATABASE_URL")]
    database_url: Option<String>,
    /// Also hand the markets to the recorder, which keeps them current.
    #[arg(long)]
    track: bool,
    /// Use REST only, skipping data.binance.vision.
    #[arg(long)]
    no_archives: bool,
    #[arg(long, env = "BINANCE_SPOT_REST", default_value = binance::SPOT_REST)]
    binance_spot_rest: String,
    /// tradoor's market list, where exchanges' own names for markets are read
    /// (Deribit's BTC-PERPETUAL): the server's /api/catalog.
    #[arg(long, env = "TRADOOR_CATALOG_URL")]
    catalog: Option<String>,
    /// An exchange's own name for a market it names otherwise than usual, as
    /// venue:SYMBOL=NAME (okx-perp:XAUTUSDT=XAUT-USDT-SWAP). Repeatable.
    #[arg(long)]
    native: Vec<String>,
    /// Write the markets' stored files again in today's smaller form, and
    /// nothing else: no exchange is asked.
    #[arg(long)]
    lean: bool,
    /// Hyperliquid perpetuals: first keep the minutes Hydromancer's free copy
    /// has (from 2025-11-18), which Hyperliquid no longer serves, then sync.
    #[arg(long)]
    hydromancer: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_target(false).init();
    // This process's share of every exchange's allowance: see tradoor_limits.
    tradoor_limits::init(tradoor_limits::Role::Backfill);
    let args = Args::parse();
    let from = match &args.from {
        Some(from) => tradoor_core::time::parse_iso(from).context("--from must be YYYY-MM-DD")?,
        None => 0,
    };
    let markets = args
        .markets
        .iter()
        .map(|m| MarketRef::parse(m).with_context(|| format!("not a market: {m} (expected venue:SYMBOL, e.g. binance-perp:BTCUSDT)")))
        .collect::<anyhow::Result<Vec<_>>>()?;

    let mut db = match &args.database_url {
        Some(url) => {
            let mut db = Db::connect(url).await.context("connecting to Postgres")?;
            db.migrate().await?;
            Some(db)
        }
        None => None,
    };
    let native = args.native.iter().map(|n| n.split_once('=').map(|(m, name)| (m.to_string(), name.to_string())).with_context(|| format!("--native {n}: expected venue:SYMBOL=NAME"))).collect::<anyhow::Result<_>>()?;
    let config = Config { binance_spot_rest: args.binance_spot_rest.clone(), use_archives: !args.no_archives, native, catalog: args.catalog.clone(), ..Config::default() };
    let ingest = Ingest::new(DataDir::new(&args.data_dir), config)?;

    if args.lean {
        for market in &markets {
            let (before, after) = ingest.rewrite_lean(market, db.as_mut()).await.with_context(|| format!("rewriting {market}"))?;
            tracing::info!(%market, before, after, "rewritten lean");
        }
        return Ok(());
    }

    if args.hydromancer {
        let first = tradoor_core::time::parse_iso(hydromancer::FIRST).expect("a date");
        let days = hydromancer::import(ingest.data(), &markets, from.max(first), now_ms() - 86_400_000).await?;
        tracing::info!(days, "Hydromancer's minutes kept");
    }

    // A market goes to the recorder once its years are written, not before: the
    // recorder would otherwise read the same years alongside. One that fails is
    // reported and the rest go on; one whose only failures are some periods the
    // exchange refused goes to the recorder too, which asks for them again.
    let mut failed = Vec::new();
    for market in &markets {
        let run = match db.as_ref() {
            Some(db) => Some(db.start_run("backfill", Some(market)).await?),
            None => None,
        };
        let started = Instant::now();
        let result = ingest.sync_market(market, from, now_ms(), db.as_mut()).await;
        if let (Some(db), Some(id)) = (db.as_ref(), run) {
            let stats = result.as_ref().map(|s| serde_json::to_value(s).unwrap_or_default()).unwrap_or_default();
            db.finish_run(id, result.is_ok(), stats, result.as_ref().err().map(ToString::to_string)).await?;
        }
        match result {
            Ok(stats) => {
                if let (true, Some(db)) = (args.track, db.as_ref()) {
                    db.track(market, from).await?;
                }
                tracing::info!(%market, elapsed = ?started.elapsed(), ?stats, "backfill finished");
            }
            Err(e) => {
                if let (true, Some(db), tradoor_ingest::IngestError::Periods(_)) = (args.track, db.as_ref(), &e) {
                    db.track(market, from).await?;
                }
                tracing::error!(%market, error = %e, "backfill failed, moving on");
                failed.push(market.to_string());
            }
        }
    }
    if !failed.is_empty() {
        anyhow::bail!("{} of {} markets failed: {}", failed.len(), markets.len(), failed.join(" "));
    }
    Ok(())
}
