//! Training: paper trading on Binance's BTC, ETH and SOL perpetuals at their
//! live prices, for an account (a browser signed in with Telegram).
//!
//! Each account starts with 100,000 USDT and one position a coin, Binance's
//! one-way mode: an order the position's way adds to it, the other way takes
//! from it, closes it, or turns it around. Margin is isolated: a position puts
//! up its notional over its leverage, and is liquidated when what is left of
//! that reaches Binance's maintenance margin — and then all of it is gone. A
//! fill pays Binance's fee, a maker's for a resting limit and a taker's for the
//! rest; a position held over a funding time pays or takes the funding.
//!
//! The prices come from Binance's own streams, followed here (`start`): the
//! trades fill market orders, limit orders and a position's take profit and
//! stop loss; the mark price liquidates and settles funding. So a training
//! account trades on with no browser open. A reset starts a new run at
//! 100,000, its open positions and orders gone; the runs before it stay, to
//! look back on.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use anyhow::bail;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use tokio::sync::Notify;
use tokio::time::{sleep, sleep_until, Instant};
use tokio_tungstenite::tungstenite::Message;
use tradoor_store::now_ms;
use tradoor_venues::Venue;

use crate::api::{owner, ApiError, ApiResult, AppState};
use crate::dns::Doh;
use crate::trades;

/// The coins always followed: Binance's perpetuals, by Binance's own names. Every other USDT perpetual Binance
/// lists trades too, followed while someone has it on a chart or holds an order or a position in it.
pub const SYMBOLS: [&str; 3] = ["BTCUSDT", "ETHUSDT", "SOLUSDT"];
const START: f64 = 100_000.0;
const MAKER: f64 = 0.0002;
const TAKER: f64 = 0.0005;
const MAX_LEVERAGE: i64 = 100;
/// The most another coin takes: Binance's own cap for most of them is 50 to 75, and far lower for thin ones.
const ALT_MAX_LEVERAGE: i64 = 50;
const DEFAULT_LEVERAGE: i64 = 20;
/// Binance turns down an order worth less than this.
const MIN_NOTIONAL: f64 = 5.0;
const MAX_ORDERS: i64 = 200;
/// Closed trades one run lists.
const MAX_TRADES: i64 = 5_000;
/// Fills and funding payments one read lists.
const MAX_FILLS: i64 = 500;
/// Orders no longer open one read lists.
const MAX_PAST: i64 = 200;
/// Coins under this are none: what float arithmetic leaves of a whole close.
const DUST: f64 = 1e-9;

/// A size added to or taken off, kept to eight decimals: 456.4 less nothing stays 456.4, not 456.39999999999986
/// (Binance's finest size step is 0.001, so nothing real is lost).
fn tidy(qty: f64) -> f64 {
    (qty * 1e8).round() / 1e8
}

const RETRY_SECS: [u64; 5] = [1, 3, 5, 10, 30];
/// Nothing at all from Binance for this long means the socket is gone.
const SILENCE: Duration = Duration::from_secs(60);
/// The open orders and positions are read again this often, besides whenever the API changes them.
const RELOAD: Duration = Duration::from_secs(5);
/// A coin asked for (its chart open, an order sent) stays followed this long after the last ask.
const WANT_MS: i64 = 10 * 60_000;
/// The most coins followed at once: two streams each on one socket, under Binance's 1024.
const MOST_FOLLOWED: usize = 400;
/// The least time between two changes to what a socket follows: Binance closes one sent over ten messages a second.
const RESUBSCRIBE: Duration = Duration::from_millis(500);
/// How long an order on a coin not followed yet waits for its first price.
const FIRST_PRICE: Duration = Duration::from_secs(5);

/// Binance's maintenance margin rate for a position's first tier: another coin's is taken at 1%, as most are.
fn mmr(symbol: &str) -> f64 {
    match symbol {
        "BTCUSDT" => 0.004,
        "ETHUSDT" | "SOLUSDT" => 0.005,
        _ => 0.01,
    }
}

/// The most leverage a coin takes.
fn max_leverage(symbol: &str) -> i64 {
    if known(symbol) { MAX_LEVERAGE } else { ALT_MAX_LEVERAGE }
}

fn known(symbol: &str) -> bool {
    SYMBOLS.contains(&symbol)
}

/// The SUBSCRIBE and UNSUBSCRIBE frames that take a socket from the coins it follows to `want`, each coin's
/// `streams` (`aggTrade`, `markPrice@1s`), a hundred streams a frame.
fn resubscribe(have: &BTreeSet<String>, want: &BTreeSet<String>, streams: &[&str], id: &mut u64) -> Vec<String> {
    let names = |coins: Vec<&String>| -> Vec<String> { coins.iter().flat_map(|c| streams.iter().map(move |st| format!("\"{}@{st}\"", c.to_lowercase()))).collect() };
    let mut out = Vec::new();
    for (method, list) in [("UNSUBSCRIBE", names(have.difference(want).collect())), ("SUBSCRIBE", names(want.difference(have).collect()))] {
        for chunk in list.chunks(100) {
            *id += 1;
            out.push(format!("{{\"method\":\"{method}\",\"params\":[{}],\"id\":{id}}}", chunk.join(",")));
        }
    }
    out
}

// ---------------------------------------------------------------- prices

/// A coin's prices as the stream last brought them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quote {
    pub last: f64,
    pub mark: f64,
    /// The funding rate the next settlement takes, and when that is.
    pub funding: f64,
    pub next_funding: i64,
    pub at: i64,
    /// The best bid and ask, and when the book last said so: what a taker gets, and what a post only must not cross.
    pub bid: f64,
    pub ask: f64,
    pub book_at: i64,
}

/// A book older than this is not trusted: the last trade stands in for it.
const BOOK_STALE_MS: i64 = 5_000;

impl Quote {
    /// The best price on the side an order of `buy` takes from: the ask for a buy, the bid for a sell; the last
    /// trade while the book is unknown or old. Filled at the last trade instead, a buy got the bid and paid no spread.
    fn touch(&self, buy: bool, now: i64) -> f64 {
        let fresh = self.bid > 0.0 && self.ask > 0.0 && now - self.book_at <= BOOK_STALE_MS;
        match (fresh, buy) {
            (true, true) => self.ask,
            (true, false) => self.bid,
            _ => self.last,
        }
    }

    /// Whether a limit at `price` would take from the book now: a buy at the ask or over, a sell at the bid or
    /// under. Judged by the last trade, a buy at the best bid took as soon as a trade printed there.
    fn crosses(&self, buy: bool, price: f64, now: i64) -> bool {
        let at = self.touch(buy, now);
        if buy { price >= at } else { price <= at }
    }
}

/// The live side: the coins' prices, a nudge for the engine when the API
/// changes the orders and positions it watches, and each account's count of
/// changes, for a page to ask after without a read of the database.
pub struct Live {
    quotes: RwLock<HashMap<String, Quote>>,
    changed: Notify,
    versions: Mutex<HashMap<String, u64>>,
    /// The coins asked for, and when last: a chart on one, an order sent on one.
    wanted: Mutex<HashMap<String, i64>>,
    /// The coins with an open order or a position, of any account.
    held: Mutex<BTreeSet<String>>,
    /// Counts each change to the coins followed, for the sockets to catch up with.
    follow: AtomicU64,
    /// Where the counts start: another each time the server does, so a page never takes a fresh start for no change.
    epoch: u64,
}

impl Live {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { quotes: RwLock::default(), changed: Notify::new(), versions: Mutex::default(), wanted: Mutex::default(), held: Mutex::default(), follow: AtomicU64::new(1), epoch: now_ms().max(0) as u64 })
    }

    /// Something of `owner`'s account changed.
    fn bump(&self, owner: &str) {
        if let Ok(mut v) = self.versions.lock() {
            *v.entry(owner.to_owned()).or_default() += 1;
        }
    }

    fn version(&self, owner: &str) -> u64 {
        self.epoch + self.versions.lock().map_or(0, |v| v.get(owner).copied().unwrap_or(0))
    }

    fn quote(&self, symbol: &str) -> Option<Quote> {
        self.quotes.read().ok()?.get(symbol).copied().filter(|q| q.last > 0.0)
    }

    fn quotes(&self) -> HashMap<String, Quote> {
        self.quotes.read().map(|q| q.clone()).unwrap_or_default()
    }

    /// A coin asked for now: followed from the next frame, for `WANT_MS` after this.
    fn want(&self, symbol: &str) {
        let now = now_ms();
        let Ok(mut wanted) = self.wanted.lock() else { return };
        if wanted.insert(symbol.to_owned(), now).is_none_or(|was| now - was > WANT_MS) {
            self.follow.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// The coins with orders or positions now.
    fn hold(&self, coins: BTreeSet<String>) {
        let Ok(mut held) = self.held.lock() else { return };
        if *held != coins {
            *held = coins;
            self.follow.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// The coins to follow: the three always, those held, those asked for lately, the latest first past the most.
    fn followed(&self) -> BTreeSet<String> {
        let mut out: BTreeSet<String> = SYMBOLS.iter().map(|s| (*s).to_owned()).collect();
        out.extend(self.held.lock().map(|h| h.clone()).unwrap_or_default());
        let now = now_ms();
        if let Ok(mut wanted) = self.wanted.lock() {
            wanted.retain(|_, at| now - *at <= WANT_MS);
            let mut recent: Vec<(&String, &i64)> = wanted.iter().collect();
            recent.sort_by(|a, b| b.1.cmp(a.1));
            for (s, _) in recent {
                if out.len() >= MOST_FOLLOWED {
                    break;
                }
                out.insert(s.clone());
            }
        }
        out
    }

    /// A coin no longer followed: its prices go, so nothing fills or is priced at a stale one.
    fn forget(&self, symbol: &str) {
        if let Ok(mut quotes) = self.quotes.write() {
            quotes.remove(symbol);
        }
    }

    fn update(&self, symbol: &str, f: impl FnOnce(&mut Quote)) {
        if let Ok(mut quotes) = self.quotes.write() {
            f(quotes.entry(symbol.to_owned()).or_default());
        }
    }
}

// ---------------------------------------------------------------- positions

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Long,
    Short,
}

impl Side {
    fn of(s: &str) -> Option<Self> {
        match s {
            "long" => Some(Self::Long),
            "short" => Some(Self::Short),
            _ => None,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Long => "long",
            Self::Short => "short",
        }
    }

    fn dir(self) -> f64 {
        match self {
            Self::Long => 1.0,
            Self::Short => -1.0,
        }
    }

    /// The side a buy (or a sell) opens.
    fn of_order(buy: bool) -> Self {
        if buy { Self::Long } else { Self::Short }
    }
}

/// An open position, and what it has done so far.
#[derive(Clone, Debug, PartialEq)]
pub struct Position {
    pub side: Side,
    pub qty: f64,
    pub entry: f64,
    pub leverage: i64,
    pub margin: f64,
    /// Cross margin: the account's whole cash stands behind it, not `margin` alone.
    pub cross: bool,
    pub tp: Option<f64>,
    pub sl: Option<f64>,
    pub opened_at: i64,
    /// The most held at once.
    pub peak: f64,
    pub closed_qty: f64,
    pub closed_value: f64,
    pub realized: f64,
    pub fees: f64,
    pub funding: f64,
}

impl Position {
    /// The price at which what is left of the margin is the maintenance
    /// margin Binance keeps: `margin + (P − entry)·qty = P·qty·mmr` for a long.
    pub fn liquidation(&self, mmr: f64) -> f64 {
        self.liquidation_on(self.margin, mmr)
    }

    /// The same, with `backing` in the margin's place: what stands behind a cross position.
    fn liquidation_on(&self, backing: f64, mmr: f64) -> f64 {
        let at = match self.side {
            Side::Long => (self.entry * self.qty - backing) / (self.qty * (1.0 - mmr)),
            Side::Short => (self.entry * self.qty + backing) / (self.qty * (1.0 + mmr)),
        };
        at.max(0.0)
    }
}

/// What stands behind an account's cross position in `symbol`: its cash, less what its isolated positions hold,
/// and how its other cross positions stand at their marks, less the maintenance each keeps. A cross position is
/// liquidated where it and they leave only its own maintenance, as on Binance: one coin's loss is the others' too.
fn cross_backing<'a>(wallet: f64, held: impl IntoIterator<Item = (&'a str, &'a Position)>, symbol: &str, mark: impl Fn(&str) -> Option<f64>) -> f64 {
    held.into_iter().fold(wallet, |backing, (s, q)| {
        if !q.cross {
            backing - q.margin
        } else if s == symbol {
            backing
        } else {
            let at = mark(s).filter(|m| *m > 0.0).unwrap_or(q.entry);
            backing + (at - q.entry) * q.side.dir() * q.qty - at * q.qty * mmr(s)
        }
    })
}

/// Where a position is liquidated: its own margin's price, or, cross, the account's (`cross_backing`).
fn liquidation_of(wallet: f64, held: &[(String, Position)], symbol: &str, mark: impl Fn(&str) -> Option<f64>) -> Option<f64> {
    let (_, p) = held.iter().find(|(s, _)| s == symbol)?;
    Some(if p.cross { p.liquidation_on(cross_backing(wallet, held.iter().map(|(s, q)| (s.as_str(), q)), symbol, mark), mmr(symbol)) } else { p.liquidation(mmr(symbol)) })
}

/// A position from its first fill to flat.
#[derive(Clone, Debug, PartialEq)]
pub struct Closed {
    pub side: Side,
    pub qty: f64,
    pub entry: f64,
    pub exit: f64,
    pub leverage: i64,
    pub margin: f64,
    pub pnl: f64,
    pub fees: f64,
    pub funding: f64,
    pub tp: Option<f64>,
    pub sl: Option<f64>,
    pub opened_at: i64,
}

/// What a fill leaves: the position, the trade it closed if it closed one, and
/// the cash it moved — what was closed made, less the fee.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub position: Option<Position>,
    pub closed: Option<Closed>,
    pub cash: f64,
    /// What this fill's close made, before fees.
    pub pnl: f64,
}

/// One fill of `qty` coins at `price` against the position there is, one-way:
/// the position's way it adds, at the average entry; the other way it takes
/// off, closes, and what is left over opens the other way. A position opened
/// takes `tp` and `sl`; one added to keeps its own unless they are given.
#[allow(clippy::too_many_arguments)]
pub fn fill(pos: Option<Position>, buy: bool, qty: f64, price: f64, fee_rate: f64, leverage: i64, tp: Option<f64>, sl: Option<f64>, now: i64) -> Outcome {
    let side = Side::of_order(buy);
    let fee_of = |q: f64| q * price * fee_rate;
    let open = |q: f64| Position {
        side,
        qty: q,
        entry: price,
        leverage,
        margin: q * price / leverage as f64,
        cross: false,
        tp,
        sl,
        opened_at: now,
        peak: q,
        closed_qty: 0.0,
        closed_value: 0.0,
        realized: 0.0,
        fees: fee_of(q),
        funding: 0.0,
    };
    match pos {
        None => Outcome { position: Some(open(qty)), closed: None, cash: -fee_of(qty), pnl: 0.0 },
        Some(mut p) if p.side == side => {
            let held = tidy(p.qty + qty);
            p.entry = (p.entry * p.qty + price * qty) / held;
            p.margin += qty * price / p.leverage as f64;
            p.qty = held;
            p.peak = p.peak.max(held);
            p.fees += fee_of(qty);
            p.tp = tp.or(p.tp);
            p.sl = sl.or(p.sl);
            Outcome { position: Some(p), closed: None, cash: -fee_of(qty), pnl: 0.0 }
        }
        Some(mut p) => {
            let off = qty.min(p.qty);
            let pnl = (price - p.entry) * p.side.dir() * off;
            let fee = fee_of(off);
            p.realized += pnl;
            p.fees += fee;
            p.closed_qty += off;
            p.closed_value += off * price;
            p.margin -= p.margin * off / p.qty;
            p.qty = tidy(p.qty - off);
            p.closed_qty = tidy(p.closed_qty);
            let cash = pnl - fee;
            if p.qty > DUST {
                return Outcome { position: Some(p), closed: None, cash, pnl };
            }
            // The entry the closed coins were closed against, not the last average: a position taken off in
            // part, then added to, closed its first part against the old average. Worked back from what the
            // closes made (realized = Σ (price − entry) · dir · off), so (exit − entry) · dir · qty is its P&L.
            let closed = Closed {
                side: p.side,
                qty: p.closed_qty,
                entry: (p.closed_value - p.realized * p.side.dir()) / p.closed_qty,
                exit: p.closed_value / p.closed_qty,
                leverage: p.leverage,
                margin: p.entry * p.peak / p.leverage as f64,
                pnl: p.realized,
                fees: p.fees,
                funding: p.funding,
                tp: p.tp,
                sl: p.sl,
                opened_at: p.opened_at,
            };
            let rest = tidy(qty - off);
            if rest > DUST {
                Outcome { position: Some(open(rest)), closed: Some(closed), cash: cash - fee_of(rest), pnl }
            } else {
                Outcome { position: None, closed: Some(closed), cash, pnl }
            }
        }
    }
}

/// What a position held over a funding time takes (negative: pays): a long
/// pays a positive rate on its notional at the mark, a short takes it.
pub fn funding_of(side: Side, qty: f64, mark: f64, rate: f64) -> f64 {
    -side.dir() * qty * mark * rate
}

// ---------------------------------------------------------------- what the engine watches

#[derive(Clone, Debug, PartialEq)]
struct WatchedOrder {
    id: i64,
    symbol: String,
    buy: bool,
    /// A limit's price.
    price: f64,
    /// A stop's trigger, and whether it waits for the price to rise to it; none for a limit.
    trigger: Option<(f64, bool)>,
}

impl WatchedOrder {
    /// Whether a trade at `price` reaches it: a limit's price traded through, a stop's trigger crossed.
    fn reached(&self, price: f64) -> bool {
        match self.trigger {
            Some((at, above)) => {
                if above {
                    price >= at
                } else {
                    price <= at
                }
            }
            None => {
                if self.buy {
                    price <= self.price
                } else {
                    price >= self.price
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct WatchedPosition {
    owner: String,
    symbol: String,
    pos: Position,
}

/// Something the price has reached.
#[derive(Clone, Debug, PartialEq)]
enum Trigger {
    /// An order, and the trade that reached it.
    Order { id: i64, print: f64 },
    /// A position's take profit or stop loss at `level`, filled at the trade that reached it (`fill`), past it
    /// should the price jump; or its liquidation, at that price.
    Exit { owner: String, symbol: String, level: f64, fill: f64, reason: &'static str },
}

/// The open orders and positions, as last read.
#[derive(Clone, Debug, Default)]
struct Watch {
    orders: Vec<WatchedOrder>,
    positions: Vec<WatchedPosition>,
    /// The cash of each account holding a position, which a cross one stands on.
    wallets: HashMap<String, f64>,
}

impl Watch {
    async fn load(pool: &deadpool_postgres::Pool) -> anyhow::Result<Self> {
        let client = pool.get().await?;
        let orders = client
            .query("SELECT id, symbol, side, price, kind, trig, above FROM training_order", &[])
            .await?
            .iter()
            .map(|r| {
                let kind: String = r.get(4);
                let price: f64 = r.get(3);
                let trigger = (kind != "limit").then(|| (r.get::<_, Option<f64>>(5).unwrap_or(price), r.get::<_, bool>(6)));
                WatchedOrder { id: r.get(0), symbol: r.get(1), buy: r.get::<_, String>(2) == "buy", price, trigger }
            })
            .collect();
        let rows = client.query(&format!("SELECT {POSITION_COLUMNS}, owner, symbol, (SELECT wallet FROM training_account a WHERE a.owner = p.owner) FROM training_position p"), &[]).await?;
        let mut wallets = HashMap::new();
        let positions = rows
            .iter()
            .filter_map(|r| {
                wallets.insert(r.get::<_, String>(15), r.get::<_, f64>(17));
                Some(WatchedPosition { owner: r.get(15), symbol: r.get(16), pos: position_of(r)? })
            })
            .collect();
        Ok(Self { orders, positions, wallets })
    }

    /// Where a position is liquidated at the marks now: a cross one moves with the account's other coins.
    fn liquidation(&self, p: &WatchedPosition, mark: impl Fn(&str) -> Option<f64>) -> f64 {
        if !p.pos.cross {
            return p.pos.liquidation(mmr(&p.symbol));
        }
        let wallet = self.wallets.get(&p.owner).copied().unwrap_or(0.0);
        let held = self.positions.iter().filter(|q| q.owner == p.owner).map(|q| (q.symbol.as_str(), &q.pos));
        p.pos.liquidation_on(cross_backing(wallet, held, &p.symbol, mark), mmr(&p.symbol))
    }

    /// What a trade at `price` reaches: orders it trades through or triggers, and take
    /// profits and stop losses — a stop first, should one price reach both.
    fn due(&self, symbol: &str, price: f64) -> Vec<Trigger> {
        let orders = self.orders.iter().filter(|o| o.symbol == symbol && o.reached(price)).map(|o| Trigger::Order { id: o.id, print: price });
        let exits = self.positions.iter().filter(|p| p.symbol == symbol).filter_map(|w| {
            let p = &w.pos;
            let dir = p.side.dir();
            let (reason, level) = if p.sl.is_some_and(|sl| (price - sl) * dir <= 0.0) {
                ("sl", p.sl?)
            } else if p.tp.is_some_and(|tp| (price - tp) * dir >= 0.0) {
                ("tp", p.tp?)
            } else {
                return None;
            };
            Some(Trigger::Exit { owner: w.owner.clone(), symbol: w.symbol.clone(), level, fill: price, reason })
        });
        orders.chain(exits).collect()
    }

    /// Positions the marks have carried to their liquidation prices: any coin's, as one coin's mark moves where a
    /// cross position in another is liquidated. One with no mark yet waits for it.
    fn liquidations(&self, mark: impl Fn(&str) -> Option<f64> + Copy) -> Vec<Trigger> {
        self.positions
            .iter()
            .filter_map(|p| {
                let at = mark(&p.symbol).filter(|m| *m > 0.0)?;
                let liquidation = self.liquidation(p, mark);
                ((at - liquidation) * p.pos.side.dir() <= 0.0).then(|| Trigger::Exit { owner: p.owner.clone(), symbol: p.symbol.clone(), level: liquidation, fill: liquidation, reason: "liquidation" })
            })
            .collect()
    }
}

// ---------------------------------------------------------------- the database

/// An account's run, cash and leverages, locked for the transaction: the
/// engine and the API never move one account at the same time. Whatever else
/// a transaction locks, it locks this first.
struct Account {
    run: i32,
    wallet: f64,
    leverage: Map<String, Value>,
    /// The coins set to isolated margin; every other is cross.
    isolated: Map<String, Value>,
}

impl Account {
    fn cross_of(&self, symbol: &str) -> bool {
        self.isolated.get(symbol).and_then(Value::as_bool) != Some(true)
    }

    fn leverage_of(&self, symbol: &str) -> i64 {
        self.leverage.get(symbol).and_then(Value::as_i64).map_or(DEFAULT_LEVERAGE.min(max_leverage(symbol)), |l| l.clamp(1, max_leverage(symbol)))
    }
}

async fn ensure(client: &tokio_postgres::Client, owner: &str) -> Result<(), tokio_postgres::Error> {
    client
        .execute("INSERT INTO training_account (owner, wallet, started_at) VALUES ($1, $2, $3) ON CONFLICT (owner) DO NOTHING", &[&owner, &START, &now_ms()])
        .await?;
    Ok(())
}

async fn lock(tx: &tokio_postgres::Transaction<'_>, owner: &str) -> Result<Option<Account>, tokio_postgres::Error> {
    Ok(tx.query_opt("SELECT run, wallet, leverage, isolated FROM training_account WHERE owner = $1 FOR UPDATE", &[&owner]).await?.map(|r| Account {
        run: r.get(0),
        wallet: r.get(1),
        leverage: r.get::<_, Value>(2).as_object().cloned().unwrap_or_default(),
        isolated: r.get::<_, Value>(3).as_object().cloned().unwrap_or_default(),
    }))
}

const POSITION_COLUMNS: &str = "side, qty, entry, leverage, margin, tp, sl, opened_at, peak, closed_qty, closed_value, realized, fees, funding, cross_margin";

fn position_of(r: &tokio_postgres::Row) -> Option<Position> {
    Some(Position {
        side: Side::of(r.get(0))?,
        qty: r.get(1),
        entry: r.get(2),
        leverage: i64::from(r.get::<_, i32>(3)),
        margin: r.get(4),
        cross: r.get(14),
        tp: r.get(5),
        sl: r.get(6),
        opened_at: r.get(7),
        peak: r.get(8),
        closed_qty: r.get(9),
        closed_value: r.get(10),
        realized: r.get(11),
        fees: r.get(12),
        funding: r.get(13),
    })
}

async fn position(tx: &tokio_postgres::Transaction<'_>, owner: &str, symbol: &str) -> Result<Option<Position>, tokio_postgres::Error> {
    Ok(tx
        .query_opt(&format!("SELECT {POSITION_COLUMNS} FROM training_position WHERE owner = $1 AND symbol = $2 FOR UPDATE"), &[&owner, &symbol])
        .await?
        .as_ref()
        .and_then(position_of))
}

/// All of an account's positions, by coin: what a cross one's liquidation is reckoned from.
async fn held(tx: &tokio_postgres::Transaction<'_>, owner: &str) -> Result<Vec<(String, Position)>, tokio_postgres::Error> {
    Ok(tx
        .query(&format!("SELECT {POSITION_COLUMNS}, symbol FROM training_position WHERE owner = $1 ORDER BY symbol"), &[&owner])
        .await?
        .iter()
        .filter_map(|r| Some((r.get(15), position_of(r)?)))
        .collect())
}

async fn save(tx: &tokio_postgres::Transaction<'_>, owner: &str, symbol: &str, pos: Option<&Position>) -> Result<(), tokio_postgres::Error> {
    let Some(p) = pos else {
        tx.execute("DELETE FROM training_position WHERE owner = $1 AND symbol = $2", &[&owner, &symbol]).await?;
        return Ok(());
    };
    let leverage = p.leverage as i32;
    tx.execute(
        &format!(
            "INSERT INTO training_position (owner, symbol, {POSITION_COLUMNS}) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)
             ON CONFLICT (owner, symbol) DO UPDATE SET side = $3, qty = $4, entry = $5, leverage = $6, margin = $7, tp = $8, sl = $9, opened_at = $10,
                 peak = $11, closed_qty = $12, closed_value = $13, realized = $14, fees = $15, funding = $16, cross_margin = $17"
        ),
        &[&owner, &symbol, &p.side.id(), &p.qty, &p.entry, &leverage, &p.margin, &p.tp, &p.sl, &p.opened_at, &p.peak, &p.closed_qty, &p.closed_value, &p.realized, &p.fees, &p.funding, &p.cross],
    )
    .await?;
    Ok(())
}

async fn record(tx: &tokio_postgres::Transaction<'_>, owner: &str, run: i32, symbol: &str, c: &Closed, reason: &str, now: i64) -> Result<(), tokio_postgres::Error> {
    let leverage = c.leverage as i32;
    tx.execute(
        "INSERT INTO training_trade (owner, run, symbol, side, qty, entry, exit, leverage, margin, pnl, fees, funding, reason, tp, sl, opened_at, closed_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)",
        &[&owner, &run, &symbol, &c.side.id(), &c.qty, &c.entry, &c.exit, &leverage, &c.margin, &c.pnl, &c.fees, &c.funding, &reason, &c.tp, &c.sl, &c.opened_at, &now],
    )
    .await?;
    Ok(())
}

/// The ids a position's own take profit and stop loss go by in the order system: below zero, a pair for each
/// coin. The three always followed keep -1 to -6; another coin's pair comes from its name (FNV-1a, 40 bits), the
/// same on every server and well inside what a page's numbers hold exactly.
pub fn exit_oid(symbol: &str, tp: bool) -> i64 {
    let at = SYMBOLS.iter().position(|s| *s == symbol).map_or_else(
        || {
            let hash = symbol.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
            SYMBOLS.len() as i64 + (hash & ((1 << 40) - 1)) as i64
        },
        |i| i as i64,
    );
    -(at * 2 + if tp { 1 } else { 2 })
}

/// The coin and the exit (take profit: true) such an id names, of the coins `held`.
fn exit_of_oid(oid: i64, held: &[String]) -> Option<(String, bool)> {
    if oid >= 0 {
        return None;
    }
    let tp = (-oid - 1) % 2 == 0;
    held.iter().find(|s| exit_oid(s, tp) == oid).map(|s| (s.clone(), tp))
}

/// What an account has free to put up: its cash, less the margin its
/// positions hold and its resting limits would take. A limit the other way
/// takes none for what it closes: the position's coins, each closed by one
/// order only, the oldest first — the rest of it puts up its own margin.
/// A stop or a reduce-only order takes none until it fills.
async fn available(tx: &tokio_postgres::Transaction<'_>, owner: &str, account: &Account) -> Result<f64, tokio_postgres::Error> {
    let positions = tx.query("SELECT symbol, side, qty, margin FROM training_position WHERE owner = $1", &[&owner]).await?;
    let mut left: HashMap<String, (bool, f64)> = positions.iter().map(|r| (r.get::<_, String>(0), (r.get::<_, String>(1) == "long", r.get::<_, f64>(2)))).collect();
    let mut used: f64 = positions.iter().map(|r| r.get::<_, f64>(3)).sum();
    let orders = tx.query("SELECT symbol, side, price, qty FROM training_order WHERE owner = $1 AND kind = 'limit' AND NOT reduce_only ORDER BY id", &[&owner]).await?;
    for r in orders {
        let (symbol, side, price, qty): (String, String, f64, f64) = (r.get(0), r.get(1), r.get(2), r.get(3));
        used += reserved(&mut left, &symbol, side == "buy", qty) * price / account.leverage_of(&symbol) as f64;
    }
    Ok(account.wallet - used)
}

/// What of an order opens a position, past the coins of the one held that it
/// closes — and those coins taken off what is `left` to close for the next.
fn reserved(left: &mut HashMap<String, (bool, f64)>, symbol: &str, buy: bool, qty: f64) -> f64 {
    let covered = match left.get_mut(symbol) {
        Some((long, coins)) if *long != buy => {
            let c = qty.min(*coins);
            *coins -= c;
            c
        }
        _ => 0.0,
    };
    qty - covered
}

/// One fill, as `execute` takes it.
struct Deal<'a> {
    buy: bool,
    qty: f64,
    price: f64,
    fee_rate: f64,
    tp: Option<f64>,
    sl: Option<f64>,
    /// How a close came about: close, tp, sl, liquidation.
    reason: &'a str,
    /// The order it fills; 0 for a liquidation.
    oid: i64,
    cloid: Option<&'a str>,
    /// Taken from the book, not rested on it.
    crossed: bool,
}

/// One fill for an account, in one transaction: the position moved, the cash
/// moved, the fill written, and a trade written if it closed one; a position
/// closed takes its reduce-only orders with it.
async fn execute(tx: &tokio_postgres::Transaction<'_>, owner: &str, account: &Account, symbol: &str, d: &Deal<'_>) -> Result<Outcome, tokio_postgres::Error> {
    let now = now_ms();
    let before = position(tx, owner, symbol).await?;
    let leverage = before.as_ref().map_or_else(|| account.leverage_of(symbol), |p| p.leverage);
    let dir = match &before {
        Some(_) if d.reason == "liquidation" => "Liquidation".to_owned(),
        Some(p) if p.side != Side::of_order(d.buy) => format!("Close {}", if p.side == Side::Long { "Long" } else { "Short" }),
        _ => format!("Open {}", if d.buy { "Long" } else { "Short" }),
    };
    // Liquidated, a position loses its whole margin: what the close at the
    // liquidation price leaves of it goes too, as Binance's clearance fee.
    // A cross position, liquidated, leaves its maintenance margin: the account's cash is down to that at its price.
    let clearance = before.as_ref().filter(|_| d.reason == "liquidation").map_or(0.0, |p| {
        if p.cross { p.qty * d.price * mmr(symbol) } else { (p.margin + (d.price - p.entry) * p.side.dir() * p.qty).max(0.0) }
    });
    let side_before = before.as_ref().map(|p| p.side);
    let mut outcome = fill(before, d.buy, d.qty, d.price, d.fee_rate, leverage, d.tp, d.sl, now);
    // A position opened (or turned round) takes the coin's margin mode as it is now; one added to or taken off keeps its own.
    if let Some(p) = outcome.position.as_mut().filter(|p| Some(p.side) != side_before) {
        p.cross = account.cross_of(symbol);
    }
    if let Some(c) = outcome.closed.as_mut() {
        c.fees += clearance;
        outcome.cash -= clearance;
    }
    save(tx, owner, symbol, outcome.position.as_ref()).await?;
    if let Some(c) = &outcome.closed {
        let reason = if outcome.position.is_some() { "reversed" } else { d.reason };
        record(tx, owner, account.run, symbol, c, reason, now).await?;
    }
    tx.execute("UPDATE training_account SET wallet = wallet + $2 WHERE owner = $1", &[&owner, &outcome.cash]).await?;
    let fee = outcome.pnl - outcome.cash;
    tx.execute(
        "INSERT INTO training_fill (owner, run, symbol, buy, price, qty, fee, pnl, dir, oid, cloid, crossed, at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
        &[&owner, &account.run, &symbol, &d.buy, &d.price, &d.qty, &fee, &outcome.pnl, &dir, &d.oid, &d.cloid, &d.crossed, &now],
    )
    .await?;
    if outcome.position.is_none() {
        let gone = tx.query(&format!("DELETE FROM training_order WHERE owner = $1 AND symbol = $2 AND reduce_only RETURNING {ORDER_COLUMNS}"), &[&owner, &symbol]).await?;
        for o in gone.iter().map(resting_of) {
            past(tx, owner, account.run, &o, "cancelled: the position closed").await?;
        }
    }
    Ok(outcome)
}

/// An order as it rests, or as it is about to fill.
#[derive(Clone, Debug)]
struct Resting {
    id: i64,
    symbol: String,
    buy: bool,
    /// market, limit, stop, stop_limit.
    kind: String,
    /// A limit's price; a stop's, its trigger.
    price: f64,
    trig: Option<f64>,
    above: bool,
    qty: f64,
    orig_qty: f64,
    reduce_only: bool,
    /// gtc, alo, ioc.
    tif: String,
    cloid: Option<String>,
    tp: Option<f64>,
    sl: Option<f64>,
    created_at: i64,
}

const ORDER_COLUMNS: &str = "id, symbol, side, kind, price, trig, above, qty, orig_qty, reduce_only, tif, cloid, tp, sl, created_at";

fn resting_of(r: &tokio_postgres::Row) -> Resting {
    Resting {
        id: r.get(0),
        symbol: r.get(1),
        buy: r.get::<_, String>(2) == "buy",
        kind: r.get(3),
        price: r.get(4),
        trig: r.get(5),
        above: r.get(6),
        qty: r.get(7),
        orig_qty: r.get(8),
        reduce_only: r.get(9),
        tif: r.get(10),
        cloid: r.get(11),
        tp: r.get(12),
        sl: r.get(13),
        created_at: r.get(14),
    }
}

fn side_word(buy: bool) -> &'static str {
    if buy { "buy" } else { "sell" }
}

async fn insert_order(tx: &tokio_postgres::Transaction<'_>, owner: &str, o: &Resting) -> Result<(), tokio_postgres::Error> {
    tx.execute(
        "INSERT INTO training_order (id, owner, symbol, side, kind, price, trig, above, qty, orig_qty, reduce_only, tif, cloid, tp, sl, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)",
        &[&o.id, &owner, &o.symbol, &side_word(o.buy), &o.kind, &o.price, &o.trig, &o.above, &o.qty, &o.orig_qty, &o.reduce_only, &o.tif, &o.cloid, &o.tp, &o.sl, &o.created_at],
    )
    .await?;
    Ok(())
}

/// An order no longer open, kept with how it ended.
async fn past(tx: &tokio_postgres::Transaction<'_>, owner: &str, run: i32, o: &Resting, status: &str) -> Result<(), tokio_postgres::Error> {
    tx.execute(
        "INSERT INTO training_past_order (id, owner, run, symbol, side, kind, price, trig, qty, orig_qty, reduce_only, tif, cloid, status, created_at, status_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)",
        &[&o.id, &owner, &run, &o.symbol, &side_word(o.buy), &o.kind, &o.price, &o.trig, &o.qty, &o.orig_qty, &o.reduce_only, &o.tif, &o.cloid, &status, &o.created_at, &now_ms()],
    )
    .await?;
    Ok(())
}

/// An order filled, kept with how much filled: a reduce-only one no more than the position it took off (5 sent
/// against a long of 3 is 3 filled, of 5), so its record and its fills agree.
async fn past_filled(tx: &tokio_postgres::Transaction<'_>, owner: &str, run: i32, o: &Resting, filled: f64) -> Result<(), tokio_postgres::Error> {
    past(tx, owner, run, &Resting { qty: filled, ..o.clone() }, "filled").await
}

/// An order filled now at `price`: reduce only, no more of it than the
/// position it reduces; what it opens, only on the margin free for that,
/// with what its close gives back. Err: why not, for its record.
async fn take(tx: &tokio_postgres::Transaction<'_>, owner: &str, account: &Account, o: &Resting, price: f64, maker: bool) -> Result<Result<(Outcome, f64), String>, tokio_postgres::Error> {
    let held = position(tx, owner, &o.symbol).await?;
    let against = held.as_ref().filter(|p| p.side != Side::of_order(o.buy)).map_or(0.0, |p| p.qty);
    let qty = if o.reduce_only { o.qty.min(against) } else { o.qty };
    if qty <= DUST {
        return Ok(Err("reduce only, and there is no position for it to reduce".into()));
    }
    let fee_rate = if maker { MAKER } else { TAKER };
    let opens = qty - qty.min(against);
    if opens > DUST {
        let leverage = held.as_ref().map_or_else(|| account.leverage_of(&o.symbol), |p| p.leverage);
        let freed = held.as_ref().filter(|_| against > 0.0).map_or(0.0, |p| p.margin + (price - p.entry) * p.side.dir() * p.qty);
        let need = opens * price / leverage as f64 + qty * price * fee_rate;
        let free = available(tx, owner, account).await? + freed;
        if need > free + 1e-6 {
            return Ok(Err(format!("not enough margin: this takes {need:.2} USDT, {free:.2} is free")));
        }
    }
    let deal = Deal { buy: o.buy, qty, price, fee_rate, tp: o.tp, sl: o.sl, reason: "close", oid: o.id, cloid: o.cloid.as_deref(), crossed: !maker };
    Ok(Ok((execute(tx, owner, account, &o.symbol, &deal).await?, qty)))
}

// ---------------------------------------------------------------- the engine

/// Follow Binance's trades and mark prices for the three coins, for as long as
/// the server runs, filling what they reach.
pub fn start(pool: deadpool_postgres::Pool, doh: Arc<Doh>, live: Arc<Live>) {
    // The best bids and asks come on a socket of their own: Binance serves books apart from trades.
    let (book_doh, book_live) = (doh.clone(), live.clone());
    tokio::spawn(async move {
        let mut attempt = 0;
        loop {
            let url = BOOK_STREAMS[attempt % BOOK_STREAMS.len()];
            match books(url, &book_doh, &book_live).await {
                Ok(()) => attempt = 0,
                Err(e) => {
                    tracing::warn!(url, error = %e, "training book stream lost");
                    sleep(Duration::from_secs(RETRY_SECS[attempt.min(RETRY_SECS.len() - 1)])).await;
                    attempt += 1;
                }
            }
        }
    });
    tokio::spawn(async move {
        let urls = trades::stream_urls(Venue::BinancePerp);
        let (mut attempt, mut at) = (0, 0);
        loop {
            let url = urls[at % urls.len()];
            match session(url, &pool, &doh, &live).await {
                Ok(()) => attempt = 0,
                Err(e) => {
                    tracing::warn!(url, error = %e, "training stream lost");
                    sleep(Duration::from_secs(RETRY_SECS[attempt.min(RETRY_SECS.len() - 1)])).await;
                    (attempt, at) = (attempt + 1, at + 1);
                }
            }
        }
    });
}

/// A mark price update: `{"e":"markPriceUpdate","s":…,"p":mark,"r":rate,"T":next funding}`.
fn mark_update(text: &str) -> Option<(String, f64, f64, i64)> {
    let v: Value = serde_json::from_str(text).ok()?;
    let v = v.get("data").unwrap_or(&v);
    (v["e"].as_str()? == "markPriceUpdate").then_some(())?;
    let num = |k: &str| v[k].as_str().and_then(|s| s.parse::<f64>().ok());
    Some((v["s"].as_str()?.to_owned(), num("p")?, num("r").unwrap_or(0.0), v["T"].as_i64().unwrap_or(0)))
}

/// A best bid and ask: `{"e":"bookTicker","s":…,"b":bid,"a":ask}`.
fn book_update(text: &str) -> Option<(String, f64, f64)> {
    if !text.contains("bookTicker") {
        return None;
    }
    let v: Value = serde_json::from_str(text).ok()?;
    let v = v.get("data").unwrap_or(&v);
    (v["e"].as_str()? == "bookTicker").then_some(())?;
    let num = |k: &str| v[k].as_str().and_then(|s| s.parse::<f64>().ok());
    Some((v["s"].as_str()?.to_owned(), num("b")?, num("a")?))
}

/// Where Binance serves its perpetuals' best bids and asks.
const BOOK_STREAMS: [&str; 2] = ["wss://fstream.binance.com/public/ws", "wss://fstream.binance.com/ws"];

/// The coins' best bid and ask, kept in `live` for as long as the socket lasts: what a market order takes and a
/// post only must not cross. A book gone quiet goes stale on its own (`BOOK_STALE_MS`): the last trade stands in.
async fn books(url: &str, doh: &Doh, live: &Live) -> anyhow::Result<()> {
    let mut ws = tokio::time::timeout(Duration::from_secs(15), doh.connect_ws(url)).await.map_err(|_| anyhow::anyhow!("connecting timed out"))??;
    // The coins followed, caught up with at each frame the count of changes moved, and every few seconds besides.
    let (mut have, mut seen, mut checked, mut id) = (BTreeSet::new(), 0, Instant::now() - RELOAD, 1000);
    loop {
        let v = live.follow.load(Ordering::Relaxed);
        if (v != seen && checked.elapsed() >= RESUBSCRIBE) || checked.elapsed() >= RELOAD {
            (seen, checked) = (v, Instant::now());
            let want = live.followed();
            for frame in resubscribe(&have, &want, &["bookTicker"], &mut id) {
                ws.send(Message::text(frame)).await?;
            }
            have = want;
        }
        let frame = tokio::time::timeout(SILENCE, ws.next()).await.map_err(|_| anyhow::anyhow!("nothing heard for {} seconds", SILENCE.as_secs()))?;
        let Some(frame) = frame else { return Ok(()) };
        let text = match frame? {
            Message::Text(text) => text,
            Message::Close(_) => return Ok(()),
            _ => continue,
        };
        if let Some((symbol, bid, ask)) = book_update(&text) {
            let now = now_ms();
            live.update(&symbol, |q| {
                q.bid = bid;
                q.ask = ask;
                q.book_at = now;
            });
        }
    }
}

async fn session(url: &str, pool: &deadpool_postgres::Pool, doh: &Doh, live: &Live) -> anyhow::Result<()> {
    let mut ws = tokio::time::timeout(Duration::from_secs(15), doh.connect_ws(url)).await.map_err(|_| anyhow::anyhow!("connecting timed out"))??;
    tracing::info!(url, "training on Binance's live prices");

    let mut watch = reload(pool, live).await?;
    let mut reload_at = tokio::time::interval(RELOAD);
    reload_at.reset();
    let mut heard = Instant::now();
    // The coins followed: each one's trades and mark, caught up with as the count of changes moves.
    let (mut have, mut seen, mut checked, mut id) = (BTreeSet::new(), 0, Instant::now() - RELOAD, 10);
    loop {
        let v = live.follow.load(Ordering::Relaxed);
        if (v != seen && checked.elapsed() >= RESUBSCRIBE) || checked.elapsed() >= RELOAD {
            (seen, checked) = (v, Instant::now());
            let want = live.followed();
            for frame in resubscribe(&have, &want, &["aggTrade", "markPrice@1s"], &mut id) {
                ws.send(Message::text(frame)).await?;
            }
            for gone in have.difference(&want) {
                live.forget(gone);
            }
            have = want;
        }
        tokio::select! {
            frame = ws.next() => {
                let Some(frame) = frame else { return Ok(()) };
                heard = Instant::now();
                let text = match frame? {
                    Message::Text(text) => text.to_string(),
                    Message::Close(_) => return Ok(()),
                    _ => continue,
                };
                let now = now_ms();
                // A frame's prints reach their orders and exits against the same
                // reading; one filled twice finds itself gone the second time.
                let mut acted = false;
                for (symbol, price, _, _) in trades::prints(Venue::BinancePerp, &text) {
                    live.update(&symbol, |q| {
                        q.last = price;
                        q.at = now;
                    });
                    for trigger in watch.due(&symbol, price) {
                        act(pool, live, &trigger).await;
                        acted = true;
                    }
                }
                if acted {
                    watch = reload(pool, live).await?;
                }
                if let Some((symbol, mark, rate, next)) = mark_update(&text) {
                    let before = live.quote(&symbol).unwrap_or_default();
                    live.update(&symbol, |q| {
                        // A coin just followed, no trade yet: its mark stands for its price until one prints.
                        if q.last <= 0.0 {
                            q.last = mark;
                            q.at = now;
                        }
                        q.mark = mark;
                        q.funding = rate;
                        q.next_funding = next;
                    });
                    // The funding time passed: settle at the rate it was for.
                    if before.next_funding > 0
                        && next > before.next_funding
                        && now >= before.next_funding
                        && let Err(e) = settle(pool, live, &symbol, before.funding, mark, before.next_funding).await
                    {
                        tracing::warn!(%symbol, error = %e, "settling training funding");
                    }
                    let marks = live.quotes();
                    let due = watch.liquidations(|s| marks.get(s).map(|q| q.mark));
                    for trigger in &due {
                        act(pool, live, trigger).await;
                    }
                    if !due.is_empty() {
                        watch = reload(pool, live).await?;
                    }
                }
            }
            () = live.changed.notified() => watch = reload(pool, live).await?,
            _ = reload_at.tick() => watch = reload(pool, live).await?,
            () = sleep_until(heard + SILENCE) => bail!("nothing heard for {} seconds", SILENCE.as_secs()),
        }
    }
}

/// The open orders and positions read again, and their coins followed.
async fn reload(pool: &deadpool_postgres::Pool, live: &Live) -> anyhow::Result<Watch> {
    let watch = Watch::load(pool).await?;
    live.hold(watch.orders.iter().map(|o| o.symbol.clone()).chain(watch.positions.iter().map(|p| p.symbol.clone())).collect());
    Ok(watch)
}

/// Fill what the price reached, if it is still there to fill: the account
/// locked first, as everywhere, then the order or the position.
async fn act(pool: &deadpool_postgres::Pool, live: &Live, trigger: &Trigger) {
    let done = async {
        let mut client = pool.get().await?;
        let tx = client.transaction().await?;
        let owner = match trigger {
            Trigger::Order { id, print } => {
                let Some(owner) = tx.query_opt("SELECT owner FROM training_order WHERE id = $1", &[id]).await?.map(|r| r.get::<_, String>(0)) else { return anyhow::Ok(None) };
                let Some(account) = lock(&tx, &owner).await? else { return anyhow::Ok(None) };
                let Some(o) = tx.query_opt(&format!("SELECT {ORDER_COLUMNS} FROM training_order WHERE id = $1 FOR UPDATE"), &[id]).await?.as_ref().map(resting_of) else { return anyhow::Ok(None) };
                // Moved since the engine read it: the price may not reach it now.
                let watched = WatchedOrder { id: o.id, symbol: o.symbol.clone(), buy: o.buy, price: o.price, trigger: (o.kind != "limit").then(|| (o.trig.unwrap_or(o.price), o.above)) };
                if !watched.reached(*print) {
                    return anyhow::Ok(None);
                }
                // A stop-limit triggered is a limit from then on — filled at once, should the trade be through its price already.
                if o.kind == "stop_limit" && !(if o.buy { *print <= o.price } else { *print >= o.price }) {
                    tx.execute("UPDATE training_order SET kind = 'limit', trig = NULL WHERE id = $1", &[id]).await?;
                    tx.commit().await?;
                    return anyhow::Ok(Some(owner));
                }
                tx.execute("DELETE FROM training_order WHERE id = $1", &[id]).await?;
                // A limit rests on the book, a maker at its price; a stop goes at the market, at the trade that set it off.
                let (price, maker) = if o.kind == "limit" { (o.price, true) } else { (*print, false) };
                match take(&tx, &owner, &account, &o, price, maker).await? {
                    Ok((_, filled)) => past_filled(&tx, &owner, account.run, &o, filled).await?,
                    Err(why) => past(&tx, &owner, account.run, &o, &format!("rejected: {why}")).await?,
                }
                owner
            }
            Trigger::Exit { owner, symbol, level, fill, reason } => {
                let Some(account) = lock(&tx, owner).await? else { return anyhow::Ok(None) };
                let Some(p) = position(&tx, owner, symbol).await? else { return anyhow::Ok(None) };
                // Still the level it was reached at: not moved, not closed meanwhile. A liquidation, still past
                // where the position goes now, as read under the lock: a cross one's moves with the other coins.
                let price = match *reason {
                    "tp" => (p.tp == Some(*level)).then_some(*fill),
                    "sl" => (p.sl == Some(*level)).then_some(*fill),
                    _ => {
                        let marks = live.quotes();
                        let mark = |s: &str| marks.get(s).map(|q| q.mark);
                        let all = held(&tx, owner).await?;
                        liquidation_of(account.wallet, &all, symbol, mark).filter(|at| mark(symbol).is_some_and(|m| m > 0.0 && (m - at) * p.side.dir() <= 0.0))
                    }
                };
                let Some(price) = price else { return anyhow::Ok(None) };
                let liquidated = *reason == "liquidation";
                let deal = Deal {
                    buy: p.side == Side::Short,
                    qty: p.qty,
                    price,
                    fee_rate: if liquidated { 0.0 } else { TAKER },
                    tp: None,
                    sl: None,
                    reason,
                    oid: if liquidated { 0 } else { exit_oid(symbol, *reason == "tp") },
                    cloid: None,
                    crossed: true,
                };
                execute(&tx, owner, &account, symbol, &deal).await?;
                owner.clone()
            }
        };
        tx.commit().await?;
        tracing::debug!(?trigger, "training fill");
        anyhow::Ok(Some(owner))
    };
    match done.await {
        Ok(Some(owner)) => live.bump(&owner),
        Ok(None) => {}
        Err(e) => tracing::warn!(?trigger, error = %e, "training fill"),
    }
}

/// A funding time passed: every position held over it pays or takes it.
async fn settle(pool: &deadpool_postgres::Pool, live: &Live, symbol: &str, rate: f64, mark: f64, at: i64) -> anyhow::Result<()> {
    let mut client = pool.get().await?;
    let owners: Vec<String> = client
        .query("SELECT owner FROM training_position WHERE symbol = $1 AND opened_at <= $2", &[&symbol, &at])
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect();
    for owner in owners {
        let tx = client.transaction().await?;
        if let Some(account) = lock(&tx, &owner).await?
            && let Some(p) = position(&tx, &owner, symbol).await?.filter(|p| p.opened_at <= at)
        {
            let paid = funding_of(p.side, p.qty, mark, rate);
            tx.execute("UPDATE training_position SET funding = funding + $3 WHERE owner = $1 AND symbol = $2", &[&owner, &symbol, &paid]).await?;
            tx.execute("UPDATE training_account SET wallet = wallet + $2 WHERE owner = $1", &[&owner, &paid]).await?;
            let signed = p.qty * p.side.dir();
            tx.execute("INSERT INTO training_funding (owner, run, symbol, at, amount, rate, qty) VALUES ($1, $2, $3, $4, $5, $6, $7)", &[&owner, &account.run, &symbol, &at, &paid, &rate, &signed])
                .await?;
            tx.commit().await?;
            live.bump(&owner);
        } else {
            tx.commit().await?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- the API

/// What a browser not signed in is told.
const SIGN_IN_FIRST: &str = "sign in with Telegram to train";

/// Kept in memory with the sessions (`Sessions::is_account`), as every other account-only route asks: a query
/// for it was one of five round trips in each read of the account, the read every open Training page makes.
fn account_only(state: &AppState, owner: &str) -> ApiResult<()> {
    if state.sessions.is_account(owner) { Ok(()) } else { Err(ApiError::forbidden(SIGN_IN_FIRST)) }
}

/// A coin named as Binance names it, upper case: the shape alone. For what is already held (closed, its exits
/// moved), which a coin Binance has since delisted still is.
fn symbol_of(raw: &str) -> ApiResult<String> {
    let s = raw.trim().to_uppercase();
    if s.len() >= 5 && s.len() <= 24 && s.ends_with("USDT") && s.bytes().all(|b| b.is_ascii_alphanumeric()) {
        Ok(s)
    } else {
        Err(ApiError::bad_request(format!("{s} is not a coin training knows")))
    }
}

/// A coin to open on: one of Binance's USDT perpetuals trading now.
async fn tradable(state: &AppState, raw: &str) -> ApiResult<String> {
    let s = symbol_of(raw)?;
    if known(&s) || state.catalog.perp_rules().await.contains_key(&s) {
        Ok(s)
    } else {
        Err(ApiError::bad_request(format!("{s} is not one of Binance's USDT perpetuals trading now")))
    }
}

/// A coin's price, waited for while its first comes in: a coin no one followed is followed from now on.
async fn first_price(live: &Live, symbol: &str) -> ApiResult<f64> {
    live.want(symbol);
    let until = Instant::now() + FIRST_PRICE;
    loop {
        if let Some(q) = live.quote(symbol) {
            return Ok(q.last);
        }
        if Instant::now() >= until {
            return Err(ApiError(StatusCode::SERVICE_UNAVAILABLE, format!("no live price for {symbol} yet — try again in a moment")));
        }
        sleep(Duration::from_millis(100)).await;
    }
}

/// A positive finite number from the body, or `None` when absent or null.
fn price_field(b: &Map<String, Value>, key: &str) -> ApiResult<Option<f64>> {
    match b.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_f64().filter(|v| v.is_finite() && *v > 0.0).map(Some).ok_or_else(|| ApiError::bad_request(format!("{key} must be a positive number"))),
    }
}

/// A take profit and stop loss make sense for a position this way at `price`:
/// the profit past it, the stop short of it. `what` names the price in the answer: its entry, or the price now.
fn check_exits(side: Side, price: f64, what: &str, tp: Option<f64>, sl: Option<f64>) -> ApiResult<()> {
    let dir = side.dir();
    if tp.is_some_and(|tp| (tp - price) * dir <= 0.0) {
        return Err(ApiError::bad_request(format!("a {}'s take profit is {} {what}", side.id(), if dir > 0.0 { "above" } else { "below" })));
    }
    if sl.is_some_and(|sl| (sl - price) * dir >= 0.0) {
        return Err(ApiError::bad_request(format!("a {}'s stop loss is {} {what}", side.id(), if dir > 0.0 { "below" } else { "above" })));
    }
    Ok(())
}

fn quotes_json(live: &Live, symbols: &BTreeSet<String>) -> Value {
    let quotes = live.quotes();
    Value::Object(
        symbols
            .iter()
            .filter_map(|s| {
                let q = quotes.get(s)?;
                Some((s.clone(), json!({ "last": q.last, "mark": q.mark, "bid": q.bid, "ask": q.ask, "funding": q.funding, "nextFunding": q.next_funding, "at": q.at })))
            })
            .collect(),
    )
}

fn last_of(live: &Live, symbol: &str) -> ApiResult<f64> {
    live.quote(symbol).map(|q| q.last).ok_or_else(|| ApiError(StatusCode::SERVICE_UNAVAILABLE, "no live price yet — try again in a moment".into()))
}

fn order_json(o: &Resting) -> Value {
    json!({
        "id": o.id, "symbol": o.symbol, "side": side_word(o.buy), "kind": o.kind, "price": o.price, "trigger": o.trig, "qty": o.qty, "origQty": o.orig_qty,
        "reduceOnly": o.reduce_only, "tif": o.tif, "cloid": o.cloid, "tp": o.tp, "sl": o.sl, "createdAt": o.created_at,
    })
}

/// `GET /api/training/version`: a number that moves whenever the account
/// does — an order, a fill, funding — for a page to read the rest only then.
/// No database: asked every second by every page open on training.
pub async fn version(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let owner = owner(&headers)?;
    Ok(Json(json!({ "v": state.training.version(&owner) })))
}

/// `GET /api/training`: the account as it stands — cash, leverages, positions
/// with their liquidation prices, open orders — and the coins' live prices.
pub async fn state(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let owner = owner(&headers)?;
    let client = state.pool.get().await?;
    account_only(&state, &owner)?;
    // The account, its positions and its orders asked for together, on one connection: the read every open
    // Training page makes after each change, which under load queued for connections while the processor idled.
    const ACCOUNT: &str = "SELECT run, wallet, started_at, leverage, isolated FROM training_account WHERE owner = $1";
    let positions_sql = format!("SELECT {POSITION_COLUMNS}, symbol FROM training_position WHERE owner = $1 ORDER BY symbol");
    let orders_sql = format!("SELECT {ORDER_COLUMNS} FROM training_order WHERE owner = $1 ORDER BY created_at, id");
    let by: [&(dyn tokio_postgres::types::ToSql + Sync); 1] = [&owner];
    let (a, held_rows, order_rows) = tokio::try_join!(client.query_opt(ACCOUNT, &by), client.query(&positions_sql, &by), client.query(&orders_sql, &by))?;
    let a = match a {
        Some(a) => a,
        None => {
            ensure(&client, &owner).await?;
            client.query_one(ACCOUNT, &[&owner]).await?
        }
    };
    let wallet: f64 = a.get(1);
    let isolated = a.get::<_, Value>(4).as_object().cloned().unwrap_or_default();
    let set = a.get::<_, Value>(3).as_object().cloned().unwrap_or_default();
    // The coins followed, and every one this account has set, held or ordered.
    let mut symbols = state.training.followed();
    symbols.extend(set.keys().chain(isolated.keys()).cloned());
    let held: Vec<(String, Position)> = held_rows.iter().filter_map(|r| Some((r.get(15), position_of(r)?))).collect();
    symbols.extend(held.iter().map(|(s, _)| s.clone()));
    let marks = state.training.quotes();
    let positions: Vec<Value> = held
        .iter()
        .map(|(symbol, p)| {
            let liquidation = liquidation_of(wallet, &held, symbol, |s| marks.get(s).map(|q| q.mark)).unwrap_or(0.0);
            json!({
                "symbol": symbol, "side": p.side.id(), "qty": p.qty, "entry": p.entry, "leverage": p.leverage, "margin": p.margin, "cross": p.cross,
                "tp": p.tp, "sl": p.sl, "liquidation": liquidation, "openedAt": p.opened_at,
                "realized": p.realized, "fees": p.fees, "funding": p.funding,
                "tpId": exit_oid(symbol, true), "slId": exit_oid(symbol, false),
            })
        })
        .collect();
    let orders: Vec<Value> = order_rows.iter().map(|r| order_json(&resting_of(r))).collect();
    symbols.extend(orders.iter().filter_map(|o| o["symbol"].as_str().map(str::to_owned)));
    let cross: Map<String, Value> = symbols.iter().map(|s| (s.clone(), json!(isolated.get(s).and_then(Value::as_bool) != Some(true)))).collect();
    let leverage: Map<String, Value> = symbols.iter().map(|s| (s.clone(), json!(set.get(s).and_then(Value::as_i64).map_or(DEFAULT_LEVERAGE.min(max_leverage(s)), |l| l.clamp(1, max_leverage(s)))))).collect();
    let mmrs: Map<String, Value> = symbols.iter().map(|s| (s.clone(), json!(mmr(s)))).collect();
    Ok(Json(json!({
        "run": a.get::<_, i32>(0), "wallet": wallet, "startedAt": a.get::<_, i64>(2), "start": START,
        "leverage": leverage, "cross": cross, "maxLeverage": MAX_LEVERAGE, "maker": MAKER, "taker": TAKER, "mmr": mmrs, "minNotional": MIN_NOTIONAL,
        "positions": positions, "orders": orders, "quotes": quotes_json(&state.training, &symbols), "v": state.training.version(&owner),
    })))
}

/// An order's own id from the body: up to 64 letters, digits, `-`, `_`, `.`.
fn cloid_field(b: &Map<String, Value>) -> ApiResult<Option<String>> {
    match b.get("cloid") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(c)) if (1..=64).contains(&c.len()) && c.bytes().all(|x| x.is_ascii_alphanumeric() || b"-_.".contains(&x)) => Ok(Some(c.clone())),
        _ => Err(ApiError::bad_request("cloid is up to 64 letters, digits, -, _ and .")),
    }
}

/// `POST /api/training/orders` `{symbol, side: buy|sell, type: market|limit|stop|stop_limit, qty,
/// price?, trigger?, tif?: gtc|alo|ioc, reduceOnly?, tp?, sl?, cloid?}`, as an exchange takes them:
/// a market order fills at the last trade, as a taker; a limit rests until a
/// trade reaches it and fills as a maker — or, priced through the market,
/// fills at once as a market order would (post only: refused; immediate or
/// cancel: cancelled when it is not through); a stop waits for a trade to
/// cross its trigger, then goes at the market (stop_limit: rests at its price).
pub async fn order(State(state): State<AppState>, headers: HeaderMap, Json(body): Json<Value>) -> ApiResult<(StatusCode, Json<Value>)> {
    let owner = owner(&headers)?;
    let b = body.as_object().ok_or_else(|| ApiError::bad_request("body must be a JSON object"))?;
    let symbol = tradable(&state, b.get("symbol").and_then(Value::as_str).unwrap_or("")).await?;
    let buy = match b.get("side").and_then(Value::as_str) {
        Some("buy") => true,
        Some("sell") => false,
        _ => return Err(ApiError::bad_request("side is buy or sell")),
    };
    let kind = match b.get("type").and_then(Value::as_str) {
        Some(k @ ("market" | "limit" | "stop" | "stop_limit")) => k,
        _ => return Err(ApiError::bad_request("type is market, limit, stop or stop_limit")),
    };
    let tif = match b.get("tif").and_then(Value::as_str) {
        None => "gtc",
        Some(t @ ("gtc" | "alo" | "ioc")) => t,
        _ => return Err(ApiError::bad_request("tif is gtc, alo or ioc")),
    };
    let reduce_only = b.get("reduceOnly").and_then(Value::as_bool).unwrap_or(false);
    let cloid = cloid_field(b)?;
    let qty = price_field(b, "qty")?.ok_or_else(|| ApiError::bad_request("qty must be a positive number"))?;
    let (tp, sl) = (price_field(b, "tp")?, price_field(b, "sl")?);
    let last = first_price(&state.training, &symbol).await?;
    let quote = state.training.quote(&symbol).unwrap_or_default();
    // What a taker gets now: the ask for a buy, the bid for a sell.
    let taker = quote.touch(buy, now_ms());
    let price = match kind {
        "limit" | "stop_limit" => Some(price_field(b, "price")?.ok_or_else(|| ApiError::bad_request("a limit needs its price"))?),
        _ => None,
    };
    let trigger = match kind {
        "stop" | "stop_limit" => Some(price_field(b, "trigger")?.ok_or_else(|| ApiError::bad_request("a stop needs its trigger"))?),
        _ => None,
    };
    if trigger.is_some_and(|t| t == last) {
        return Err(ApiError::bad_request("the trigger is the price now: a market or limit order does that"));
    }
    let through = kind == "limit" && price.is_some_and(|p| quote.crosses(buy, p, now_ms()));
    if through && tif == "alo" {
        return Err(ApiError::bad_request("post only, and it would have crossed the book"));
    }
    let now_fill = kind == "market" || through;
    let ioc_miss = kind == "limit" && tif == "ioc" && !through;
    let fill_at = if now_fill { taker } else { trigger.or(price).unwrap_or(last) };
    if !reduce_only && qty * fill_at < MIN_NOTIONAL {
        return Err(ApiError::bad_request(format!("an order is worth at least {MIN_NOTIONAL} USDT")));
    }

    let mut client = state.pool.get().await?;
    account_only(&state, &owner)?;
    ensure(&client, &owner).await?;
    let tx = client.transaction().await?;
    let account = lock(&tx, &owner).await?.ok_or_else(|| ApiError::not_found("no training account"))?;
    let held = position(&tx, &owner, &symbol).await?;
    let against = held.as_ref().filter(|p| p.side != Side::of_order(buy)).map_or(0.0, |p| p.qty);
    if reduce_only && against <= DUST {
        return Err(ApiError::bad_request("reduce only, and there is no position for it to reduce"));
    }
    let opens = if reduce_only { 0.0 } else { (qty - against).max(0.0) };
    // A take profit and stop loss go with what the order opens or adds to. A stop past where the position
    // would be liquidated is taken, as the exchanges take it: the liquidation simply comes first.
    if opens > 0.0 && (tp.is_some() || sl.is_some()) {
        check_exits(Side::of_order(buy), fill_at, "its entry", tp, sl)?;
    }
    let id: i64 = tx.query_one("SELECT nextval('training_order_id_seq')", &[]).await?.get(0);
    let mut o = Resting {
        id,
        symbol: symbol.clone(),
        buy,
        kind: kind.to_owned(),
        price: price.or(trigger).unwrap_or(last),
        trig: trigger,
        above: trigger.is_some_and(|t| t > last),
        qty,
        orig_qty: qty,
        reduce_only,
        tif: tif.to_owned(),
        cloid,
        tp: if opens > 0.0 { tp } else { None },
        sl: if opens > 0.0 { sl } else { None },
        created_at: now_ms(),
    };
    let answer = if ioc_miss {
        past(&tx, &owner, account.run, &o, "cancelled: nothing filled at once").await?;
        json!({ "order": id, "status": "cancelled" })
    } else if now_fill {
        let (outcome, filled) = take(&tx, &owner, &account, &o, taker, false).await?.map_err(ApiError::bad_request)?;
        o.price = taker;
        past_filled(&tx, &owner, account.run, &o, filled).await?;
        json!({ "order": id, "status": "filled", "filled": { "price": taker, "qty": filled }, "closed": outcome.closed.is_some() })
    } else {
        let count: i64 = tx.query_one("SELECT count(*) FROM training_order WHERE owner = $1", &[&owner]).await?.get(0);
        if count >= MAX_ORDERS {
            return Err(ApiError::bad_request(format!("at most {MAX_ORDERS} open orders")));
        }
        insert_order(&tx, &owner, &o).await?;
        let free = available(&tx, &owner, &account).await?;
        if free < -1e-6 {
            return Err(ApiError::bad_request(format!("not enough margin: this takes {:.2} USDT more than is free", -free)));
        }
        json!({ "order": id, "status": "open" })
    };
    tx.commit().await?;
    state.training.bump(&owner);
    state.training.changed.notify_one();
    Ok((StatusCode::CREATED, Json(answer)))
}

/// `PATCH /api/training/orders/{id}` `{price?, trigger?, qty?}`: a resting
/// order moved or resized. A limit moved through the market fills there, as a
/// taker; a post only is refused instead.
pub async fn amend(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    let owner = owner(&headers)?;
    let b = body.as_object().ok_or_else(|| ApiError::bad_request("body must be a JSON object"))?;
    let (price, trigger, qty) = (price_field(b, "price")?, price_field(b, "trigger")?, price_field(b, "qty")?);
    if price.is_none() && trigger.is_none() && qty.is_none() {
        return Err(ApiError::bad_request("give a price, a trigger or a qty"));
    }
    let mut client = state.pool.get().await?;
    account_only(&state, &owner)?;
    let tx = client.transaction().await?;
    let account = lock(&tx, &owner).await?.ok_or_else(|| ApiError::not_found("no training account"))?;
    let mut o = tx
        .query_opt(&format!("SELECT {ORDER_COLUMNS} FROM training_order WHERE id = $1 AND owner = $2 FOR UPDATE"), &[&id, &owner])
        .await?
        .as_ref()
        .map(resting_of)
        .ok_or_else(|| ApiError::not_found(format!("order {id} is no longer open: filled or cancelled")))?;
    let last = last_of(&state.training, &o.symbol)?;
    if let Some(q) = qty {
        o.orig_qty = o.orig_qty.max(q);
        o.qty = q;
    }
    if let Some(t) = trigger {
        if o.trig.is_none() {
            return Err(ApiError::bad_request("a limit has no trigger: move its price"));
        }
        if t == last {
            return Err(ApiError::bad_request("the trigger is the price now"));
        }
        o.trig = Some(t);
        o.above = t > last;
        if o.kind == "stop" {
            o.price = t;
        }
    }
    if let Some(p) = price {
        if o.kind == "stop" {
            return Err(ApiError::bad_request("a stop goes at the market: move its trigger"));
        }
        o.price = p;
    }
    let quote = state.training.quote(&o.symbol).unwrap_or_default();
    if o.kind == "limit" && quote.crosses(o.buy, o.price, now_ms()) {
        if o.tif == "alo" {
            return Err(ApiError::bad_request("post only, and it would have crossed the book"));
        }
        let taker = quote.touch(o.buy, now_ms());
        tx.execute("DELETE FROM training_order WHERE id = $1", &[&id]).await?;
        let (_, filled) = take(&tx, &owner, &account, &o, taker, false).await?.map_err(ApiError::bad_request)?;
        o.price = taker;
        past_filled(&tx, &owner, account.run, &o, filled).await?;
        tx.commit().await?;
        state.training.bump(&owner);
        state.training.changed.notify_one();
        return Ok(Json(json!({ "id": id, "status": "filled", "filled": { "price": taker, "qty": filled } })));
    }
    tx.execute("UPDATE training_order SET price = $2, trig = $3, above = $4, qty = $5, orig_qty = $6 WHERE id = $1", &[&id, &o.price, &o.trig, &o.above, &o.qty, &o.orig_qty]).await?;
    if available(&tx, &owner, &account).await? < -1e-6 {
        return Err(ApiError::bad_request("not enough margin for that"));
    }
    tx.commit().await?;
    state.training.bump(&owner);
    state.training.changed.notify_one();
    Ok(Json(json!({ "id": id, "status": "open" })))
}

/// `DELETE /api/training/orders/{id}`: an order cancelled; a position's own
/// take profit or stop loss (an id below zero) taken off it.
pub async fn cancel(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    let owner = owner(&headers)?;
    let mut client = state.pool.get().await?;
    account_only(&state, &owner)?;
    let tx = client.transaction().await?;
    let account = lock(&tx, &owner).await?.ok_or_else(|| ApiError::not_found("no training account"))?;
    let held: Vec<String> = if id < 0 { tx.query("SELECT symbol FROM training_position WHERE owner = $1", &[&owner]).await?.iter().map(|r| r.get(0)).collect() } else { Vec::new() };
    if let Some((symbol, tp)) = exit_of_oid(id, &held) {
        let column = if tp { "tp" } else { "sl" };
        let n = tx.execute(&format!("UPDATE training_position SET {column} = NULL WHERE owner = $1 AND symbol = $2 AND {column} IS NOT NULL"), &[&owner, &symbol]).await?;
        if n == 0 {
            return Err(ApiError::not_found(format!("order {id} is no longer open: filled or cancelled")));
        }
    } else {
        let o = tx
            .query_opt(&format!("DELETE FROM training_order WHERE id = $1 AND owner = $2 RETURNING {ORDER_COLUMNS}"), &[&id, &owner])
            .await?
            .as_ref()
            .map(resting_of)
            .ok_or_else(|| ApiError::not_found(format!("order {id} is no longer open: filled or cancelled")))?;
        past(&tx, &owner, account.run, &o, "cancelled").await?;
    }
    tx.commit().await?;
    state.training.bump(&owner);
    state.training.changed.notify_one();
    Ok(Json(json!({ "id": id })))
}

/// A market order made here, for a close or a turn: kept in the history as the others are.
fn market(id: i64, symbol: &str, buy: bool, qty: f64, reduce_only: bool) -> Resting {
    Resting {
        id,
        symbol: symbol.to_owned(),
        buy,
        kind: "market".into(),
        price: 0.0,
        trig: None,
        above: false,
        qty,
        orig_qty: qty,
        reduce_only,
        tif: "ioc".into(),
        cloid: None,
        tp: None,
        sl: None,
        created_at: now_ms(),
    }
}

/// `POST /api/training/positions/{symbol}/close` `{qty?}`: closed at the last
/// trade, all of it or `qty` of it, as a taker.
pub async fn close(State(state): State<AppState>, headers: HeaderMap, Path(symbol): Path<String>, body: Option<Json<Value>>) -> ApiResult<Json<Value>> {
    let owner = owner(&headers)?;
    let symbol = symbol_of(&symbol)?;
    let body = body.map_or(Value::Null, |Json(b)| b);
    let part = body.as_object().map(|b| price_field(b, "qty")).transpose()?.flatten();
    let mut client = state.pool.get().await?;
    account_only(&state, &owner)?;
    let tx = client.transaction().await?;
    let account = lock(&tx, &owner).await?.ok_or_else(|| ApiError::not_found("no training account"))?;
    let p = position(&tx, &owner, &symbol).await?.ok_or_else(|| ApiError::not_found(format!("no {symbol} position")))?;
    // Its price after the position: a coin not held is "no position", not "no price yet".
    let last = last_of(&state.training, &symbol)?;
    let qty = part.map_or(p.qty, |q| q.min(p.qty));
    let id: i64 = tx.query_one("SELECT nextval('training_order_id_seq')", &[]).await?.get(0);
    let mut o = market(id, &symbol, p.side == Side::Short, qty, true);
    let at = state.training.quote(&symbol).map_or(last, |q| q.touch(o.buy, now_ms()));
    let (outcome, _) = take(&tx, &owner, &account, &o, at, false).await?.map_err(ApiError::bad_request)?;
    o.price = at;
    past(&tx, &owner, account.run, &o, "filled").await?;
    tx.commit().await?;
    state.training.bump(&owner);
    state.training.changed.notify_one();
    Ok(Json(json!({ "price": at, "qty": qty, "closed": outcome.closed.is_some() })))
}

/// What turning a position around at `price` puts up — the margin of as much
/// the other way, and the taker fee on both — and what closing it gives back
/// first: its margin, with what it made.
fn turn_cost(p: &Position, price: f64) -> (f64, f64) {
    let need = p.qty * price / p.leverage as f64 + 2.0 * p.qty * price * TAKER;
    let freed = p.margin + (price - p.entry) * p.side.dir() * p.qty;
    (need, freed)
}

/// `POST /api/training/positions/{symbol}/reverse`: the position turned the
/// other way at the last trade, as a taker, in one fill — closed, and as much
/// opened against it at its leverage, with no take profit or stop loss.
pub async fn reverse(State(state): State<AppState>, headers: HeaderMap, Path(symbol): Path<String>) -> ApiResult<Json<Value>> {
    let owner = owner(&headers)?;
    let symbol = symbol_of(&symbol)?;
    let mut client = state.pool.get().await?;
    account_only(&state, &owner)?;
    let tx = client.transaction().await?;
    let account = lock(&tx, &owner).await?.ok_or_else(|| ApiError::not_found("no training account"))?;
    // Read here, in the fill's own transaction: a stop or a partial close a
    // moment before leaves a different size to turn than the page last saw.
    let p = position(&tx, &owner, &symbol).await?.ok_or_else(|| ApiError::not_found(format!("no {symbol} position")))?;
    let last = last_of(&state.training, &symbol)?;
    // Turned at the best price on the side it takes from: a long sells to the bid.
    let last = state.training.quote(&symbol).map_or(last, |q| q.touch(p.side == Side::Short, now_ms()));
    if p.qty * last < MIN_NOTIONAL {
        return Err(ApiError::bad_request(format!("an order is worth at least {MIN_NOTIONAL} USDT")));
    }
    let (need, freed) = turn_cost(&p, last);
    let free = available(&tx, &owner, &account).await? + freed;
    if need > free + 1e-6 {
        return Err(ApiError::bad_request(format!("not enough margin to reverse: this takes {need:.2} USDT, {free:.2} is free")));
    }
    let id: i64 = tx.query_one("SELECT nextval('training_order_id_seq')", &[]).await?.get(0);
    let mut o = market(id, &symbol, p.side == Side::Short, 2.0 * p.qty, false);
    let (outcome, _) = take(&tx, &owner, &account, &o, last, false).await?.map_err(ApiError::bad_request)?;
    o.price = last;
    past(&tx, &owner, account.run, &o, "filled").await?;
    tx.commit().await?;
    state.training.bump(&owner);
    state.training.changed.notify_one();
    Ok(Json(json!({ "price": last, "qty": p.qty, "side": outcome.position.map(|p| p.side.id()) })))
}

/// `PATCH /api/training/positions/{symbol}` `{tp?, sl?}`: a position's take
/// profit and stop loss set, or cleared with null.
pub async fn exits(State(state): State<AppState>, headers: HeaderMap, Path(symbol): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    let owner = owner(&headers)?;
    let symbol = symbol_of(&symbol)?;
    let b = body.as_object().ok_or_else(|| ApiError::bad_request("body must be a JSON object"))?;
    let mut client = state.pool.get().await?;
    account_only(&state, &owner)?;
    let tx = client.transaction().await?;
    lock(&tx, &owner).await?.ok_or_else(|| ApiError::not_found("no training account"))?;
    let mut p = position(&tx, &owner, &symbol).await?.ok_or_else(|| ApiError::not_found(format!("no {symbol} position")))?;
    if b.contains_key("tp") {
        p.tp = price_field(b, "tp")?;
    }
    if b.contains_key("sl") {
        p.sl = price_field(b, "sl")?;
    }
    let reference = state.training.quote(&symbol).map_or(p.entry, |q| q.last);
    check_exits(p.side, reference, "the price now", p.tp, p.sl)?;
    // A stop past the liquidation price is taken, as in `order`: the liquidation simply comes first.
    save(&tx, &owner, &symbol, Some(&p)).await?;
    tx.commit().await?;
    state.training.bump(&owner);
    state.training.changed.notify_one();
    Ok(Json(json!({ "tp": p.tp, "sl": p.sl })))
}

/// `POST /api/training/positions/{symbol}/margin` `{usd}`: margin added to a
/// position from what is free, which moves its liquidation away.
pub async fn margin(State(state): State<AppState>, headers: HeaderMap, Path(symbol): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    let owner = owner(&headers)?;
    let symbol = symbol_of(&symbol)?;
    let b = body.as_object().ok_or_else(|| ApiError::bad_request("body must be a JSON object"))?;
    let usd = price_field(b, "usd")?.ok_or_else(|| ApiError::bad_request("usd must be a positive number"))?;
    let mut client = state.pool.get().await?;
    account_only(&state, &owner)?;
    let tx = client.transaction().await?;
    let account = lock(&tx, &owner).await?.ok_or_else(|| ApiError::not_found("no training account"))?;
    let mut p = position(&tx, &owner, &symbol).await?.ok_or_else(|| ApiError::not_found(format!("no {symbol} position")))?;
    if p.cross {
        return Err(ApiError::bad_request(format!("the {symbol} position is cross: the whole account's cash is its margin")));
    }
    let free = available(&tx, &owner, &account).await?;
    if usd > free + 1e-6 {
        return Err(ApiError::bad_request(format!("{free:.2} USDT is free")));
    }
    p.margin += usd;
    save(&tx, &owner, &symbol, Some(&p)).await?;
    tx.commit().await?;
    state.training.bump(&owner);
    state.training.changed.notify_one();
    Ok(Json(json!({ "margin": p.margin, "liquidation": p.liquidation(mmr(&symbol)) })))
}

/// `GET /api/training/markets`: every coin training trades, with Binance's steps for its orders and training's
/// least order, leverage and maintenance for it (one least order for all: Binance's own is up to 100 on a few).
pub async fn markets(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let rules = state.catalog.perp_rules().await;
    let mut list: Vec<&tradoor_venues::binance::PerpRules> = rules.values().collect();
    list.sort_by(|a, b| a.symbol.cmp(&b.symbol));
    let markets: Vec<Value> = list
        .iter()
        .map(|r| json!({ "symbol": r.symbol, "coin": r.base, "tick": r.tick, "step": r.step, "minQty": r.min_qty, "minNotional": MIN_NOTIONAL, "maxLeverage": max_leverage(&r.symbol), "mmr": mmr(&r.symbol) }))
        .collect();
    Ok(Json(json!({ "markets": markets })))
}

/// `POST /api/training/watch/{symbol}`: a coin on a chart, followed for the next ten minutes; its price once in.
pub async fn watch(State(state): State<AppState>, headers: HeaderMap, Path(symbol): Path<String>) -> ApiResult<Json<Value>> {
    owner(&headers)?;
    let symbol = tradable(&state, &symbol).await?;
    first_price(&state.training, &symbol).await?;
    Ok(Json(quotes_json(&state.training, &BTreeSet::from([symbol]))))
}

/// A position's margin at a new leverage: cross, what its size at its entry takes at it; isolated, raised only,
/// the margin it has (the rest stays behind it, as on Binance).
fn relevered_margin(p: &Position, lev: i64) -> f64 {
    if p.cross { p.entry * p.qty / lev as f64 } else { p.margin }
}

/// `PUT /api/training/leverage/{symbol}` `{leverage, cross?}`: a coin's leverage, 1 to
/// 100, and its margin, cross or isolated; its resting limits take margin at it. With a position open the
/// leverage changes (see `relevered_margin`), the margin mode does not.
pub async fn leverage(State(state): State<AppState>, headers: HeaderMap, Path(symbol): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    let owner = owner(&headers)?;
    let symbol = tradable(&state, &symbol).await?;
    let most = max_leverage(&symbol);
    let lev = body.get("leverage").and_then(Value::as_i64).filter(|l| (1..=most).contains(l)).ok_or_else(|| ApiError::bad_request(format!("leverage is 1 to {most}")))?;
    let cross = match body.get("cross") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_bool().ok_or_else(|| ApiError::bad_request("cross is true or false"))?),
    };
    let mut client = state.pool.get().await?;
    account_only(&state, &owner)?;
    ensure(&client, &owner).await?;
    let tx = client.transaction().await?;
    let mut account = lock(&tx, &owner).await?.ok_or_else(|| ApiError::not_found("no training account"))?;
    let cross = cross.unwrap_or_else(|| account.cross_of(&symbol));
    // With a position open its leverage changes as on Binance: its margin mode stays; a cross position's margin
    // is worked out again at the new leverage; an isolated one keeps its margin when raised and is not lowered.
    let held = position(&tx, &owner, &symbol).await?;
    let open = held.is_some();
    if let Some(mut p) = held {
        if p.cross != cross {
            return Err(ApiError::bad_request(format!("close the {symbol} position to change its margin to {}", if cross { "cross" } else { "isolated" })));
        }
        if !p.cross && lev < p.leverage {
            return Err(ApiError::bad_request(format!("an isolated position's leverage is not lowered while it is open: add margin to {symbol} instead")));
        }
        p.margin = relevered_margin(&p, lev);
        p.leverage = lev;
        save(&tx, &owner, &symbol, Some(&p)).await?;
    }
    account.leverage.insert(symbol.clone(), json!(lev));
    if available(&tx, &owner, &account).await? < -1e-6 {
        let what = if open { "position and orders" } else { "resting orders" };
        return Err(ApiError::bad_request(format!("at {lev}×, the {symbol} {what} take more margin than is free")));
    }
    tx.execute(
        "UPDATE training_account SET leverage = jsonb_set(leverage, ARRAY[$2], to_jsonb($3::int)), isolated = jsonb_set(isolated, ARRAY[$2], to_jsonb($4::bool)) WHERE owner = $1",
        &[&owner, &symbol, &(lev as i32), &!cross],
    )
    .await?;
    tx.commit().await?;
    state.training.bump(&owner);
    Ok(Json(json!({ "symbol": symbol, "leverage": lev, "cross": cross })))
}

/// `POST /api/training/reset`: a new run at 100,000, the open positions and
/// orders gone. The runs before stay in the history.
pub async fn reset(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let owner = owner(&headers)?;
    let mut client = state.pool.get().await?;
    account_only(&state, &owner)?;
    ensure(&client, &owner).await?;
    let tx = client.transaction().await?;
    lock(&tx, &owner).await?;
    tx.execute("DELETE FROM training_position WHERE owner = $1", &[&owner]).await?;
    tx.execute("DELETE FROM training_order WHERE owner = $1", &[&owner]).await?;
    let run: i32 = tx
        .query_one("UPDATE training_account SET run = run + 1, wallet = $2, started_at = $3 WHERE owner = $1 RETURNING run", &[&owner, &START, &now_ms()])
        .await?
        .get(0);
    tx.commit().await?;
    state.training.bump(&owner);
    state.training.changed.notify_one();
    Ok(Json(json!({ "run": run })))
}

async fn current_run(state: &AppState, client: &tokio_postgres::Client, owner: &str) -> ApiResult<i32> {
    account_only(state, owner)?;
    // Made on the first read only: an insert at every read wrote to the table for nothing.
    if let Some(r) = client.query_opt("SELECT run FROM training_account WHERE owner = $1", &[&owner]).await? {
        return Ok(r.get(0));
    }
    ensure(client, owner).await?;
    Ok(client.query_one("SELECT run FROM training_account WHERE owner = $1", &[&owner]).await?.get(0))
}

/// `GET /api/training/fills`: the run's latest fills, newest first.
pub async fn fills(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let owner = owner(&headers)?;
    let client = state.pool.get().await?;
    let run = current_run(&state, &client, &owner).await?;
    let fills: Vec<Value> = client
        .query("SELECT id, symbol, buy, price, qty, fee, pnl, dir, oid, cloid, crossed, at FROM training_fill WHERE owner = $1 AND run = $2 ORDER BY id DESC LIMIT $3", &[&owner, &run, &MAX_FILLS])
        .await?
        .iter()
        .map(|r| {
            json!({
                "id": r.get::<_, i64>(0), "symbol": r.get::<_, String>(1), "buy": r.get::<_, bool>(2), "price": r.get::<_, f64>(3), "qty": r.get::<_, f64>(4),
                "fee": r.get::<_, f64>(5), "pnl": r.get::<_, f64>(6), "dir": r.get::<_, String>(7), "oid": r.get::<_, i64>(8), "cloid": r.get::<_, Option<String>>(9),
                "crossed": r.get::<_, bool>(10), "at": r.get::<_, i64>(11),
            })
        })
        .collect();
    Ok(Json(json!({ "fills": fills })))
}

/// `GET /api/training/orders/past`: the run's orders no longer open, latest first.
pub async fn past_orders(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let owner = owner(&headers)?;
    let client = state.pool.get().await?;
    let run = current_run(&state, &client, &owner).await?;
    let orders: Vec<Value> = client
        .query(
            "SELECT id, symbol, side, kind, price, trig, qty, orig_qty, reduce_only, tif, cloid, status, created_at, status_at
             FROM training_past_order WHERE owner = $1 AND run = $2 ORDER BY status_at DESC LIMIT $3",
            &[&owner, &run, &MAX_PAST],
        )
        .await?
        .iter()
        .map(|r| {
            json!({
                "id": r.get::<_, i64>(0), "symbol": r.get::<_, String>(1), "side": r.get::<_, String>(2), "kind": r.get::<_, String>(3), "price": r.get::<_, f64>(4),
                "trigger": r.get::<_, Option<f64>>(5), "qty": r.get::<_, f64>(6), "origQty": r.get::<_, f64>(7), "reduceOnly": r.get::<_, bool>(8), "tif": r.get::<_, String>(9),
                "cloid": r.get::<_, Option<String>>(10), "status": r.get::<_, String>(11), "createdAt": r.get::<_, i64>(12), "statusAt": r.get::<_, i64>(13),
            })
        })
        .collect();
    Ok(Json(json!({ "orders": orders })))
}

#[derive(Deserialize)]
pub struct SinceQuery {
    since: Option<i64>,
}

/// `GET /api/training/funding?since=`: the run's funding payments, newest first.
pub async fn funding(State(state): State<AppState>, headers: HeaderMap, Query(q): Query<SinceQuery>) -> ApiResult<Json<Value>> {
    let owner = owner(&headers)?;
    let client = state.pool.get().await?;
    let run = current_run(&state, &client, &owner).await?;
    let since = q.since.unwrap_or(0);
    let rows: Vec<Value> = client
        .query("SELECT symbol, at, amount, rate, qty FROM training_funding WHERE owner = $1 AND run = $2 AND at >= $3 ORDER BY at DESC LIMIT $4", &[&owner, &run, &since, &MAX_FILLS])
        .await?
        .iter()
        .map(|r| json!({ "symbol": r.get::<_, String>(0), "at": r.get::<_, i64>(1), "amount": r.get::<_, f64>(2), "rate": r.get::<_, f64>(3), "qty": r.get::<_, f64>(4) }))
        .collect();
    Ok(Json(json!({ "funding": rows })))
}

#[derive(Deserialize)]
pub struct RunQuery {
    run: Option<i32>,
}

/// `GET /api/training/trades?run=`: a run's closed trades, latest first; the
/// current run's by default.
pub async fn history(State(state): State<AppState>, headers: HeaderMap, Query(q): Query<RunQuery>) -> ApiResult<Json<Value>> {
    let owner = owner(&headers)?;
    let client = state.pool.get().await?;
    account_only(&state, &owner)?;
    ensure(&client, &owner).await?;
    let current: i32 = client.query_one("SELECT run FROM training_account WHERE owner = $1", &[&owner]).await?.get(0);
    let run = q.run.unwrap_or(current);
    let trades: Vec<Value> = client
        .query(
            "SELECT id, symbol, side, qty, entry, exit, leverage, margin, pnl, fees, funding, reason, tp, sl, opened_at, closed_at
             FROM training_trade WHERE owner = $1 AND run = $2 ORDER BY closed_at DESC, id DESC LIMIT $3",
            &[&owner, &run, &MAX_TRADES],
        )
        .await?
        .iter()
        .map(|r| {
            let (pnl, fees, funding): (f64, f64, f64) = (r.get(8), r.get(9), r.get(10));
            json!({
                "id": r.get::<_, i64>(0), "symbol": r.get::<_, String>(1), "side": r.get::<_, String>(2), "qty": r.get::<_, f64>(3),
                "entry": r.get::<_, f64>(4), "exit": r.get::<_, f64>(5), "leverage": r.get::<_, i32>(6), "margin": r.get::<_, f64>(7),
                "pnl": pnl, "fees": fees, "funding": funding, "net": pnl - fees + funding, "reason": r.get::<_, String>(11),
                "tp": r.get::<_, Option<f64>>(12), "sl": r.get::<_, Option<f64>>(13), "openedAt": r.get::<_, i64>(14), "closedAt": r.get::<_, i64>(15),
            })
        })
        .collect();
    let runs: Vec<Value> = client
        .query(
            "SELECT run, count(*), coalesce(sum(pnl - fees + funding), 0), min(opened_at), max(closed_at) FROM training_trade WHERE owner = $1 GROUP BY run ORDER BY run DESC",
            &[&owner],
        )
        .await?
        .iter()
        .map(|r| json!({ "run": r.get::<_, i32>(0), "trades": r.get::<_, i64>(1), "net": r.get::<_, f64>(2), "from": r.get::<_, Option<i64>>(3), "to": r.get::<_, Option<i64>>(4) }))
        .collect();
    Ok(Json(json!({ "run": run, "current": current, "trades": trades, "runs": runs })))
}

#[cfg(test)]
mod scenarios;

#[cfg(test)]
mod tests {
    use super::*;

    fn long(qty: f64, entry: f64, leverage: i64) -> Position {
        fill(None, true, qty, entry, 0.0, leverage, None, None, 0).position.unwrap()
    }

    #[test]
    fn an_order_the_positions_way_adds_at_the_average() {
        let first = fill(None, true, 1.0, 100.0, TAKER, 10, Some(120.0), Some(90.0), 1);
        let p = first.position.clone().unwrap();
        assert_eq!((p.qty, p.entry, p.margin, p.tp, p.sl), (1.0, 100.0, 10.0, Some(120.0), Some(90.0)));
        assert!((first.cash + 0.05).abs() < 1e-12, "the taker fee on 100");
        let more = fill(Some(p), true, 1.0, 110.0, 0.0, 99, None, None, 2).position.unwrap();
        assert_eq!((more.qty, more.entry, more.margin, more.leverage, more.peak), (2.0, 105.0, 21.0, 10, 2.0), "the position keeps its own leverage");
        assert_eq!((more.tp, more.sl, more.opened_at), (Some(120.0), Some(90.0), 1));
    }

    #[test]
    fn the_other_way_takes_off_closes_and_turns_around() {
        let p = long(2.0, 100.0, 10);
        let half = fill(Some(p), false, 1.0, 110.0, 0.0, 10, None, None, 5);
        let p = half.position.clone().unwrap();
        assert_eq!((half.cash, p.qty, p.margin, p.realized, half.closed), (10.0, 1.0, 10.0, 10.0, None));
        // Two more sold: the last coin closed at 90, then one short opened there.
        let turn = fill(Some(p), false, 2.0, 90.0, 0.0, 5, None, None, 9);
        let c = turn.closed.unwrap();
        assert_eq!((c.side, c.qty, c.entry, c.exit, c.pnl, c.margin), (Side::Long, 2.0, 100.0, 100.0, 0.0, 20.0), "+10 at 110, −10 at 90: out at an average 100");
        let s = turn.position.unwrap();
        assert_eq!((s.side, s.qty, s.entry, s.leverage, s.opened_at), (Side::Short, 1.0, 90.0, 5, 9));
        assert_eq!(turn.cash, -10.0);
    }

    #[test]
    fn a_trade_taken_off_in_part_then_added_to_adds_up() {
        // Long 2 at 100; 1 sold at 110 (+10); 1 bought at 130 (the average now 115); 2 sold at 120 (+10).
        let p = long(2.0, 100.0, 10);
        let p = fill(Some(p), false, 1.0, 110.0, 0.0, 10, None, None, 2).position.unwrap();
        let p = fill(Some(p), true, 1.0, 130.0, 0.0, 10, None, None, 3).position.unwrap();
        assert_eq!(p.entry, 115.0);
        let c = fill(Some(p), false, 2.0, 120.0, 0.0, 10, None, None, 4).closed.unwrap();
        assert!((c.pnl - 20.0).abs() < 1e-9);
        assert!((c.exit - 350.0 / 3.0).abs() < 1e-9 && (c.entry - 110.0).abs() < 1e-9, "the coins closed came in at 110 on average, not the last 115");
        assert!(((c.exit - c.entry) * c.qty - c.pnl).abs() < 1e-9, "entry, exit and size give its P&L");
        // A short the same way.
        let s = fill(None, false, 2.0, 100.0, 0.0, 10, None, None, 1).position.unwrap();
        let s = fill(Some(s), true, 1.0, 90.0, 0.0, 10, None, None, 2).position.unwrap();
        let s = fill(Some(s), false, 1.0, 70.0, 0.0, 10, None, None, 3).position.unwrap();
        let c = fill(Some(s), true, 2.0, 80.0, 0.0, 10, None, None, 4).closed.unwrap();
        assert!(((c.entry - c.exit) * c.qty - c.pnl).abs() < 1e-9);
    }

    #[test]
    fn reversing_closes_the_position_and_opens_as_much_the_other_way_bare() {
        let p = fill(None, true, 2.0, 100.0, 0.0, 10, Some(120.0), Some(90.0), 1).position.unwrap();
        // Closing at 110 gives back its 20 of margin and the 20 it made; the short puts up 22, and 0.22 of fees.
        let (need, freed) = turn_cost(&p, 110.0);
        assert!((need - 22.22).abs() < 1e-9 && (freed - 40.0).abs() < 1e-9);
        let turn = fill(Some(p), false, 4.0, 110.0, TAKER, 10, None, None, 7);
        let c = turn.closed.unwrap();
        assert_eq!((c.side, c.qty, c.exit, c.pnl), (Side::Long, 2.0, 110.0, 20.0));
        let s = turn.position.unwrap();
        assert_eq!((s.side, s.qty, s.entry, s.leverage, s.tp, s.sl, s.opened_at), (Side::Short, 2.0, 110.0, 10, None, None, 7), "its own take profit and stop loss do not carry over");
        assert!((turn.cash - (20.0 - 0.22)).abs() < 1e-9, "what it made, less a taker fee each way");
    }

    #[test]
    fn a_position_is_liquidated_where_its_margin_is_down_to_the_maintenance() {
        // 100x on 100: one coin's margin is 1, so a long goes near 99.4 at a 0.4% maintenance.
        let p = long(1.0, 100.0, 100);
        let at = p.liquidation(0.004);
        assert!((at - 99.0 / 0.996).abs() < 1e-9);
        assert!((1.0 + (at - 100.0) - at * 0.004).abs() < 1e-9, "what is left of the margin is the maintenance margin");
        let s = fill(None, false, 1.0, 100.0, 0.0, 100, None, None, 0).position.unwrap();
        let at = s.liquidation(0.004);
        assert!((1.0 + (100.0 - at) - at * 0.004).abs() < 1e-9);
        assert!(at > 100.0);
    }

    #[test]
    fn a_long_pays_a_positive_funding_rate_and_a_short_takes_it() {
        assert!((funding_of(Side::Long, 2.0, 100.0, 0.0001) + 0.02).abs() < 1e-12);
        assert!((funding_of(Side::Short, 2.0, 100.0, 0.0001) - 0.02).abs() < 1e-12);
    }

    #[test]
    fn the_price_reaches_orders_stops_and_targets() {
        let order = |id, buy, price, trigger| WatchedOrder { id, symbol: "BTCUSDT".into(), buy, price, trigger };
        let w = Watch {
            orders: vec![order(1, true, 95.0, None), order(2, false, 105.0, None), order(3, true, 108.0, Some((108.0, true))), order(4, false, 93.0, Some((93.0, false)))],
            // 1.25x: its margin is 80 of the 100 it cost, so it goes near 20 below 100.
            positions: vec![WatchedPosition { owner: "a".into(), symbol: "BTCUSDT".into(), pos: Position { tp: Some(110.0), sl: Some(90.0), margin: 80.0, ..long(1.0, 100.0, 1) } }],
            wallets: HashMap::new(),
        };
        let liq = w.positions[0].pos.liquidation(mmr("BTCUSDT"));
        let exit = |level, fill, reason| Trigger::Exit { owner: "a".into(), symbol: "BTCUSDT".into(), level, fill, reason };
        assert_eq!(w.due("BTCUSDT", 100.0), vec![]);
        assert_eq!(w.due("BTCUSDT", 95.0), vec![Trigger::Order { id: 1, print: 95.0 }]);
        assert_eq!(w.due("BTCUSDT", 110.0), vec![Trigger::Order { id: 2, print: 110.0 }, Trigger::Order { id: 3, print: 110.0 }, exit(110.0, 110.0, "tp")]);
        // A stop that the price jumps past fills at the trade that set it off, not at its level.
        assert_eq!(w.due("BTCUSDT", 89.0).last(), Some(&exit(90.0, 89.0, "sl")));
        assert!(w.due("BTCUSDT", 92.5).contains(&Trigger::Order { id: 4, print: 92.5 }), "a sell stop under the price");
        assert_eq!(w.due("ETHUSDT", 89.0), vec![]);
        let at = |m: f64| move |s: &str| (s == "BTCUSDT").then_some(m);
        assert_eq!(w.liquidations(at(liq + 0.5)), vec![]);
        assert_eq!(w.liquidations(at(liq)).len(), 1);
        assert_eq!(w.liquidations(|_| None), vec![], "no mark yet, nothing liquidated");
    }

    #[test]
    fn a_cross_position_stands_on_the_whole_account() {
        // 100x on 100 with 50 of cash: isolated it goes near 99.4; cross, the cash holds it to near 50.
        let p = Position { cross: true, ..long(1.0, 100.0, 100) };
        let alone = vec![("BTCUSDT".to_owned(), p.clone())];
        let at = liquidation_of(50.0, &alone, "BTCUSDT", |_| None).unwrap();
        assert!((50.0 + (at - 100.0) - at * mmr("BTCUSDT")).abs() < 1e-9, "the cash, less the loss, is down to the maintenance");
        assert!((at - 50.0 / 0.996).abs() < 1e-9);
        // An isolated position's margin is not the cross one's; another cross coin's loss is.
        let iso = Position { margin: 500.0, ..fill(None, false, 10.0, 50.0, 0.0, 1, None, None, 0).position.unwrap() };
        let eth = Position { cross: true, ..fill(None, true, 10.0, 50.0, 0.0, 10, None, None, 0).position.unwrap() };
        let held = vec![("BTCUSDT".to_owned(), p.clone()), ("ETHUSDT".to_owned(), eth), ("SOLUSDT".to_owned(), iso)];
        let flat = liquidation_of(550.0, &held, "BTCUSDT", |s| (s == "ETHUSDT").then_some(50.0)).unwrap();
        let down = liquidation_of(550.0, &held, "BTCUSDT", |s| (s == "ETHUSDT").then_some(45.0)).unwrap();
        // 550 less the short's 500, less ETH's maintenance of 2.5: 47.5 behind it.
        assert!((flat - 52.5 / 0.996).abs() < 1e-9);
        // ETH down 5 on 10 coins is 50 lost, its maintenance 0.25 less: the BTC long goes 49.75 sooner.
        assert!((down - flat - 49.75 / 0.996).abs() < 1e-9);
        assert_eq!(liquidation_of(550.0, &held, "SOLUSDT", |_| None), Some(held[2].1.liquidation(mmr("SOLUSDT"))));
    }

    #[test]
    fn limits_the_other_way_put_up_margin_past_what_the_position_closes() {
        // A long of 1: two sells of 1 each. The first closes it and takes nothing; the second opens a short of 1.
        let mut left = HashMap::from([("BTCUSDT".to_owned(), (true, 1.0))]);
        assert_eq!(reserved(&mut left, "BTCUSDT", false, 1.0), 0.0);
        assert_eq!(reserved(&mut left, "BTCUSDT", false, 1.0), 1.0);
        // The position's way, all of it opens.
        let mut left = HashMap::from([("BTCUSDT".to_owned(), (true, 1.0))]);
        assert_eq!(reserved(&mut left, "BTCUSDT", true, 2.0), 2.0);
        assert_eq!(reserved(&mut left, "BTCUSDT", false, 1.5), 0.5);
        assert_eq!(reserved(&mut left, "ETHUSDT", false, 1.0), 1.0);
    }

    #[test]
    fn a_positions_exits_have_ids_of_their_own() {
        let held: Vec<String> = ["BTCUSDT", "ETHUSDT", "SOLUSDT", "1000PEPEUSDT", "DOGEUSDT", "XAUUSDT"].map(String::from).to_vec();
        let mut seen = std::collections::HashSet::new();
        for s in &held {
            for tp in [true, false] {
                let id = exit_oid(s, tp);
                assert!(id < 0 && id > -(1_i64 << 53), "a page reads it exactly");
                assert!(seen.insert(id), "each its own");
                assert_eq!(exit_of_oid(id, &held), Some((s.clone(), tp)));
            }
        }
        assert_eq!((exit_oid("BTCUSDT", true), exit_oid("SOLUSDT", false)), (-1, -6), "the first three keep theirs");
        assert_eq!(exit_of_oid(5, &held), None);
        assert_eq!(exit_of_oid(-7, &held), None);
        assert_eq!(exit_of_oid(exit_oid("DOGEUSDT", true), &held[..3]), None, "a coin not held");
    }

    #[test]
    fn a_socket_follows_the_coins_wanted() {
        let set = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<String>>();
        let mut id = 0;
        let frames = resubscribe(&set(&["BTCUSDT", "XRPUSDT"]), &set(&["BTCUSDT", "DOGEUSDT"]), &["aggTrade", "markPrice@1s"], &mut id);
        assert_eq!(frames, [
            r#"{"method":"UNSUBSCRIBE","params":["xrpusdt@aggTrade","xrpusdt@markPrice@1s"],"id":1}"#,
            r#"{"method":"SUBSCRIBE","params":["dogeusdt@aggTrade","dogeusdt@markPrice@1s"],"id":2}"#,
        ]);
        let many: BTreeSet<String> = (0..120).map(|i| format!("C{i}USDT")).collect();
        assert_eq!(resubscribe(&BTreeSet::new(), &many, &["aggTrade", "markPrice@1s"], &mut id).len(), 3, "a hundred streams a frame");
        assert!(resubscribe(&many, &many, &["bookTicker"], &mut id).is_empty());
    }

    #[test]
    fn sizes_added_and_taken_off_stay_on_their_steps() {
        let mut p = fill(None, false, 912.8, 0.1, TAKER, 20, None, None, 0).position;
        for (buy, q) in [(true, 456.4), (false, 0.1), (false, 0.2), (true, 0.3)] {
            p = fill(p, buy, q, 0.1, TAKER, 20, None, None, 0).position;
        }
        assert_eq!(p.map(|p| p.qty), Some(456.4));
    }

    #[test]
    fn another_coin_is_held_to_its_own_rates() {
        assert_eq!((mmr("BTCUSDT"), mmr("SOLUSDT"), mmr("DOGEUSDT")), (0.004, 0.005, 0.01));
        assert_eq!((max_leverage("ETHUSDT"), max_leverage("DOGEUSDT")), (100, 50));
    }

    #[test]
    fn exits_sit_on_the_right_sides() {
        assert!(check_exits(Side::Long, 100.0, "its entry", Some(110.0), Some(90.0)).is_ok());
        assert!(check_exits(Side::Long, 100.0, "its entry", Some(90.0), None).is_err());
        assert!(check_exits(Side::Short, 100.0, "its entry", Some(90.0), Some(110.0)).is_ok());
        assert!(check_exits(Side::Short, 100.0, "its entry", None, Some(95.0)).is_err());
    }

    #[test]
    fn leverage_changed_on_an_open_position() {
        // Cross: the margin is the size at its entry over the new leverage, either way.
        let mut p = long(2.0, 100.0, 10);
        p.cross = true;
        assert_eq!(relevered_margin(&p, 20), 10.0);
        assert_eq!(relevered_margin(&p, 5), 40.0);
        // Isolated, raised: its margin stays behind it, and so does its liquidation.
        let q = long(2.0, 100.0, 10);
        assert_eq!(q.margin, 20.0);
        assert_eq!(relevered_margin(&q, 25), 20.0);
        // An add after the change takes margin at the new leverage.
        let mut r = q.clone();
        r.leverage = 25;
        let added = fill(Some(r), true, 1.0, 100.0, 0.0, 25, None, None, 1).position.unwrap();
        assert_eq!(added.margin, 24.0);
    }

    #[test]
    fn a_mark_price_update_is_read() {
        let text = r#"{"e":"markPriceUpdate","E":1,"s":"BTCUSDT","p":"82000.10","i":"82001","P":"82002","r":"0.00010000","T":1792569600000}"#;
        assert_eq!(mark_update(text), Some(("BTCUSDT".into(), 82000.10, 0.0001, 1_792_569_600_000)));
        assert_eq!(mark_update(r#"{"e":"aggTrade","s":"BTCUSDT"}"#), None);
    }

    #[test]
    fn a_book_update_is_read() {
        let text = r#"{"e":"bookTicker","u":1,"s":"BTCUSDT","b":"46215.00","B":"3.1","a":"46215.10","A":"0.2","T":1,"E":1}"#;
        assert_eq!(book_update(text), Some(("BTCUSDT".into(), 46215.0, 46215.1)));
        assert_eq!(book_update(&format!(r#"{{"stream":"btcusdt@bookTicker","data":{text}}}"#)), Some(("BTCUSDT".into(), 46215.0, 46215.1)));
        assert_eq!(book_update(r#"{"e":"aggTrade","s":"BTCUSDT"}"#), None);
    }

    #[test]
    fn a_limit_at_the_best_bid_rests_and_a_market_buy_pays_the_ask() {
        // The last trade printed at the bid: a buy limit there still rests, as a maker, and a post only is taken.
        let q = Quote { last: 46215.0, bid: 46215.0, ask: 46215.1, book_at: 1_000, ..Quote::default() };
        let now = 2_000;
        assert!(!q.crosses(true, 46215.0, now), "a buy at the best bid rests");
        assert!(q.crosses(true, 46215.1, now), "a buy at the ask takes");
        assert!(!q.crosses(false, 46215.1, now), "a sell at the best ask rests");
        assert!(q.crosses(false, 46215.0, now), "a sell at the bid takes");
        assert_eq!(q.touch(true, now), 46215.1, "a market buy pays the ask");
        assert_eq!(q.touch(false, now), 46215.0, "a market sell gets the bid");
        // A book gone quiet: the last trade stands in.
        assert_eq!(q.touch(true, 1_000 + BOOK_STALE_MS + 1), 46215.0);
        assert_eq!(Quote { last: 10.0, ..Quote::default() }.touch(true, now), 10.0, "no book yet");
    }
}
