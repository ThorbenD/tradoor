//! Training's engine against a real Postgres: orders rested, prices printed, the
//! engine's own triggers acted on, as the server does with Binance's trades, and
//! every account audited after each step, as the stress rounds of December 2026
//! did by hand: each fee is its fill's size at its maker or taker rate, the cash
//! is 100,000 and the closes, fees and funding, each position is the net of its
//! fills. Run where `TRADOOR_TEST_DATABASE_URL` names a database (CI's service);
//! skipped, and said so, where it does not.

use super::*;
use tokio::sync::OnceCell;

static MIGRATED: OnceCell<()> = OnceCell::const_new();

async fn database() -> Option<deadpool_postgres::Pool> {
    let Some(url) = std::env::var("TRADOOR_TEST_DATABASE_URL").ok().filter(|u| !u.is_empty()) else {
        // CI must run them: a skip there would pass as green.
        assert!(std::env::var_os("CI").is_none(), "CI runs the Training scenarios: TRADOOR_TEST_DATABASE_URL must name its database");
        eprintln!("TRADOOR_TEST_DATABASE_URL is not set: the Training scenarios are skipped");
        return None;
    };
    MIGRATED
        .get_or_init(|| async {
            let mut db = tradoor_store::Db::connect(&url).await.expect("the test database");
            db.migrate().await.expect("the migrations");
        })
        .await;
    Some(crate::pool(&url, 8, None).expect("a pool"))
}

/// A small fixed-seed generator: the same day every run, so a failure can be run again.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// In [0, 1).
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn between(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
}

/// Some accounts of one test, and the prices it prints.
struct Desk {
    pool: deadpool_postgres::Pool,
    live: Arc<Live>,
    owners: Vec<String>,
}

impl Desk {
    async fn new(pool: deadpool_postgres::Pool, name: &str, n: usize) -> Self {
        let stamp = now_ms();
        let owners: Vec<String> = (0..n).map(|i| format!("scenario-{name}-{stamp}-{i}")).collect();
        let client = pool.get().await.unwrap();
        for o in &owners {
            ensure(&client, o).await.unwrap();
        }
        Self { pool, live: Live::new(), owners }
    }

    fn last(&self, symbol: &str) -> f64 {
        self.live.quotes().get(symbol).map_or(0.0, |q| q.last)
    }

    async fn isolate(&self, owner: &str, symbol: &str) {
        let client = self.pool.get().await.unwrap();
        client.execute("UPDATE training_account SET isolated = isolated || jsonb_build_object($2::text, true) WHERE owner = $1", &[&owner, &symbol]).await.unwrap();
    }

    /// An order filled at once at `price`, as the API fills a market order: Err, why it was refused, nothing kept.
    async fn market(&self, owner: &str, symbol: &str, buy: bool, qty: f64, reduce_only: bool, price: f64) -> Result<f64, String> {
        let mut client = self.pool.get().await.unwrap();
        let tx = client.transaction().await.unwrap();
        let account = lock(&tx, owner).await.unwrap().unwrap();
        let id: i64 = tx.query_one("SELECT nextval('training_order_id_seq')", &[]).await.unwrap().get(0);
        let o = Resting { id, symbol: symbol.into(), buy, kind: "market".into(), price, trig: None, above: false, qty, orig_qty: qty, reduce_only, tif: "ioc".into(), cloid: None, tp: None, sl: None, created_at: now_ms() };
        let (_, filled) = take(&tx, owner, &account, &o, price, false).await.unwrap()?;
        past_filled(&tx, owner, account.run, &o, filled).await.unwrap();
        tx.commit().await.unwrap();
        Ok(filled)
    }

    /// An order rested: a limit at `price`, a stop at `trig`, a stop-limit at both. Err when the margin is not there.
    #[allow(clippy::too_many_arguments)]
    async fn rest(&self, owner: &str, symbol: &str, kind: &str, buy: bool, qty: f64, price: f64, trig: Option<f64>, reduce_only: bool) -> Result<i64, String> {
        let mut client = self.pool.get().await.unwrap();
        let tx = client.transaction().await.unwrap();
        let account = lock(&tx, owner).await.unwrap().unwrap();
        let id: i64 = tx.query_one("SELECT nextval('training_order_id_seq')", &[]).await.unwrap().get(0);
        let last = self.last(symbol);
        let o = Resting { id, symbol: symbol.into(), buy, kind: kind.into(), price, trig, above: trig.is_some_and(|t| t > last), qty, orig_qty: qty, reduce_only, tif: "gtc".into(), cloid: None, tp: None, sl: None, created_at: now_ms() };
        insert_order(&tx, owner, &o).await.unwrap();
        let free = available(&tx, owner, &account).await.unwrap();
        if free < -1e-6 {
            return Err(format!("not enough margin: {free:.2}"));
        }
        tx.commit().await.unwrap();
        Ok(id)
    }

    async fn cancel(&self, owner: &str, id: i64) {
        let mut client = self.pool.get().await.unwrap();
        let tx = client.transaction().await.unwrap();
        let account = lock(&tx, owner).await.unwrap().unwrap();
        if let Some(o) = tx.query_opt(&format!("DELETE FROM training_order WHERE id = $1 AND owner = $2 RETURNING {ORDER_COLUMNS}"), &[&id, &owner]).await.unwrap() {
            past(&tx, owner, account.run, &resting_of(&o), "cancelled").await.unwrap();
        }
        tx.commit().await.unwrap();
    }

    async fn exits(&self, owner: &str, symbol: &str, tp: Option<f64>, sl: Option<f64>) {
        let client = self.pool.get().await.unwrap();
        client.execute("UPDATE training_position SET tp = $3, sl = $4 WHERE owner = $1 AND symbol = $2", &[&owner, &symbol, &tp, &sl]).await.unwrap();
    }

    async fn position(&self, owner: &str, symbol: &str) -> Option<Position> {
        let mut client = self.pool.get().await.unwrap();
        let tx = client.transaction().await.unwrap();
        position(&tx, owner, symbol).await.unwrap()
    }

    async fn orders(&self, owner: &str) -> Vec<Resting> {
        let client = self.pool.get().await.unwrap();
        client.query(&format!("SELECT {ORDER_COLUMNS} FROM training_order WHERE owner = $1 ORDER BY id"), &[&owner]).await.unwrap().iter().map(resting_of).collect()
    }

    async fn wallet(&self, owner: &str) -> f64 {
        let client = self.pool.get().await.unwrap();
        client.query_one("SELECT wallet FROM training_account WHERE owner = $1", &[&owner]).await.unwrap().get(0)
    }

    /// A trade printed at `price`, and its mark: what it reaches of this desk's accounts acted on, as the engine
    /// acts; again at the same price while that reaches more (a stop-limit turned limit, an exit after a fill).
    async fn print(&self, symbol: &str, price: f64) {
        if let Ok(mut q) = self.live.quotes.write() {
            let e = q.entry(symbol.to_owned()).or_default();
            (e.last, e.mark, e.at) = (price, price, now_ms());
        }
        for _ in 0..4 {
            let watch = Watch::load(&self.pool).await.unwrap();
            let client = self.pool.get().await.unwrap();
            let mine: BTreeSet<i64> = client.query("SELECT id FROM training_order WHERE owner = ANY($1)", &[&self.owners]).await.unwrap().iter().map(|r| r.get(0)).collect();
            drop(client);
            let marks = self.live.quotes();
            let mark = |s: &str| marks.get(s).map(|q| q.mark);
            let due: Vec<Trigger> = watch
                .due(symbol, price)
                .into_iter()
                .chain(watch.liquidations(mark))
                .filter(|t| match t {
                    Trigger::Order { id, .. } => mine.contains(id),
                    Trigger::Exit { owner, .. } => self.owners.contains(owner),
                })
                .collect();
            if due.is_empty() {
                return;
            }
            for t in &due {
                act(&self.pool, &self.live, t).await;
            }
        }
    }

    /// Every account's books, as they must stand at any moment.
    async fn audit(&self, when: &str) {
        let client = self.pool.get().await.unwrap();
        for owner in &self.owners {
            let wallet: f64 = client.query_one("SELECT wallet FROM training_account WHERE owner = $1", &[owner]).await.unwrap().get(0);
            let fills = client.query("SELECT symbol, buy, price, qty, fee, pnl, oid, crossed FROM training_fill WHERE owner = $1", &[owner]).await.unwrap();
            let funding: f64 = client.query_one("SELECT COALESCE(sum(amount), 0) FROM training_funding WHERE owner = $1", &[owner]).await.unwrap().get(0);
            let mut ledger = START + funding;
            let mut net: HashMap<String, f64> = HashMap::new();
            for f in &fills {
                let (symbol, buy, price, qty, fee, pnl, oid, crossed): (String, bool, f64, f64, f64, f64, i64, bool) = (f.get(0), f.get(1), f.get(2), f.get(3), f.get(4), f.get(5), f.get(6), f.get(7));
                ledger += pnl - fee;
                *net.entry(symbol.clone()).or_default() += if buy { qty } else { -qty };
                if oid == 0 {
                    assert!(fee >= -1e-9, "{when}: {owner} {symbol}: a liquidation's clearance is never a credit: {fee}");
                } else {
                    let rate = if crossed { TAKER } else { MAKER };
                    assert!((fee - qty * price * rate).abs() <= 1e-9 * (1.0 + qty * price), "{when}: {owner} {symbol}: fee {fee} for {qty} at {price}, crossed {crossed}");
                }
            }
            assert!((wallet - ledger).abs() < 1e-6, "{when}: {owner}: wallet {wallet}, its fills and funding say {ledger}");
            let mut tx_client = self.pool.get().await.unwrap();
            let tx = tx_client.transaction().await.unwrap();
            let held = held(&tx, owner).await.unwrap();
            drop(tx);
            for (symbol, p) in &held {
                let fills_say = net.get(symbol).copied().unwrap_or(0.0);
                assert!((p.qty * p.side.dir() - fills_say).abs() < 1e-9 * (1.0 + p.qty), "{when}: {owner} {symbol}: position {} {:?}, fills net {fills_say}", p.qty, p.side);
                assert!(p.qty > DUST && p.entry > 0.0 && p.margin > 0.0, "{when}: {owner} {symbol}: {p:?}");
            }
            for (symbol, left) in &net {
                if !held.iter().any(|(s, _)| s == symbol) {
                    assert!(left.abs() < 1e-9, "{when}: {owner} {symbol}: no position, yet its fills leave {left}");
                }
            }
            let held_symbols: Vec<&String> = held.iter().map(|(s, _)| s).collect();
            for o in self.orders(owner).await {
                assert!(!o.reduce_only || held_symbols.contains(&&o.symbol), "{when}: {owner}: reduce-only order {} on {} outlived its position", o.id, o.symbol);
            }
            // A limit that rested fills at its own price, never at the print that went past it.
            let makers = client
                .query("SELECT f.price, p.price, p.kind FROM training_fill f JOIN training_past_order p ON p.id = f.oid WHERE f.owner = $1 AND NOT f.crossed", &[owner])
                .await
                .unwrap();
            for r in makers {
                let (got, limit, kind): (f64, f64, String) = (r.get(0), r.get(1), r.get(2));
                assert_eq!(got, limit, "{when}: {owner}: a {kind} that rested filled at {got}, its price {limit}");
            }
            let over: i64 = client.query_one("SELECT count(*) FROM training_past_order WHERE owner = $1 AND qty > orig_qty + 1e-12", &[owner]).await.unwrap().get(0);
            assert_eq!(over, 0, "{when}: {owner}: an order recorded as filling more than it was for");
        }
    }
}

/// A size worth about `usd` at `price`, in whole millionths.
fn size(usd: f64, price: f64) -> f64 {
    (usd / price * 1e6).round() / 1e6
}

const COINS: [(&str, f64); 4] = [("BTCUSDT", 45_000.0), ("ETHUSDT", 2_500.0), ("SOLUSDT", 150.0), ("DOGEUSDT", 0.15)];

#[tokio::test]
async fn a_random_day_of_trading_leaves_every_account_balanced() {
    let Some(pool) = database().await else { return };
    let desk = Desk::new(pool, "day", 3).await;
    desk.isolate(&desk.owners[1], "BTCUSDT").await;
    desk.isolate(&desk.owners[2], "ETHUSDT").await;
    let mut dice = Dice(0x7ad0_02ee_d1ce_5eed);
    let mut prices: Vec<f64> = COINS.iter().map(|(_, p)| *p).collect();
    for (i, (symbol, p)) in COINS.iter().enumerate() {
        desk.print(symbol, *p).await;
        prices[i] = *p;
    }
    let (mut filled, mut refused, mut rested) = (0, 0, 0);
    for step in 0..300 {
        for owner in desk.owners.clone() {
            let c = dice.below(COINS.len() as u64) as usize;
            let (symbol, px) = (COINS[c].0, prices[c]);
            let buy = dice.below(2) == 0;
            let held = desk.position(&owner, symbol).await;
            match dice.below(100) {
                0..=24 => {
                    // One in ten beyond what 100,000 at 20x buys: refused, and nothing changed by it.
                    let usd = if dice.below(10) == 0 { dice.between(2_500_000.0, 4_000_000.0) } else { dice.between(200.0, 30_000.0) };
                    match desk.market(&owner, symbol, buy, size(usd, px), false, px).await {
                        Ok(_) => filled += 1,
                        Err(_) => refused += 1,
                    }
                }
                25..=39 => {
                    let off = dice.between(0.001, 0.01);
                    let at = if buy { px * (1.0 - off) } else { px * (1.0 + off) };
                    match desk.rest(&owner, symbol, "limit", buy, size(dice.between(200.0, 5_000.0), at), at, None, false).await {
                        Ok(_) => rested += 1,
                        Err(_) => refused += 1,
                    }
                }
                40..=49 => {
                    let at = if buy { px * (1.0 + dice.between(0.001, 0.01)) } else { px * (1.0 - dice.between(0.001, 0.01)) };
                    if desk.rest(&owner, symbol, "stop", buy, size(dice.between(200.0, 5_000.0), at), at, Some(at), false).await.is_ok() {
                        rested += 1;
                    }
                }
                50..=54 => {
                    // A stop-limit whose limit is a little past its trigger: a jump through both leaves it resting.
                    let t = if buy { px * (1.0 + dice.between(0.001, 0.008)) } else { px * (1.0 - dice.between(0.001, 0.008)) };
                    let limit = if buy { t * 1.001 } else { t * 0.999 };
                    if desk.rest(&owner, symbol, "stop_limit", buy, size(dice.between(200.0, 5_000.0), limit), limit, Some(t), false).await.is_ok() {
                        rested += 1;
                    }
                }
                55..=64 => {
                    if let Some(p) = &held {
                        let long = p.side == Side::Long;
                        let at = if long { px * (1.0 + dice.between(0.001, 0.01)) } else { px * (1.0 - dice.between(0.001, 0.01)) };
                        // Reduce-only, at times for more than is held: it fills no more than the position.
                        let qty = (p.qty * dice.between(0.3, 1.5) * 1e6).round() / 1e6;
                        let _ = desk.rest(&owner, symbol, "limit", !long, qty.max(1e-6), at, None, true).await;
                    }
                }
                65..=72 => {
                    if let Some(p) = &held {
                        let dir = p.side.dir();
                        let tp = px * (1.0 + dir * dice.between(0.002, 0.02));
                        let sl = px * (1.0 - dir * dice.between(0.002, 0.02));
                        desk.exits(&owner, symbol, Some(tp), Some(sl)).await;
                    }
                }
                73..=82 => {
                    let orders = desk.orders(&owner).await;
                    if !orders.is_empty() {
                        let o = &orders[dice.below(orders.len() as u64) as usize];
                        desk.cancel(&owner, o.id).await;
                    }
                }
                83..=94 => {
                    if let Some(p) = &held {
                        let qty = (p.qty * dice.between(0.2, 1.2) * 1e6).round() / 1e6;
                        let _ = desk.market(&owner, symbol, p.side == Side::Short, qty.max(1e-6), true, px).await;
                    }
                }
                _ => {
                    settle(&desk.pool, &desk.live, symbol, dice.between(-0.0003, 0.0003), px, now_ms()).await.unwrap();
                }
            }
        }
        // The market moves: a step, at times a jump that stops and liquidates.
        for (i, (symbol, _)) in COINS.iter().enumerate() {
            let jump = if dice.below(40) == 0 { dice.between(-0.06, 0.06) } else { dice.between(-0.004, 0.004) };
            prices[i] *= 1.0 + jump;
            desk.print(symbol, prices[i]).await;
        }
        desk.audit(&format!("step {step}")).await;
    }
    let client = desk.pool.get().await.unwrap();
    let count = |sql: &'static str| {
        let (client, owners) = (&client, &desk.owners);
        async move { client.query_one(sql, &[owners]).await.unwrap().get::<_, i64>(0) }
    };
    let (fills, liquidated, exits) = (
        count("SELECT count(*) FROM training_fill WHERE owner = ANY($1)").await,
        count("SELECT count(*) FROM training_fill WHERE owner = ANY($1) AND oid = 0").await,
        count("SELECT count(*) FROM training_trade WHERE owner = ANY($1) AND reason IN ('tp', 'sl')").await,
    );
    eprintln!("a day: {filled} market orders filled, {refused} refused, {rested} rested; {fills} fills, {exits} take profits and stops, {liquidated} liquidations");
    // The day is only a test if it reached every path.
    assert!(fills > 300 && exits > 0 && liquidated > 0 && refused > 0, "the day missed a path: {fills} fills, {exits} exits, {liquidated} liquidations, {refused} refused");
}

#[tokio::test]
async fn a_reduce_only_order_for_more_than_is_held_fills_only_the_position() {
    let Some(pool) = database().await else { return };
    let desk = Desk::new(pool, "reduce", 1).await;
    let me = desk.owners[0].clone();
    desk.print("BTCUSDT", 45_000.0).await;
    desk.market(&me, "BTCUSDT", true, 0.3, false, 45_000.0).await.unwrap();
    let id = desk.rest(&me, "BTCUSDT", "limit", false, 0.5, 45_500.0, None, true).await.unwrap();
    desk.print("BTCUSDT", 45_600.0).await;
    assert!(desk.position(&me, "BTCUSDT").await.is_none(), "closed, not turned short");
    let client = desk.pool.get().await.unwrap();
    let r = client.query_one("SELECT qty, orig_qty, status FROM training_past_order WHERE id = $1", &[&id]).await.unwrap();
    assert_eq!((r.get::<_, f64>(0), r.get::<_, f64>(1), r.get::<_, String>(2)), (0.3, 0.5, "filled".to_owned()));
    desk.audit("reduce only").await;
}

#[tokio::test]
async fn a_position_closed_takes_its_reduce_only_orders_with_it() {
    let Some(pool) = database().await else { return };
    let desk = Desk::new(pool, "orphans", 1).await;
    let me = desk.owners[0].clone();
    desk.print("ETHUSDT", 2_500.0).await;
    desk.market(&me, "ETHUSDT", false, 2.0, false, 2_500.0).await.unwrap();
    let tp = desk.rest(&me, "ETHUSDT", "limit", true, 1.0, 2_400.0, None, true).await.unwrap();
    let stop = desk.rest(&me, "ETHUSDT", "stop", true, 2.0, 2_600.0, Some(2_600.0), true).await.unwrap();
    let entry = desk.rest(&me, "ETHUSDT", "limit", false, 1.0, 2_700.0, None, false).await.unwrap();
    desk.market(&me, "ETHUSDT", true, 2.0, true, 2_510.0).await.unwrap();
    let left: Vec<i64> = desk.orders(&me).await.iter().map(|o| o.id).collect();
    assert_eq!(left, vec![entry], "the entry stays; the take profit and the stop go");
    let client = desk.pool.get().await.unwrap();
    for id in [tp, stop] {
        let status: String = client.query_one("SELECT status FROM training_past_order WHERE id = $1", &[&id]).await.unwrap().get(0);
        assert_eq!(status, "cancelled: the position closed");
    }
    desk.audit("orphans").await;
}

#[tokio::test]
async fn an_order_beyond_the_free_margin_is_refused_and_changes_nothing() {
    let Some(pool) = database().await else { return };
    let desk = Desk::new(pool, "margin", 1).await;
    let me = desk.owners[0].clone();
    desk.print("BTCUSDT", 45_000.0).await;
    // 20x on 100,000 is 2,000,000 of BTC at most: 50 BTC is 2,250,000.
    let why = desk.market(&me, "BTCUSDT", true, 50.0, false, 45_000.0).await.unwrap_err();
    assert!(why.starts_with("not enough margin"), "{why}");
    assert!(desk.rest(&me, "BTCUSDT", "limit", true, 50.0, 44_000.0, None, false).await.is_err());
    assert_eq!(desk.wallet(&me).await, START);
    assert!(desk.position(&me, "BTCUSDT").await.is_none() && desk.orders(&me).await.is_empty());
    desk.audit("margin").await;
}

#[tokio::test]
async fn an_isolated_position_liquidated_loses_its_margin_and_no_more() {
    let Some(pool) = database().await else { return };
    let desk = Desk::new(pool, "liquidated", 1).await;
    let me = desk.owners[0].clone();
    desk.isolate(&me, "BTCUSDT").await;
    desk.print("BTCUSDT", 45_000.0).await;
    desk.market(&me, "BTCUSDT", true, 1.0, false, 45_000.0).await.unwrap();
    let p = desk.position(&me, "BTCUSDT").await.unwrap();
    assert!(!p.cross);
    let at = p.liquidation(mmr("BTCUSDT"));
    desk.print("BTCUSDT", at + 1.0).await;
    assert!(desk.position(&me, "BTCUSDT").await.is_some(), "a dollar above its liquidation it stands");
    desk.print("BTCUSDT", at - 50.0).await;
    assert!(desk.position(&me, "BTCUSDT").await.is_none(), "past it, gone");
    let open_fee = 45_000.0 * TAKER;
    assert!((desk.wallet(&me).await - (START - open_fee - p.margin)).abs() < 1e-6, "the margin and the opening fee lost, nothing more");
    desk.audit("liquidated").await;
}

#[tokio::test]
async fn a_stop_limit_jumped_past_rests_at_its_limit_and_fills_there() {
    let Some(pool) = database().await else { return };
    let desk = Desk::new(pool, "gap", 1).await;
    let me = desk.owners[0].clone();
    desk.print("SOLUSDT", 150.0).await;
    desk.market(&me, "SOLUSDT", true, 10.0, false, 150.0).await.unwrap();
    let id = desk.rest(&me, "SOLUSDT", "stop_limit", false, 10.0, 148.5, Some(149.0), true).await.unwrap();
    desk.print("SOLUSDT", 147.0).await;
    let o = desk.orders(&me).await;
    assert_eq!((o.len(), o[0].id, o[0].kind.as_str(), o[0].price), (1, id, "limit", 148.5), "triggered, resting as a limit: no sale below its 148.5");
    assert!(desk.position(&me, "SOLUSDT").await.is_some());
    desk.print("SOLUSDT", 148.7).await;
    assert!(desk.position(&me, "SOLUSDT").await.is_none() && desk.orders(&me).await.is_empty());
    let client = desk.pool.get().await.unwrap();
    let r = client.query_one("SELECT price, crossed FROM training_fill WHERE oid = $1", &[&id]).await.unwrap();
    assert_eq!((r.get::<_, f64>(0), r.get::<_, bool>(1)), (148.5, false), "at its limit, as a maker");
    desk.audit("gap").await;
}
