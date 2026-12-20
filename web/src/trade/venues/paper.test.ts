/// <reference lib="deno.ns" />
// Training's venue and the algorithms on it, against a pretend tradoor server that answers as the real one does
// (bins/server/src/training.rs): a limit through the book fills at once, a post only that would cross is refused,
// the 50 open orders. Its answers take a while, as over the internet: an algorithm must count what it filled
// before the account is read back, or it buys it again (2026-12-20: a TWAP of 0.05 BTC filled 0.06).
import { assert, assertAlmostEquals, assertEquals } from 'jsr:@std/assert@1';
import { Runner, type Place } from '../algos.ts';
import type { AlgoSpec, AlgoState, Guards } from '../protocol.ts';
import { kindOf, PaperConn, PaperHub, PAPER_REF } from './paper.ts';
import type { Env } from './common.ts';

const GUARDS: Guards = { maxUsd: 0, band: 0.05, slippage: 0.01 };
const SYMBOL: Record<string, string> = { BTC: 'BTCUSDT', ETH: 'ETHUSDT', SOL: 'SOLUSDT' };

interface Order { id: number; symbol: string; side: 'buy' | 'sell'; kind: string; price: number; trigger: number | null; qty: number; origQty: number; reduceOnly: boolean; tif: string; cloid: string | null; createdAt: number }

/** tradoor's training server, as far as the algorithms reach it: each answer `lag` ms late. */
class Server {
  books: Record<string, { bid: number; ask: number }> = { BTCUSDT: { bid: 46215, ask: 46215.1 }, ETHUSDT: { bid: 1525, ask: 1525.01 }, SOLUSDT: { bid: 59.9, ask: 59.91 } };
  pos: Record<string, number> = {};
  orders: Order[] = [];
  fills: { id: number; symbol: string; buy: boolean; price: number; qty: number; fee: number; pnl: number; dir: string; oid: number; cloid: string | null; crossed: boolean; at: number }[] = [];
  past: (Order & { status: string; statusAt: number })[] = [];
  v = 0;
  private n = 0;
  constructor(public lag: number) {}

  private fill(o: Order, price: number) {
    this.pos[o.symbol] = (this.pos[o.symbol] ?? 0) + (o.side === 'buy' ? o.qty : -o.qty);
    this.fills.unshift({ id: ++this.n, symbol: o.symbol, buy: o.side === 'buy', price, qty: o.qty, fee: 0, pnl: 0, dir: 'Open', oid: o.id, cloid: o.cloid, crossed: true, at: Date.now() });
    this.past.unshift({ ...o, status: 'filled', statusAt: Date.now() });
  }

  /** The book moves: resting limits it reaches fill at their price. */
  move(symbol: string, bid: number, ask: number) {
    this.books[symbol] = { bid, ask };
    for (const o of [...this.orders]) {
      if (o.symbol !== symbol || !((o.side === 'buy' && ask <= o.price) || (o.side === 'sell' && bid >= o.price))) continue;
      this.orders = this.orders.filter((x) => x !== o);
      this.fill(o, o.price);
      this.v++;
    }
  }

  answer(method: string, path: string, body: any): [number, unknown] {
    if (method === 'GET' && path === '/version') return [200, { v: this.v }];
    if (method === 'GET' && path === '') {
      const positions = Object.entries(this.pos).filter(([, q]) => Math.abs(q) > 1e-9).map(([symbol, q]) => ({ symbol, side: q > 0 ? 'long' : 'short', qty: Math.abs(q), entry: 1, leverage: 20, margin: 1, cross: true, tp: null, sl: null, liquidation: 0, openedAt: 0, funding: 0, tpId: -1, slId: -2 }));
      return [200, { wallet: 100_000, leverage: {}, cross: {}, mmr: {}, maker: 0.0002, taker: 0.0005, positions, orders: this.orders, quotes: {}, v: this.v }];
    }
    if (method === 'GET' && path === '/fills') return [200, { fills: this.fills }];
    if (method === 'GET' && path === '/orders/past') return [200, { orders: this.past }];
    if (method === 'POST' && path === '/orders') {
      const b = this.books[body.symbol]!;
      const buy = body.side === 'buy';
      if (body.type === 'stop' || body.type === 'stop_limit') {
        const o: Order = { id: ++this.n, symbol: body.symbol, side: body.side, kind: body.type, price: body.price ?? body.trigger, trigger: body.trigger, qty: body.qty, origQty: body.qty, reduceOnly: !!body.reduceOnly, tif: 'gtc', cloid: null, createdAt: Date.now() };
        this.orders.push(o);
        this.v++;
        return [201, { order: o.id, status: 'open' }];
      }
      const through = buy ? body.price >= b.ask : body.price <= b.bid;
      if (through && body.tif === 'alo') return [400, { error: 'post only, and it would have crossed the book' }];
      const o: Order = { id: ++this.n, symbol: body.symbol, side: body.side, kind: body.type, price: body.price, trigger: null, qty: body.qty, origQty: body.qty, reduceOnly: !!body.reduceOnly, tif: body.tif ?? 'gtc', cloid: body.cloid ?? null, createdAt: Date.now() };
      this.v++;
      if (through) {
        const at = buy ? b.ask : b.bid;
        this.fill(o, at);
        return [201, { order: o.id, status: 'filled', filled: { price: at, qty: o.qty } }];
      }
      if (body.tif === 'ioc') {
        this.past.unshift({ ...o, status: 'cancelled', statusAt: Date.now() });
        return [201, { order: o.id, status: 'cancelled' }];
      }
      if (this.orders.length >= 50) return [400, { error: 'at most 50 open orders' }];
      this.orders.push(o);
      return [201, { order: o.id, status: 'open' }];
    }
    const close = path.match(/^\/positions\/(\w+)\/close$/);
    if (method === 'POST' && close) {
      if (!this.pos[close[1]!]) return [404, { error: `no ${close[1]} position` }];
      this.pos[close[1]!] = 0;
      this.orders = this.orders.filter((o) => !(o.symbol === close[1] && o.reduceOnly));
      this.v++;
      return [200, { closed: true }];
    }
    const id = Number(path.split('/')[2]);
    const o = this.orders.find((x) => x.id === id);
    if (method === 'DELETE') {
      if (!o) return [404, { error: `order ${id} is no longer open: filled or cancelled` }];
      this.orders = this.orders.filter((x) => x !== o);
      this.past.unshift({ ...o, status: 'cancelled', statusAt: Date.now() });
      this.v++;
      return [200, { id }];
    }
    if (method === 'PATCH') {
      if (!o) return [404, { error: `order ${id} is no longer open: filled or cancelled` }];
      if (body.price !== undefined) o.price = body.price;
      if (body.trigger !== undefined) o.trigger = body.trigger;
      if (body.qty !== undefined) o.qty = body.qty;
      this.v++;
      return [200, { id, status: 'open' }];
    }
    return [404, { error: 'no such route' }];
  }

  /** In place of `fetch`: the answer, `lag` ms on. */
  fetch = async (url: string | URL, init?: RequestInit): Promise<Response> => {
    const path = String(url).replace(/^\/api\/training/, '').split('?')[0]!;
    const body = init?.body ? JSON.parse(String(init.body)) : undefined;
    await new Promise((r) => setTimeout(r, this.lag));
    const [status, data] = this.answer(init?.method ?? 'GET', path, body);
    return new Response(JSON.stringify(data), { status, headers: { 'content-type': 'application/json' } });
  };
}

/** The training venue on a pretend server, and an algorithm runner on it. */
function setUp(server: Server) {
  const real = globalThis.fetch;
  globalThis.fetch = server.fetch as typeof fetch;
  const env: Env = { say: () => {}, secret: async () => null, activity: () => () => {}, auth: () => ({}) };
  const hub = new PaperHub('testnet', env);
  for (const [coin, sym] of Object.entries(SYMBOL)) hub.books[coin] = server.books[sym]!;
  const conn = new PaperConn(PAPER_REF, hub);
  conn.subscribe();
  const place: Place = { conn: () => conn, books: () => hub.books, market: (_a, coin) => hub.markets.get(coin), want: () => {}, candles: async () => [] };
  const states: AlgoState[][] = [];
  const runner = new Runner(place, (m) => m.t === 'algos' && states.push(m.algos));
  const last = () => states.at(-1)?.[0];
  const done = async (ms: number) => {
    const end = Date.now() + ms;
    while (Date.now() < end && last()?.status !== 'done' && last()?.status !== 'failed') await new Promise((r) => setTimeout(r, 50));
    return last();
  };
  const tearDown = async () => {
    await runner.stopAccount(null);
    conn.unsubscribe();
    // Reads still on their way finish before the real fetch is back.
    await new Promise((r) => setTimeout(r, server.lag * 4 + 50));
    globalThis.fetch = real;
  };
  return { hub, conn, runner, last, done, tearDown };
}

const base = { account: 'paper', reduceOnly: false } as const;
const test = (name: string, fn: () => Promise<void>) => Deno.test({ name, fn, sanitizeOps: false, sanitizeResources: false });

test('a TWAP of market slices fills its size and no more, with the server slow to answer', async () => {
  const server = new Server(250);
  const t = setUp(server);
  try {
    assertEquals(t.runner.start({ ...base, kind: 'twap', coin: 'BTC', buy: true, size: 0.05, minutes: 0.05, lots: 5, jitter: 0, irregular: 0, bounds: null, slice: 'market', timeout: 0.5, onTimeout: 'market' }, GUARDS), null);
    const s = await t.done(8000);
    assertEquals(s?.status, 'done', s?.detail);
    assertAlmostEquals(server.pos.BTCUSDT ?? 0, 0.05, 1e-9, `the position is the TWAP's size: ${server.pos.BTCUSDT}`);
    assertAlmostEquals(s!.filled, 0.05, 1e-9, 'and it says so');
  } finally {
    await t.tearDown();
  }
});

test('an uneven TWAP with jitter sells exactly its size', async () => {
  const server = new Server(180);
  const t = setUp(server);
  try {
    t.runner.start({ ...base, kind: 'twap', coin: 'ETH', buy: false, size: 1, minutes: 0.08, lots: 10, jitter: 0.5, irregular: 0.5, bounds: null, slice: 'market', timeout: 0.5, onTimeout: 'market' }, GUARDS);
    const s = await t.done(12000);
    assertEquals(s?.status, 'done', s?.detail);
    assertAlmostEquals(server.pos.ETHUSDT ?? 0, -1, 1e-9, `sold ${server.pos.ETHUSDT}`);
  } finally {
    await t.tearDown();
  }
});

test('a swarm fills its whole size: its slices add up on the size step', async () => {
  const server = new Server(120);
  const t = setUp(server);
  try {
    t.runner.start({ ...base, kind: 'swarm', coin: 'SOL', buy: true, size: 20, lots: 10, irregular: 0.5 }, GUARDS);
    const s = await t.done(5000);
    assertEquals(s?.status, 'done', s?.detail);
    assertAlmostEquals(server.pos.SOLUSDT ?? 0, 20, 1e-9, `bought ${server.pos.SOLUSDT}, not 19.94`);
    assertAlmostEquals(s!.filled, 20, 1e-9);
  } finally {
    await t.tearDown();
  }
});

test('a chase out of time takes the rest at the market, and counts it', async () => {
  const server = new Server(150);
  const t = setUp(server);
  try {
    // Far behind the book, so it never fills resting: its time runs out, then the market.
    t.runner.start({ ...base, kind: 'chase', coin: 'BTC', buy: false, size: 0.004, aggressive: false, offset: 300, stalk: null, chaseTo: 0, minutes: 0.02, onEnd: 'market' }, GUARDS);
    const s = await t.done(6000);
    assertEquals(s?.status, 'done', s?.detail);
    assertAlmostEquals(server.pos.BTCUSDT ?? 0, -0.004, 1e-9);
    assertAlmostEquals(s!.filled, 0.004, 1e-9, `it says it filled ${s!.filled}`);
    assertEquals(server.orders.length, 0, 'nothing left resting');
  } finally {
    await t.tearDown();
  }
});

test('a chase at the best bid rests there and fills when the price comes down to it', async () => {
  const server = new Server(80);
  const t = setUp(server);
  try {
    t.runner.start({ ...base, kind: 'chase', coin: 'BTC', buy: true, size: 0.01, aggressive: false, offset: 0, stalk: null, chaseTo: 0, minutes: 0, onEnd: 'cancel' }, GUARDS);
    await new Promise((r) => setTimeout(r, 800));
    assertEquals(server.orders.map((o) => [o.price, o.tif]), [[46215, 'alo']], 'one post only at the bid');
    server.move('BTCUSDT', 46214.9, 46215);
    const s = await t.done(4000);
    assertEquals(s?.status, 'done', s?.detail);
    assertAlmostEquals(server.pos.BTCUSDT ?? 0, 0.01, 1e-9);
    assertEquals(server.fills.length, 1, 'filled once, never placed again');
  } finally {
    await t.tearDown();
  }
});

test('a scale over the 50 open orders leaves none behind and says so', async () => {
  const server = new Server(40);
  const t = setUp(server);
  try {
    t.runner.start({ ...base, kind: 'scale', coin: 'ETH', buy: true, size: 3, from: 1500, to: 1450, count: 60, priceSkew: 0, sizeSkew: 0, postOnly: true }, GUARDS);
    const s = await t.done(6000);
    assertEquals(s?.status, 'failed');
    assert(/none of its orders were left/.test(s!.detail), s!.detail);
    assertEquals(server.orders.length, 0, `${server.orders.length} orders left resting`);
  } finally {
    await t.tearDown();
  }
});

test('a scale places its size exactly, every order on the size step', async () => {
  const server = new Server(20);
  const t = setUp(server);
  try {
    t.runner.start({ ...base, kind: 'scale', coin: 'ETH', buy: true, size: 1, from: 1500, to: 1450, count: 7, priceSkew: 0.5, sizeSkew: -0.7, postOnly: true }, GUARDS);
    const s = await t.done(4000);
    assertEquals(s?.status, 'done', s?.detail);
    assertEquals(server.orders.length, 7);
    assertAlmostEquals(server.orders.reduce((n, o) => n + o.qty, 0), 1, 1e-9);
    for (const o of server.orders) assertEquals(Number(o.qty.toFixed(3)), o.qty, `${o.qty} is off ETH's 0.001 step`);
  } finally {
    await t.tearDown();
  }
});

Deno.test('a long\'s stop moved up past its entry is still called its stop, and a take profit its take profit', () => {
  const book = { bid: 110, ask: 110.1 };
  // A long's closing orders sell: under the price now is its stop, over it its take profit, wherever the entry was.
  assertEquals(kindOf({ kind: 'stop', side: 'sell', trigger: 105, price: 105 }, book), 'Stop Market');
  assertEquals(kindOf({ kind: 'stop', side: 'sell', trigger: 115, price: 115 }, book), 'Take Profit Market');
  assertEquals(kindOf({ kind: 'stop', side: 'buy', trigger: 115, price: 115 }, book), 'Stop Market', "a short's stop is over the price");
  assertEquals(kindOf({ kind: 'stop_limit', side: 'buy', trigger: 100, price: 100.5 }, book), 'Take Profit Limit');
  assertEquals(kindOf({ kind: 'stop', side: 'sell', trigger: 105, price: 105 }, undefined, 110), 'Stop Market', 'the last trade stands in for the book');
  assertEquals(kindOf({ kind: 'limit', side: 'buy', trigger: null, price: 100 }, book), 'Limit');
});

test('the kill switch pressed just after a load closes everything, not what the page has yet read', async () => {
  const server = new Server(150);
  server.pos = { BTCUSDT: 0.2, ETHUSDT: -1 };
  server.orders.push({ id: 900, symbol: 'SOLUSDT', side: 'buy', kind: 'limit', price: 50, trigger: null, qty: 1, origQty: 1, reduceOnly: false, tif: 'gtc', cloid: null, createdAt: 0 });
  const t = setUp(server);
  try {
    // The first read is still on its way.
    const t0 = Date.now();
    assertEquals(await t.conn.flatten(null, GUARDS), null);
    const ms = Date.now() - t0;
    // One read, the orders off together, the positions closed together: three round trips, not one per thing.
    assert(ms < 4 * 150, `the kill switch took ${ms} ms`);
    assertEquals(Object.values(server.pos).filter((q) => q !== 0), [], 'every position closed');
    assertEquals(server.orders.length, 0, 'and every order off');
  } finally {
    await t.tearDown();
  }
});

test('a line dragged to any price moves the order to one on the coin\'s step; a stop-limit keeps its gap', async () => {
  const server = new Server(20);
  const t = setUp(server);
  try {
    await new Promise((r) => setTimeout(r, 200));
    assertEquals(await t.conn.place({ coin: 'BTC', buy: true, size: 0.01, kind: 'limit', price: 46121.52309879175, tif: 'Gtc', guards: GUARDS }), null);
    assertEquals(await t.conn.place({ coin: 'BTC', buy: true, size: 0.01, kind: 'stopLimit', trigger: 46400, price: 46410, guards: GUARDS }), null);
    await new Promise((r) => setTimeout(r, 200));
    assertEquals(server.orders.map((o) => o.price), [46121.5, 46410]);
    const limit = t.conn.state.orders.find((o) => o.trigger === null)!;
    const stop = t.conn.state.orders.find((o) => o.trigger !== null)!;
    assertEquals(await t.conn.move(limit, 46100.04999), null);
    assertEquals(await t.conn.move(stop, 46350.0371), null);
    assertEquals(server.orders.map((o) => [o.price, o.trigger]), [[46100, null], [46360, 46350]], 'the limit on the step; the stop-limit moved whole, 10 over its trigger as before');
  } finally {
    await t.tearDown();
  }
});
