/// <reference lib="deno.ns" />
// The algorithms against a pretend exchange: a book moved by hand, post-only orders that rest
// and fill when the other side reaches them, IOC slices that fill at once.
import { assert, assertAlmostEquals, assertEquals } from 'jsr:@std/assert@1';
import { Runner, split, unanswered, type Place } from './algos.ts';
import type { AlgoSpec, AlgoState, Books, Guards, MarketInfo } from './protocol.ts';
import type { Child, Conn } from './venues/common.ts';

const GUARDS: Guards = { maxUsd: 1_000_000, band: 0.05, slippage: 0.01 };
const MARKET: MarketInfo = { coin: 'BTC', szDecimals: 5, pxDecimals: 1, maxLeverage: 40, minUsd: 10 };

class Fake {
  books: Books = { BTC: { bid: 100, ask: 100.5 } };
  open = new Map<string, Child>();
  filled = new Map<string, { size: number; avg: number }>();
  log: string[] = [];
  /** Shown only from a moment on, as Lighter's update comes after it took the order: id → when. */
  hidden = new Map<string, number>();
  /** How late each new order is shown, in ms. */
  lag = 0;
  private n = 0;
  conn = {
    ref: { id: 'a', venue: 'hyperliquid', network: 'testnet', owner: '0x', label: 'A', mode: 'trade', agent: null, validUntil: 0, created: 0 },
    tick: () => 0.1,
    childId: () => `c${++this.n}`,
    childPlace: async (cs: Child[]) => {
      for (const c of cs) {
        const b = this.books.BTC!;
        const crosses = c.buy ? c.price >= b.ask : c.price <= b.bid;
        if (c.tif === 'Alo' && crosses) return 'Post only order would have immediately matched';
        this.log.push(`place ${c.tif} ${c.buy ? 'buy' : 'sell'} ${c.size.toFixed(5)} @ ${c.price}`);
        if (this.lag) this.hidden.set(c.id, Date.now() + this.lag);
        if (c.tif === 'Ioc') this.filled.set(c.id, { size: c.size, avg: c.buy ? b.ask : b.bid });
        else this.open.set(c.id, { ...c });
      }
      return null;
    },
    childMove: async (c: Child) => {
      if (!this.open.has(c.id)) return 'Order was never placed, already canceled, or filled';
      this.log.push(`move ${c.price}`);
      this.open.set(c.id, { ...c });
      return null;
    },
    childCancel: async (cs: Child[]) => {
      for (const c of cs) this.open.delete(c.id);
      this.log.push(`cancel ${cs.length}`);
      return null;
    },
    childState: (c: Child) => {
      const o = this.open.get(c.id);
      const f = this.filled.get(c.id);
      if (this.hidden.has(c.id) && Date.now() < this.hidden.get(c.id)!) return { open: false, remaining: 0, filled: 0, avg: 0, known: false };
      return o ? { open: true, remaining: o.size, filled: 0, avg: 0, known: true } : { open: false, remaining: 0, filled: f?.size ?? 0, avg: f?.avg ?? 0, known: true };
    },
    flatten: async () => (this.log.push('flatten'), null),
    place: async (req: { buy: boolean; size: number; kind: string }) => (this.log.push(`order ${req.kind} ${req.buy ? 'buy' : 'sell'} ${req.size}`), null),
  } as unknown as Conn;
  candleList: { t: number; o: number; h: number; l: number; c: number; usd: number }[] = [];
  place: Place = { conn: () => this.conn, books: () => this.books, market: () => MARKET, want: () => {}, candles: async () => this.candleList };

  /** The book moves; resting orders the other side reaches fill at their price. */
  move(bid: number, ask: number) {
    this.books.BTC = { bid, ask };
    for (const [id, o] of this.open) {
      if ((o.buy && ask <= o.price) || (!o.buy && bid >= o.price)) {
        this.open.delete(id);
        this.filled.set(id, { size: o.size, avg: o.price });
      }
    }
  }
}

function run(fake: Fake, spec: AlgoSpec, g = GUARDS) {
  const states: AlgoState[][] = [];
  const runner = new Runner(fake.place, (m) => m.t === 'algos' && states.push(m.algos));
  const no = runner.start(spec, g);
  const last = () => states.at(-1)?.[0];
  return { no, runner, last };
}

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const base = { account: 'a', coin: 'BTC', reduceOnly: false } as const;

Deno.test('an algorithm on a coin with no book yet asks for its price first, and starts', async () => {
  const f = new Fake();
  delete (f.books as Record<string, unknown>).BTC;
  const spec: AlgoSpec = { ...base, kind: 'twap', buy: true, size: 0.5, minutes: 0.02, lots: 2, jitter: 0, irregular: 0, bounds: null, slice: 'market', timeout: 0.5, onTimeout: 'market' };
  const runner = new Runner(f.place, () => {});
  assertEquals(runner.start(spec, GUARDS), 'No price to order at', 'as it was');
  const asked: string[] = [];
  f.place.best = async (_a, coin) => (asked.push(coin), { bid: 100, ask: 100.1 });
  await runner.prime(spec);
  assertEquals(asked, ['BTC']);
  assertEquals(runner.start(spec, GUARDS), null);
  await runner.prime(spec);
  assertEquals(asked, ['BTC'], 'a coin with a book is not asked again');
  await runner.stopAccount(null);
});

Deno.test('a chase joins the bid, follows it up, and is done when the price comes down to it', async () => {
  const f = new Fake();
  const { runner, last } = run(f, { ...base, kind: 'chase', buy: true, size: 1, aggressive: false, offset: 0, stalk: null, chaseTo: 0, minutes: 0, onEnd: 'cancel' });
  await wait(300);
  assertEquals([...f.open.values()][0]?.price, 100);
  f.move(100.4, 100.8);
  await wait(700);
  assertEquals([...f.open.values()][0]?.price, 100.4, 'moved up with the bid');
  f.move(100.2, 100.4);
  await wait(700);
  assertEquals(last()?.status, 'done');
  assertAlmostEquals(last()!.filled, 1, 1e-9);
  assertEquals(last()!.avg, 100.4);
  await runner.stopAccount(null);
});

Deno.test('an exchange slow to show an order: the chase places it once, not again each step', async () => {
  // Lighter's update comes after it took the order; read as gone, a chase placed it again and again.
  const f = new Fake();
  f.lag = 900;
  const { runner } = run(f, { ...base, kind: 'chase', buy: true, size: 1, aggressive: false, offset: 0, stalk: null, chaseTo: 0, minutes: 0, onEnd: 'cancel' });
  await wait(1500);
  assertEquals(f.log.filter((l) => l.startsWith('place')).length, 1, f.log.join('\n'));
  assertEquals(f.open.size, 1);
  await runner.stopAccount(null);
  assertEquals(f.open.size, 0, 'and stopped, its order is cancelled though it was not shown yet');
});

Deno.test('aggressive sits one tick inside the spread; a stalk that trails never backs away', async () => {
  const f = new Fake();
  const a = run(f, { ...base, kind: 'chase', buy: true, size: 1, aggressive: true, offset: 0, stalk: null, chaseTo: 0, minutes: 0, onEnd: 'cancel' });
  await wait(300);
  assertEquals([...f.open.values()][0]?.price, 100.4);
  await a.runner.stopAccount(null);
  const g = new Fake();
  const b = run(g, { ...base, kind: 'chase', buy: true, size: 1, aggressive: false, offset: 0, stalk: { mode: 'trail', distance: 0.01 }, chaseTo: 0, minutes: 0, onEnd: 'cancel' });
  await wait(300);
  assertEquals([...g.open.values()][0]?.price, 99, '1% under the bid');
  g.move(102, 102.5);
  await wait(700);
  assertEquals([...g.open.values()][0]?.price, 100.9, 'up with the price');
  g.move(101, 101.5);
  await wait(700);
  assertEquals([...g.open.values()][0]?.price, 100.9, 'not down again');
  await b.runner.stopAccount(null);
});

Deno.test('a chase stops at its limit and leaves the order resting there when asked', async () => {
  const f = new Fake();
  const { last } = run(f, { ...base, kind: 'chase', buy: true, size: 1, aggressive: false, offset: 0, stalk: null, chaseTo: 0.01, minutes: 0, onEnd: 'keep' });
  await wait(300);
  f.move(103, 103.5);
  await wait(1200);
  assertEquals([...f.open.values()][0]?.price, 101, 'no higher than 1% over where it began');
  assertEquals(last()?.status, 'done');
  assert(last()!.detail.includes('left resting'));
});

Deno.test('a TWAP sends its slices over its time and fills the whole size', async () => {
  const f = new Fake();
  const { last } = run(f, { ...base, kind: 'twap', buy: false, size: 0.5, minutes: 0.02, lots: 4, jitter: 0, irregular: 0, bounds: null, slice: 'market', timeout: 0.5, onTimeout: 'market' });
  await wait(2500);
  assertEquals(last()?.status, 'done');
  assertAlmostEquals(last()!.filled, 0.5, 1e-9);
  assertEquals(f.log.filter((l) => l.startsWith('place Ioc sell')).length, 4);
});

Deno.test('a TWAP slice whose answer was lost, but which filled, is counted once it shows: not bought twice', async () => {
  const f = new Fake();
  const place = f.conn.childPlace;
  let n = 0;
  f.conn.childPlace = async (cs, w) => {
    const no = await place(cs, w);
    return ++n === 2 ? "tradoor's server could not be reached" : no;
  };
  const { last } = run(f, { ...base, kind: 'twap', buy: true, size: 0.5, minutes: 0.02, lots: 4, jitter: 0, irregular: 0, bounds: null, slice: 'market', timeout: 0.5, onTimeout: 'market' });
  await wait(3500);
  assertEquals(last()?.status, 'done');
  assertAlmostEquals(last()!.filled, 0.5, 1e-9);
  const sent = f.log.filter((l) => l.startsWith('place Ioc buy')).reduce((s, l) => s + Number(l.split(' ')[3]), 0);
  assertAlmostEquals(sent, 0.5, 1e-5);
});

Deno.test('a refused last slice is tried again: the TWAP fills its whole size, not "done" short of it', async () => {
  const f = new Fake();
  const place = f.conn.childPlace;
  let n = 0;
  f.conn.childPlace = async (cs, w) => (++n === 4 ? "tradoor's server could not be reached" : place(cs, w));
  const { last } = run(f, { ...base, kind: 'twap', buy: false, size: 0.5, minutes: 0.02, lots: 4, jitter: 0, irregular: 0, bounds: null, slice: 'market', timeout: 0.5, onTimeout: 'market' });
  await wait(3500);
  assertEquals(last()?.status, 'done');
  assertAlmostEquals(last()!.filled, 0.5, 1e-9);
});

Deno.test("every venue's words for an answer that never came are read as such; a refusal is not", () => {
  for (const no of ["tradoor's server could not be reached", 'Bitget did not answer in 10 s: check the order before sending it again', 'Gate did not answer in 10 s: check the order before sending it again', 'No answer from Hyperliquid in 10 s', 'The connection closed', 'Hyperliquid answered 502', 'Lighter answered 504', 'Failed to fetch', 'Load failed', 'NetworkError when attempting to fetch resource.']) assert(unanswered(no), no);
  for (const no of ['Post only order would have immediately matched', 'Insufficient margin to place order.', 'Lighter answered 429', 'Reduce only order would increase position', 'Price too far from oracle']) assert(!unanswered(no), no);
});

Deno.test('a TWAP outside its bounds waits, and goes on once the price is back', async () => {
  const f = new Fake();
  f.move(90, 90.5);
  const { last } = run(f, { ...base, kind: 'twap', buy: true, size: 0.5, minutes: 0.01, lots: 2, jitter: 0, irregular: 0, bounds: { low: 95, high: 105, action: 'pause' }, slice: 'market', timeout: 0.5, onTimeout: 'market' });
  await wait(800);
  assertEquals(last()?.status, 'paused');
  assertEquals(f.log.length, 0);
  f.move(100, 100.5);
  await wait(1500);
  assertEquals(last()?.status, 'done');
});

Deno.test('a scale spreads its orders across the range and its size across them', async () => {
  const f = new Fake();
  const { last } = run(f, { ...base, kind: 'scale', buy: true, size: 2, from: 90, to: 99, count: 10, priceSkew: 0, sizeSkew: 0, postOnly: true });
  await wait(400);
  assertEquals(last()?.status, 'done');
  const orders = [...f.open.values()];
  assertEquals(orders.length, 10);
  assertEquals(orders[0]!.price, 90);
  assertEquals(orders[9]!.price, 99);
  assertAlmostEquals(orders.reduce((s, o) => s + o.size, 0), 2, 1e-9);
  const g = new Fake();
  run(g, { ...base, kind: 'scale', buy: true, size: 5, from: 90, to: 99, count: 10, priceSkew: 1, sizeSkew: 1, postOnly: true });
  await wait(400);
  const skewed = [...g.open.values()];
  assert(skewed[5]!.price > 94.5, 'bunched towards the far end');
  assert(skewed[9]!.size > skewed[0]!.size, 'bigger towards the far end');
});

Deno.test('a scale whose orders would each be under the smallest order is refused, not half placed', async () => {
  const f = new Fake();
  const { last } = run(f, { ...base, kind: 'scale', buy: true, size: 1, from: 90, to: 99, count: 10, priceSkew: 0, sizeSkew: 0, postOnly: true });
  await wait(400);
  assertEquals(last()?.status, 'failed');
  assertEquals(f.open.size, 0);
});

Deno.test('a swarm sends its slices together; the guards hold the whole of an algorithm', async () => {
  const f = new Fake();
  const { last } = run(f, { ...base, kind: 'swarm', buy: true, size: 1, lots: 5, irregular: 0.3 });
  await wait(1000);
  assertEquals(last()?.status, 'done');
  assertEquals(f.log.filter((l) => l.startsWith('place Ioc buy')).length, 5);
  assertAlmostEquals(last()!.filled, 1, 1e-9, 'done once its slices are answered for, with what they filled');
  const g = new Fake();
  const r = run(g, { ...base, kind: 'chase', buy: true, size: 10, aggressive: false, offset: 0, stalk: null, chaseTo: 0, minutes: 0, onEnd: 'cancel' }, { ...GUARDS, maxUsd: 500 });
  assert(r.no?.includes('over your limit'), r.no ?? '');
});

Deno.test('a conditional order waits for its price, then sends its order', async () => {
  const f = new Fake();
  const { last } = run(f, { ...base, kind: 'when', buy: true, size: 0.5, conditions: [{ kind: 'price', coin: 'BTC', above: true, value: 105 }], join: 'and', then: { kind: 'order', req: { coin: 'BTC', buy: true, size: 0.5, kind: 'market' } } });
  await wait(500);
  assertEquals(last()?.status, 'running');
  assert(last()!.detail.startsWith('Waiting'));
  f.move(106, 106.5);
  await wait(500);
  assertEquals(last()?.status, 'done');
  assertEquals(f.log, ['order market buy 0.5']);
});

Deno.test('all conditions at once: a ratio and a candle that closes over a level after the order was set', async () => {
  // A clock moved by hand: the next hour's close comes in a moment.
  const realNow = Date.now;
  let skew = 0;
  Date.now = () => realNow() + skew;
  try {
    const f = new Fake();
    f.books.ETH = { bid: 3, ask: 3.02 };
    const hour = 3_600_000;
    const closed = Math.floor(Date.now() / hour) * hour - hour;
    // The candle closed before the order was set is over the level: it must not fire it (2026-12-20: it fired 288 ms in).
    f.candleList = [{ t: closed, o: 100, h: 101, l: 99, c: 100.5, usd: 1e6 }];
    const spec = { ...base, kind: 'when' as const, buy: false, size: 1, conditions: [{ kind: 'ratio' as const, coin: 'BTC', of: 'ETH', above: true, value: 30 }, { kind: 'close' as const, coin: 'BTC', tf: '1h' as const, above: true, value: 100 }], join: 'and' as const, then: { kind: 'order' as const, req: { coin: 'BTC', buy: false, size: 1, kind: 'market' as const } } };
    const { last, runner } = run(f, spec);
    await wait(600);
    assertEquals(last()?.status, 'running', 'the ratio is met (about 33); no candle has closed since');
    assert(last()!.detail.includes('(1 of 2)'), last()!.detail);
    // The hour closes; the exchange has not shown its candle yet: read again shortly, never the one before.
    skew = closed + 2 * hour - realNow() + 3500;
    await wait(600);
    assertEquals(last()?.status, 'running', 'the candle just closed is not there yet');
    f.candleList = [...f.candleList, { t: closed + hour, o: 100, h: 101, l: 99, c: 100.7, usd: 1e6 }];
    await wait(2500);
    assertEquals(last()?.status, 'done', last()?.detail);
    assertEquals(f.log, ['order market sell 1']);
    await runner.stopAccount(null);
  } finally {
    Date.now = realNow;
  }
});

Deno.test('a candle that closes under the level after the order was set leaves it waiting', async () => {
  const realNow = Date.now;
  let skew = 0;
  Date.now = () => realNow() + skew;
  try {
    const f = new Fake();
    const minute = 60_000;
    const closed = Math.floor(Date.now() / minute) * minute - minute;
    f.candleList = [{ t: closed, o: 100, h: 101, l: 99, c: 100.5, usd: 1e6 }];
    const { last, runner } = run(f, { ...base, kind: 'when', buy: true, size: 0.1, conditions: [{ kind: 'close', coin: 'BTC', tf: '1m', above: true, value: 100 }], join: 'and', then: { kind: 'order', req: { coin: 'BTC', buy: true, size: 0.1, kind: 'market' } } });
    skew = closed + 2 * minute - realNow() + 3500;
    f.candleList = [...f.candleList, { t: closed + minute, o: 100, h: 100, l: 98, c: 99, usd: 1e6 }];
    await wait(700);
    assertEquals(last()?.status, 'running', last()?.detail);
    assertEquals(f.log, []);
    await runner.stopAccount(null);
  } finally {
    Date.now = realNow;
  }
});

Deno.test('a TWAP back in its bounds goes on at its pace: the slices it missed do not all go at once', async () => {
  const f = new Fake();
  f.move(90, 90.5);
  const { last, runner } = run(f, { ...base, kind: 'twap', buy: true, size: 0.4, minutes: 0.04, lots: 4, jitter: 0, irregular: 0, bounds: { low: 95, high: 105, action: 'pause' }, slice: 'market', timeout: 0.5, onTimeout: 'market' });
  // Paused past the time all four slices were due.
  await wait(2800);
  assertEquals(last()?.status, 'paused');
  f.move(100, 100.5);
  // At 600 ms a slice: two in the first 900 ms at most, where every step (200 ms) sent one.
  await wait(900);
  const sent = f.log.filter((l) => l.startsWith('place')).length;
  assert(sent >= 1 && sent <= 2, `one slice now, the rest at their pace: ${f.log.join(', ')}`);
  await wait(2000);
  assertEquals(last()?.status, 'done', last()?.detail);
  assertAlmostEquals(last()!.filled, 0.4, 1e-9);
  await runner.stopAccount(null);
});

Deno.test('a size split by weight adds up to the size, every part on the step', () => {
  assertEquals(split(0.05, [1, 1, 1], 3), [0.017, 0.017, 0.016]);
  for (let k = 0; k < 200; k++) {
    const n = 2 + Math.floor(Math.random() * 60);
    const w = Array.from({ length: n }, () => 0.5 + Math.random());
    const total = Math.round(Math.random() * 100_000) / 1000;
    const parts = split(total, w, 3);
    assertEquals(parts.length, n);
    assertAlmostEquals(parts.reduce((a, b) => a + b, 0), Math.floor(total * 1000 + 1e-9) / 1000, 1e-9);
    for (const p of parts) assertEquals(Number(p.toFixed(3)), p);
  }
  assertEquals(split(1, [0, 0], 3), [0, 0]);
});

Deno.test('at a time; or the first of several; stopped, it sends nothing', async () => {
  const f = new Fake();
  const { last } = run(f, { ...base, kind: 'when', buy: true, size: 0.1, conditions: [{ kind: 'price', coin: 'BTC', above: false, value: 50 }, { kind: 'time', at: Date.now() + 300 }], join: 'or', then: { kind: 'order', req: { coin: 'BTC', buy: true, size: 0.1, kind: 'market' } } });
  await wait(800);
  assertEquals(last()?.status, 'done');
  const g = new Fake();
  const r = run(g, { ...base, kind: 'when', buy: true, size: 0.1, conditions: [{ kind: 'price', coin: 'BTC', above: true, value: 1e6 }], join: 'and', then: { kind: 'order', req: { coin: 'BTC', buy: true, size: 0.1, kind: 'market' } } });
  await wait(300);
  await r.runner.stop(r.last()!.id);
  assertEquals(r.last()?.status, 'stopped');
  assertEquals(g.log, []);
});
