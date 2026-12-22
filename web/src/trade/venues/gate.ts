/**
 * Gate in the trade worker: USDT perpetuals (futures API v4), on the real
 * exchange or its testnet. One hub a network: the contracts, one public
 * socket for best bids and asks and the books a DOM draws. Each account has
 * a private socket of its own, logged in with an HMAC-SHA512 of its secret:
 * orders, cancels and changes go over it (Gate's WebSocket API), and its
 * orders, fills, positions and balance changes come back on it.
 *
 * WebSocket first: an order goes over the socket when it is logged in, or is
 * within 100 ms; otherwise over REST through tradoor's server (Gate gives its
 * signed routes, and its testnet everything, no CORS). REST also does what
 * the socket does not — leverage, TP / SL and stops (Gate's price-triggered
 * orders), the account's figures — and reads the account afresh when the
 * socket says something changed.
 *
 * Sizes are whole contracts on Gate (BTC's is 0.0001 BTC); tradoor speaks in
 * coins and turns them into contracts here. Every order carries tradoor's
 * broker id, `X-Gate-Channel-Id`: in the socket's `req_header`, and added by
 * the server on REST.
 */
import { BROKER } from '../broker';
import type { AccountRef, Fill, FundingPay, Guards, Link, MarketInfo, Network, OpenOrder, OrderRequest, PastOrder, Position } from '../protocol';
import { midOf, reprice } from '../reprice';
import { emptyState, Follows, guard, isPartial, num, partialSize, throttle, TF_MS, tpslOf, type Candle, type Child, type Conn, type Env, type Hub } from './common';
import { carry, hmac512hex, queryOf, sha512hex } from './rest';

export const GATE: Record<Network, { ws: string; rest: string }> = {
  mainnet: { ws: 'wss://fx-ws.gateio.ws/v4/ws/usdt', rest: 'https://api.gateio.ws' },
  testnet: { ws: 'wss://ws-testnet.gate.com/v4/ws/futures/usdt', rest: 'https://api-testnet.gateapi.io' },
};
const BASE = '/api/v4/futures/usdt';
/** How long an order waits for the account's socket before it goes over REST. */
const SOCKET_WAIT_MS = 100;

interface Market extends MarketInfo {
  contract: string;
  /** Coins in one contract. */
  q: number;
  tick: number;
  minContracts: number;
}

/** An account's key as kept: the API key and its secret, one JSON. */
interface Creds {
  k: string;
  s: string;
}

type Method = 'GET' | 'POST' | 'PUT' | 'DELETE';

const parse = (d: unknown): any => {
  if (typeof d !== 'string') return null;
  try {
    return JSON.parse(d);
  } catch {
    return null;
  }
};

const now = () => Math.floor(Date.now() / 1000);

/** Gate's refusals in words, where its own labels are terse. */
const WORDS: Record<string, string> = {
  INVALID_KEY: 'Gate does not know this API key (a testnet key works on the testnet only, a real one on the real exchange)',
  INVALID_SIGNATURE: 'Wrong secret for this API key',
  FORBIDDEN: 'This API key may not trade futures: turn Perpetual Futures on for it on Gate',
  INSUFFICIENT_AVAILABLE: 'Not enough balance for it',
  BALANCE_NOT_ENOUGH: 'Not enough balance for it',
  ORDER_NOT_FOUND: 'Gate has no such order',
  ORDER_FOK: 'Fill or kill, and it could not fill at once',
  ORDER_POC_IMMEDIATE: 'Post only, and it would have crossed the book',
  REDUCE_ONLY_FAIL: 'Reduce only, and there is no position for it to reduce',
  INVALID_PRICE: 'Not a price Gate takes for this market',
  PRICE_TOO_DEVIATED: "Too far from the market for Gate's price band",
  ORDER_SIZE_TOO_SMALL: "Under Gate's smallest order for this market",
  TOO_MANY_ORDERS: 'Too many open orders on this market',
  POSITION_EMPTY: 'There is no position',
  USER_NOT_FOUND: 'This account has no futures account on Gate yet: open one there first',
};
const refusal = (label: unknown, message: unknown) => WORDS[String(label)] ?? (message ? `${message}${label ? ` (${label})` : ''}` : `Refused (${label})`);

/** A Gate WebSocket API request's signature: event, channel, the request as JSON and the time, a line each. */
export const apiSignText = (channel: string, param: unknown, time: number) => `api\n${channel}\n${JSON.stringify(param)}\n${time}`;
/** A REST request's: method, path, query, the body's SHA-512 and the time, a line each. */
export const restSignText = async (method: Method, path: string, query: string, body: string, time: number) => `${method}\n${path}\n${query}\n${await sha512hex(body)}\n${time}`;

/** A private socket, logged in: resolves with it and the account's user id once Gate says so, rejects with its words. */
function login(url: string, c: Creds): Promise<{ ws: WebSocket; uid: string }> {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(url);
    const timer = setTimeout(() => (ws.close(), reject(new Error('Gate did not answer the login'))), 10_000);
    ws.onopen = async () => {
      const time = now();
      const channel = 'futures.login';
      ws.send(JSON.stringify({ time, channel, event: 'api', payload: { req_id: 'login', timestamp: String(time), api_key: c.k, signature: await hmac512hex(c.s, apiSignText(channel, {}, time)), req_param: {} } }));
    };
    ws.onmessage = (e) => {
      const m = parse(e.data);
      if (m?.header?.channel !== 'futures.login') return;
      clearTimeout(timer);
      ws.onmessage = null;
      if (String(m.header.status) === '200') resolve({ ws, uid: String(m.data?.result?.uid ?? '') });
      else (ws.close(), reject(new Error(refusal(m.data?.errs?.label, m.data?.errs?.message))));
    };
    ws.onerror = () => (clearTimeout(timer), reject(new Error('Gate could not be reached')));
  });
}

/** One signed REST request through tradoor's server: Gate's answer, or its refusal in words. */
async function rest(env: Env, network: Network, c: Creds | null, method: Method, path: string, params: Record<string, string | number | undefined> = {}, json?: unknown): Promise<{ error: string | null; data: any }> {
  const full = `${BASE}${path}`;
  const query = queryOf(params);
  const body = json === undefined ? '' : JSON.stringify(json);
  let headers: Record<string, string> = {};
  if (c) {
    const time = now();
    headers = { KEY: c.k, Timestamp: String(time), SIGN: await hmac512hex(c.s, await restSignText(method, full, query, body, time)) };
  }
  const r = await carry(env, 'gate', network === 'testnet', { method, path: full, query, body, headers });
  if (r.refused) return { error: r.refused, data: null };
  if (r.status >= 400 || (r.json && !Array.isArray(r.json) && r.json.label)) return { error: refusal(r.json?.label, r.json?.message ?? r.json?.detail), data: null };
  return { error: null, data: r.json };
}

export class GateHub implements Hub {
  markets = new Map<string, MarketInfo>();
  byCoin = new Map<string, Market>();
  byContract = new Map<string, Market>();
  books: Record<string, { bid: number; ask: number }> = {};
  marks: Record<string, number> = {};
  link: Link = 'closed';
  private ws: WebSocket | null = null;
  private retry = 0;
  private ping = 0;
  private pingAt = 0;
  private conns = new Map<string, GateConn>();
  private followed = new Set<string>();
  private ladders = new Set<string>();
  private closed = false;
  private sayBooks = throttle(80, () => this.env.say({ t: 'books', venue: 'gate', network: this.network, books: this.books }));

  constructor(
    readonly network: Network,
    readonly env: Env,
  ) {}

  get api() {
    return GATE[this.network];
  }

  /** Public REST: straight to Gate for the real exchange (it lets browsers), through tradoor for the testnet (it does not). */
  async get(path: string, params: Record<string, string | number> = {}): Promise<any> {
    if (this.network === 'testnet') {
      const r = await rest(this.env, this.network, null, 'GET', path, params);
      if (r.error) throw new Error(r.error);
      return r.data;
    }
    const q = queryOf(params);
    const res = await fetch(`${this.api.rest}${BASE}${path}${q ? `?${q}` : ''}`);
    const body = await res.json().catch(() => null);
    if (!res.ok || !body) throw new Error(body?.message ?? `Gate answered ${res.status}`);
    return body;
  }

  async start() {
    for (const c of (await this.get('/contracts')) as any[]) {
      if (c.status !== 'trading' || c.in_delisting || !String(c.name).endsWith('_USDT')) continue;
      const q = num(c.quanto_multiplier);
      if (!(q > 0)) continue;
      const tick = num(c.order_price_round) || 0.01;
      const m: Market = {
        coin: String(c.name).slice(0, -5),
        contract: c.name,
        q,
        tick,
        minContracts: Math.max(1, num(c.order_size_min)),
        szDecimals: decimals(q),
        pxDecimals: decimals(tick),
        maxLeverage: num(c.leverage_max) || 1,
        minUsd: Math.max(1, num(c.order_size_min)) * q * num(c.mark_price),
      };
      this.byCoin.set(m.coin, m);
      this.byContract.set(m.contract, m);
      this.markets.set(m.coin, m);
      if (num(c.mark_price) > 0) this.marks[m.coin] = num(c.mark_price);
    }
    this.env.say({ t: 'markets', venue: 'gate', network: this.network, markets: [...this.byCoin.values()].map(({ coin, szDecimals, pxDecimals, maxLeverage, minUsd }) => ({ coin, szDecimals, pxDecimals, maxLeverage, minUsd })) });
    this.connect();
  }

  add(conn: Conn) {
    const c = conn as unknown as GateConn;
    this.conns.set(c.ref.id, c);
    c.subscribe();
  }

  remove(id: string) {
    this.conns.get(id)?.unsubscribe();
    this.conns.delete(id);
  }

  close() {
    this.closed = true;
    clearInterval(this.ping);
    this.ws?.close();
    this.ws = null;
    for (const c of this.conns.values()) c.unsubscribe();
  }

  private open = () => this.ws?.readyState === WebSocket.OPEN;

  private setLink(l: Link) {
    if (this.link === l) return;
    this.link = l;
    this.env.say({ t: 'link', venue: 'gate', network: this.network, link: l });
  }

  private send(channel: string, event: string, payload: unknown[]) {
    if (this.open()) this.ws!.send(JSON.stringify({ time: now(), channel, event, payload }));
  }

  private tickers(coins: Iterable<string>, event: 'subscribe' | 'unsubscribe') {
    const list = [...coins].flatMap((c) => (this.byCoin.has(c) ? [this.byCoin.get(c)!.contract] : []));
    if (list.length) this.send('futures.book_ticker', event, list);
  }

  private book(coin: string, event: 'subscribe' | 'unsubscribe') {
    const m = this.byCoin.get(coin);
    if (m) this.send('futures.order_book', event, [m.contract, '20', '0']);
  }

  private connect() {
    if (this.closed) return;
    this.setLink('connecting');
    const sock = new WebSocket(this.api.ws);
    this.ws = sock;
    sock.onopen = () => {
      if (this.ws !== sock) return;
      this.retry = 0;
      this.setLink('open');
      this.tickers(this.followed, 'subscribe');
      for (const c of this.ladders) this.book(c, 'subscribe');
      clearInterval(this.ping);
      const ping = () => this.open() && ((this.pingAt = performance.now()), sock.send(JSON.stringify({ time: now(), channel: 'futures.ping' })));
      ping();
      this.ping = setInterval(ping, 5_000) as unknown as number;
    };
    sock.onmessage = (e) => this.ws === sock && this.onMessage(parse(e.data));
    sock.onclose = () => {
      if (this.ws !== sock) return;
      this.ws = null;
      this.setLink('closed');
      setTimeout(() => this.connect(), [1000, 2000, 5000, 10_000][Math.min(this.retry++, 3)]);
    };
  }

  private onMessage(m: any) {
    if (!m) return;
    if (m.channel === 'futures.pong') {
      if (this.pingAt) this.env.say({ t: 'rtt', venue: 'gate', network: this.network, ms: Math.round(performance.now() - this.pingAt) });
      this.pingAt = 0;
      return;
    }
    if (m.channel === 'futures.book_ticker' && m.event === 'update' && m.result) {
      const market = this.byContract.get(m.result.s);
      if (!market) return;
      this.books[market.coin] = { bid: num(m.result.b), ask: num(m.result.a) };
      for (const c of this.conns.values()) c.priced();
      this.sayBooks();
    } else if (m.channel === 'futures.order_book' && m.event === 'all' && m.result) {
      const market = this.byContract.get(m.result.contract);
      if (market) this.readBook(market, m.result);
    }
  }

  /** Twenty levels a side, whole each time: sizes from contracts to coins. */
  private readBook(m: Market, r: any) {
    const side = (l: any[] | undefined) => (l ?? []).map((x): [number, number] => [num(x.p), num(x.s) * m.q]);
    this.env.say({ t: 'depth', venue: 'gate', network: this.network, coin: m.coin, bids: side(r.bids), asks: side(r.asks) });
  }

  private follows = new Follows((c, t, l) => this.apply(c, t, l));
  follow(coins: string[], tickets: { account: string; coin: string }[], ladders: string[] = []) {
    this.follows.panels(coins, tickets, ladders);
  }
  want(owner: string, coins: string[]) {
    this.follows.want(owner, coins);
  }

  private apply(coins: string[], tickets: { account: string; coin: string }[], ladders: string[]) {
    const nextLadders = new Set(ladders.filter((c) => this.byCoin.has(c)));
    for (const c of this.ladders) if (!nextLadders.has(c)) this.book(c, 'unsubscribe');
    for (const c of nextLadders) if (!this.ladders.has(c)) this.book(c, 'subscribe');
    this.ladders = nextLadders;
    const next = new Set([...coins, ...tickets.map((t) => t.coin)].filter((c) => this.byCoin.has(c)));
    this.tickers([...this.followed].filter((c) => !next.has(c)), 'unsubscribe');
    this.tickers([...next].filter((c) => !this.followed.has(c)), 'subscribe');
    this.followed = next;
  }

  async candles(coin: string, tf: string, count: number): Promise<Candle[]> {
    const m = this.byCoin.get(coin);
    if (!m || !TF_MS[tf]) return [];
    const rows = (await this.get('/candlesticks', { contract: m.contract, interval: tf, limit: Math.min(count, 1000) })) as any[];
    return rows.map((r) => ({ t: num(r.t) * 1000, o: num(r.o), h: num(r.h), l: num(r.l), c: num(r.c), usd: num(r.sum) })).sort((a, b) => a.t - b.t);
  }

  /** The best bid and ask now: the stream's, or asked for when the coin is not followed. */
  async best(coin: string): Promise<{ bid: number; ask: number }> {
    const b = this.books[coin];
    if (b && b.bid > 0 && b.ask > 0) return b;
    const m = this.byCoin.get(coin);
    if (!m) throw new Error(`${coin} is not traded on Gate`);
    const t = ((await this.get('/tickers', { contract: m.contract })) as any[])[0];
    const fresh = { bid: num(t?.highest_bid), ask: num(t?.lowest_ask) };
    if (!(fresh.bid > 0 && fresh.ask > 0)) throw new Error(`No price for ${coin}`);
    return fresh;
  }
}

/** Decimals a step has: 0.0001 → 4, 10 → 0. */
export const decimals = (step: number): number => {
  if (!(step > 0) || step >= 1) return 0;
  const s = step.toFixed(12).replace(/0+$/, '');
  return s.length - s.indexOf('.') - 1;
};

/** An order's text, tradoor's id for it: `t-` and at most 28 of letters, digits, `_`, `-`, `.`. */
const textId = () => `t-td${Date.now().toString(36)}${crypto.getRandomValues(new Uint32Array(1))[0]!.toString(36)}`;

const TIF_IN: Record<string, string> = { Gtc: 'gtc', Alo: 'poc', Ioc: 'ioc' };
const TIF_OUT: Record<string, string> = { gtc: 'Gtc', poc: 'Alo', ioc: 'Ioc', fok: 'Ioc' };

/** Why Gate finished an order that did not fill, by `finish_as`, said aloud when it was not tradoor's doing. */
const WHY: Record<string, string> = {
  ioc: 'what did not fill at once was cancelled',
  reduce_only: 'reduce only, and the position was smaller',
  position_closed: 'the position it reduced closed',
  reduce_out: 'reduce only, and it would have flipped the position',
  stp: 'it would have traded with your own order',
  liquidated: 'the account was liquidated',
  auto_deleveraged: 'the position was auto-deleveraged',
};

/** How many of the kill switch's requests are out at once: quick, and well inside Gate's rate limit. */
export const FLATTEN_AT_ONCE = 10;

/** `run` over every item, at most `n` at a time; done when all are. */
async function pooled<T>(items: T[], n: number, run: (item: T) => Promise<void>): Promise<void> {
  let next = 0;
  const worker = async () => {
    while (next < items.length) await run(items[next++] as T);
  };
  await Promise.all(Array.from({ length: Math.min(n, items.length) }, worker));
}

export class GateConn implements Conn {
  state = emptyState();
  private ws: WebSocket | null = null;
  private uid = '';
  private stopped = true;
  private retry = 0;
  private timer = 0;
  private ping = 0;
  private poller = 0;
  private waiting = new Map<string, (m: any) => void>();
  private seq = 0;
  private ready: Promise<void> = new Promise(() => {});
  private readyNow: () => void = () => {};
  /** Gate's ids are 64-bit numbers: each gets a small one of tradoor's. */
  private ids = new Map<string, number>();
  private orderIds = new Map<number, string>();
  private open = new Map<string, OpenOrder>();
  /** Price-triggered orders (TP / SL, stops) as Gate lists them, by id: kept whole to place again when moved. */
  private triggers = new Map<string, any>();
  private closed: PastOrder[] = [];
  private kids = new Set<string>();
  private available = 0;
  private changed = throttle(50, () => {
    this.state.at = Date.now();
    this.hub.env.say({ t: 'state', account: this.ref.id, state: this.state });
  });
  /** The account read afresh, once, a moment after the socket says something changed. */
  private refresh = throttle(300, () => void this.readAccount());

  constructor(
    public ref: AccountRef,
    private hub: GateHub,
  ) {
    this.renew();
  }

  private renew() {
    this.ready = new Promise((r) => (this.readyNow = r));
  }

  private idOf(id: string): number {
    let n = this.ids.get(id);
    if (n === undefined) {
      n = this.ids.size + 1;
      this.ids.set(id, n);
      this.orderIds.set(n, id);
    }
    return n;
  }

  private async creds(): Promise<Creds> {
    let raw: Uint8Array | null;
    try {
      raw = await this.hub.env.secret(this.ref.id);
    } catch {
      throw new Error('The keys are locked: unlock them to trade');
    }
    if (!raw) throw new Error('This account has no API key');
    try {
      return JSON.parse(new TextDecoder().decode(raw)) as Creds;
    } finally {
      raw.fill(0);
    }
  }

  private async rest(method: Method, path: string, params: Record<string, string | number | undefined> = {}, json?: unknown) {
    let c: Creds;
    try {
      c = await this.creds();
    } catch (e) {
      return { error: e instanceof Error ? e.message : String(e), data: null };
    }
    return rest(this.hub.env, this.hub.network, c, method, path, params, json);
  }

  /** A REST request noted in the activity. */
  private async rested(what: string, method: Method, path: string, params: Record<string, string | number | undefined> = {}, json?: unknown, quiet = false) {
    if (this.ref.mode !== 'trade') return { error: 'Watching only: this account has no API key', data: null };
    const note = quiet ? () => {} : this.hub.env.activity(this.ref.id, what);
    note('sent', '');
    const r = await this.rest(method, path, params, json);
    note(r.error ? 'refused' : 'ok', r.error ?? 'accepted');
    return r;
  }

  subscribe() {
    if (!this.stopped) return;
    this.stopped = false;
    void this.connect();
  }

  unsubscribe() {
    this.stopped = true;
    clearTimeout(this.timer);
    clearInterval(this.ping);
    clearInterval(this.poller);
    this.poller = 0;
    this.ws?.close();
    this.ws = null;
  }

  private async connect() {
    if (this.stopped) return;
    let got: { ws: WebSocket; uid: string };
    try {
      got = await login(this.hub.api.ws, await this.creds());
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      if (!/locked/.test(msg) && this.retry === 0) this.hub.env.say({ t: 'error', message: `${this.ref.label}: ${msg}` });
      if (!/locked/.test(msg)) this.pollSoon();
      this.timer = setTimeout(() => void this.connect(), [5000, 15_000, 30_000, 60_000][Math.min(this.retry++, 3)]) as unknown as number;
      return;
    }
    const sock = got.ws;
    if (this.stopped) return sock.close();
    this.ws = sock;
    this.retry = 0;
    clearInterval(this.poller);
    this.poller = 0;
    sock.onmessage = (e) => this.ws === sock && this.onMessage(parse(e.data));
    sock.onclose = () => {
      if (this.ws !== sock) return;
      this.ws = null;
      clearInterval(this.ping);
      this.renew();
      for (const w of this.waiting.values()) w({ header: { status: 'closed' }, data: { errs: { message: 'The line to Gate closed: check the order before sending it again' } } });
      this.waiting.clear();
      this.timer = setTimeout(() => void this.connect(), 1000) as unknown as number;
    };
    // The user id names the account's channels: the login's, else the account's own.
    await this.readAccount();
    this.uid ||= got.uid;
    await this.listen(sock);
    clearInterval(this.ping);
    this.ping = setInterval(() => {
      if (sock.readyState === WebSocket.OPEN) sock.send(JSON.stringify({ time: now(), channel: 'futures.ping' }));
      // The figures Gate pushes no change for (a price moving the P&L): read every 15 s.
      this.refresh();
    }, 15_000) as unknown as number;
    this.readyNow();
    void this.snapshot();
  }

  /** The account's channels, each subscription signed. */
  private async listen(sock: WebSocket) {
    const c = await this.creds().catch(() => null);
    if (!c) return;
    for (const [channel, payload] of [
      ['futures.orders', [this.uid, '!all']],
      ['futures.usertrades', [this.uid, '!all']],
      ['futures.positions', [this.uid, '!all']],
      ['futures.balances', [this.uid]],
      ['futures.autoorders', [this.uid, '!all']],
    ] as [string, string[]][]) {
      const time = now();
      const SIGN = await hmac512hex(c.s, `channel=${channel}&event=subscribe&time=${time}`);
      if (sock.readyState === WebSocket.OPEN) sock.send(JSON.stringify({ time, channel, event: 'subscribe', payload, auth: { method: 'api_key', KEY: c.k, SIGN } }));
    }
  }

  /** The socket will not log in: the account read over REST every 3 s until it does. */
  private pollSoon() {
    if (this.poller || this.stopped) return;
    void this.snapshot();
    this.poller = setInterval(() => (this.ws ? (clearInterval(this.poller), (this.poller = 0)) : void this.snapshot()), 3000) as unknown as number;
  }

  /** Everything read over REST: the figures and positions, open orders, TP / SL and stops, the latest fills. */
  private async snapshot() {
    if (this.ref.mode !== 'trade') return;
    const [orders, triggers, fills] = await Promise.all([this.rest('GET', '/orders', { status: 'open', limit: 100 }), this.rest('GET', '/price_orders', { status: 'open', limit: 100 }), this.rest('GET', '/my_trades', { limit: 100 }), this.readAccount()]);
    if (!orders.error) this.readOrders(orders.data ?? [], true);
    if (!triggers.error) this.readTriggers(triggers.data ?? [], true);
    if (!fills.error) this.readFills(fills.data ?? []);
  }

  /** The account's figures and positions, over REST: Gate's pushes carry changes, not the figures. */
  private async readAccount() {
    if (this.ref.mode !== 'trade') return;
    const [a, p] = await Promise.all([this.rest('GET', '/accounts'), this.rest('GET', '/positions', { holding: 'true' })]);
    if (!a.error && a.data) {
      this.uid ||= String(a.data.user ?? '');
      this.state.value = num(a.data.total) + num(a.data.unrealised_pnl);
      this.state.marginUsed = num(a.data.position_margin) + num(a.data.order_margin);
      this.available = num(a.data.available);
      this.state.withdrawable = this.available;
    }
    if (!p.error && Array.isArray(p.data)) this.readPositions(p.data);
    this.sizes();
    this.changed();
  }

  private readPositions(list: any[]) {
    const out: Position[] = [];
    for (const p of list) {
      const m = this.hub.byContract.get(p.contract);
      if (!m || !num(p.size)) continue;
      const size = num(p.size) * m.q;
      const margin = num(p.margin);
      const cross = num(p.leverage) === 0;
      const leverage = cross ? num(p.cross_leverage_limit) : num(p.leverage);
      out.push({
        coin: m.coin,
        size,
        entry: num(p.entry_price),
        value: Math.abs(num(p.value)) || Math.abs(size) * num(p.mark_price),
        pnl: num(p.unrealised_pnl),
        roe: margin > 0 ? num(p.unrealised_pnl) / margin : 0,
        liquidation: num(p.liq_price) > 0 ? num(p.liq_price) : null,
        leverage,
        cross,
        margin,
        funding: num(p.pnl_fund),
      });
      const prev = this.state.assetData[m.coin];
      this.state.assetData[m.coin] = { leverage: leverage || (prev?.leverage ?? 0), cross, maxBuy: prev?.maxBuy ?? 0, maxSell: prev?.maxSell ?? 0 };
    }
    this.state.positions = out;
    this.state.notional = out.reduce((s, p) => s + p.value, 0);
  }

  private onMessage(m: any) {
    if (!m) return;
    const rid = m.request_id ?? m.data?.result?.req_id;
    if (rid !== undefined && this.waiting.has(String(rid))) {
      // Gate answers an order twice: that it took the request (`ack`), then how it went.
      if (m.ack === true) return;
      const w = this.waiting.get(String(rid))!;
      this.waiting.delete(String(rid));
      return w(m);
    }
    if (m.event !== 'update' || !m.result) return;
    const list = Array.isArray(m.result) ? m.result : [m.result];
    if (m.channel === 'futures.orders') this.readOrders(list, false);
    else if (m.channel === 'futures.usertrades') this.readFills(list);
    else if (m.channel === 'futures.autoorders') void this.rest('GET', '/price_orders', { status: 'open', limit: 100 }).then((r) => !r.error && this.readTriggers(r.data ?? [], true));
    // Positions and balance pushes carry what changed, not all of it: the account is read afresh.
    if (m.channel === 'futures.positions' || m.channel === 'futures.balances' || m.channel === 'futures.usertrades') this.refresh();
  }

  private readOrder(o: any): PastOrder | null {
    const m = this.hub.byContract.get(o.contract);
    if (!m) return null;
    const size = num(o.size);
    const price = num(o.price);
    return {
      coin: m.coin,
      oid: this.idOf(String(o.id_string ?? o.id)),
      cloid: o.text ? String(o.text) : null,
      buy: size > 0,
      price: price || num(o.fill_price),
      size: Math.abs(num(o.left)) * m.q,
      origSize: Math.abs(size) * m.q,
      kind: price === 0 ? 'Market' : 'Limit',
      trigger: null,
      triggerCondition: '',
      reduceOnly: !!(o.is_reduce_only ?? o.reduce_only) || !!(o.is_close ?? o.close),
      positionTpsl: false,
      tif: TIF_OUT[o.tif] ?? null,
      // Whole ms: `| 0` would cut them to 32 bits, a time in 1969.
      time: Math.trunc(num(o.create_time_ms) || num(o.create_time) * 1000),
      status: o.status === 'finished' ? String(o.finish_as ?? 'finished') : String(o.status ?? ''),
      statusTime: Math.trunc(num(o.finish_time_ms) || num(o.update_time) * 1000 || num(o.finish_time) * 1000 || num(o.create_time) * 1000),
    };
  }

  private readOrders(list: any[], snapshot: boolean) {
    if (snapshot) this.open.clear();
    for (const o of list) {
      const r = this.readOrder(o);
      if (!r) continue;
      const id = String(o.id_string ?? o.id);
      if (o.status === 'open') {
        const { status: _s, statusTime: _t, ...open } = r;
        this.open.set(id, open);
        continue;
      }
      this.open.delete(id);
      this.closed = [r, ...this.closed.filter((c) => c.oid !== r.oid)].slice(0, 100);
      const why = WHY[String(o.finish_as)];
      if (!snapshot && why && num(o.left) !== 0 && !(o.finish_as === 'ioc' && num(o.price) === 0) && !this.kids.has(r.cloid ?? '')) this.hub.env.activity(this.ref.id, `${r.buy ? 'Buy' : 'Sell'} ${r.origSize} ${r.coin}${r.price ? ` @ ${r.price}` : ''}`)('refused', `Gate cancelled it: ${why}`, true);
    }
    this.listOrders();
  }

  /** Price-triggered orders: a position's TP / SL, a part of it, or a stop to open or add. */
  private readTriggers(list: any[], snapshot: boolean) {
    if (snapshot) this.triggers.clear();
    for (const t of list) if (t.status === 'open') this.triggers.set(String(t.id), t);
    this.listOrders();
  }

  private triggerOrder(id: string, t: any): OpenOrder | null {
    const m = this.hub.byContract.get(t.initial?.contract);
    if (!m) return null;
    const pos = this.state.positions.find((p) => p.coin === m.coin);
    const whole = !!t.initial.close || /^close-/.test(String(t.order_type ?? ''));
    const size = num(t.initial.size);
    // A whole position's close carries no size: it sells a long, buys a short.
    const buy = size !== 0 ? size > 0 : /short/.test(String(t.order_type ?? '')) || (pos ? pos.size < 0 : false);
    const reduce = whole || !!t.initial.reduce_only;
    const trigger = num(t.trigger?.price);
    // Up through the price (rule 1) closes a long at a profit; down through it (rule 2) at a loss.
    const tp = reduce && (buy ? Number(t.trigger?.rule) === 2 : Number(t.trigger?.rule) === 1);
    const limit = num(t.initial.price) > 0;
    const coins = size !== 0 ? Math.abs(size) * m.q : Math.abs(pos?.size ?? 0);
    const oid = this.idOf(`p${id}`);
    this.orderIds.set(oid, `p${id}`);
    return {
      coin: m.coin,
      oid,
      cloid: t.initial.text ? String(t.initial.text) : null,
      buy,
      price: num(t.initial.price),
      size: coins,
      origSize: coins,
      kind: tp ? (limit ? 'Take Profit Limit' : 'Take Profit Market') : limit ? 'Stop Limit' : 'Stop Market',
      trigger: trigger || null,
      triggerCondition: trigger ? `${Number(t.trigger?.rule) === 1 ? '≥' : '≤'} ${trigger}` : '',
      reduceOnly: reduce,
      positionTpsl: whole,
      tif: null,
      time: num(t.create_time) * 1000,
    };
  }

  private listOrders() {
    const triggers = [...this.triggers.entries()].flatMap(([id, t]) => this.triggerOrder(id, t) ?? []);
    this.state.orders = [...this.open.values(), ...triggers];
    this.changed();
  }

  private readFills(list: any[]) {
    const known = new Set(this.state.fills.map((f) => f.tid));
    const fresh: Fill[] = [];
    for (const f of list) {
      const m = this.hub.byContract.get(f.contract);
      const tid = this.idOf(`x${f.id}`);
      if (!m || known.has(tid)) continue;
      const size = num(f.size);
      const buy = size > 0;
      const closing = num(f.close_size) !== 0;
      fresh.push({
        coin: m.coin,
        price: num(f.price),
        size: Math.abs(size) * m.q,
        buy,
        time: Math.trunc(num(f.create_time_ms) || num(f.create_time) * 1000),
        dir: `${closing ? 'Close' : 'Open'} ${closing === buy ? 'Short' : 'Long'}`,
        pnl: 0,
        fee: Math.abs(num(f.fee)),
        oid: this.idOf(String(f.order_id)),
        tid,
        xid: String(f.id),
        crossed: f.role === 'taker',
        ...(f.text ? { cloid: String(f.text) } : {}),
      });
    }
    if (!fresh.length) return;
    this.state.fills = [...fresh, ...this.state.fills].sort((a, b) => b.time - a.time).slice(0, 2000);
    this.changed();
  }

  priced() {
    const sized = this.sizes();
    if (this.repriced() || sized) this.changed();
  }

  /** Each position at the price now: Gate sends a position only when it changes, not as the price moves. */
  private repriced(): boolean {
    let any = false;
    const list = this.state.positions.map((p) => {
      const next = reprice(p, midOf(this.hub.books[p.coin]));
      return next ? ((any = true), next) : p;
    });
    if (any) {
      this.state.positions = list;
      this.state.notional = list.reduce((s, p) => s + p.value, 0);
    }
    return any;
  }

  private sizes(): boolean {
    let any = false;
    for (const [coin, b] of Object.entries(this.hub.books)) {
      const mid = b.bid > 0 && b.ask > 0 ? (b.bid + b.ask) / 2 : b.bid || b.ask;
      const m = this.hub.byCoin.get(coin);
      if (!(mid > 0) || !m) continue;
      const prev = this.state.assetData[coin];
      const lev = prev?.leverage || Math.min(10, m.maxLeverage);
      const max = (this.available * lev) / mid;
      if (prev && Math.abs(prev.maxBuy - max) < max * 1e-4) continue;
      this.state.assetData[coin] = { leverage: lev, cross: prev?.cross ?? true, maxBuy: max, maxSell: max };
      any = true;
    }
    return any;
  }

  // ---- orders: the socket first, REST if it is not there within 100 ms ----

  /** Coins to signed whole contracts: rounded down, never more than asked. */
  private contracts = (m: Market, coins: number, buy: boolean) => Math.floor(coins / m.q + 1e-9) * (buy ? 1 : -1);
  private px = (m: Market, price: number) => (Math.round(price / m.tick) * m.tick).toFixed(m.pxDecimals);

  /**
   * One request of Gate's WebSocket API, or the same over REST when the
   * socket is not logged in within 100 ms. Never both: a request sent on the
   * socket is not sent again.
   */
  private async request(channel: string, param: Record<string, unknown>, what: string, quiet = false): Promise<string | null> {
    if (this.ref.mode !== 'trade') return 'Watching only: this account has no API key';
    if (this.stopped) this.subscribe();
    const note = quiet ? () => {} : this.hub.env.activity(this.ref.id, what);
    note('sent', '');
    const up = await Promise.race([this.ready.then(() => true), new Promise<boolean>((r) => setTimeout(() => r(false), SOCKET_WAIT_MS))]);
    const error = up && this.ws?.readyState === WebSocket.OPEN ? await this.overSocket(channel, param) : await this.overRest(channel, param);
    note(error ? 'refused' : 'ok', error ?? 'accepted');
    return error;
  }

  private async overSocket(channel: string, param: Record<string, unknown>): Promise<string | null> {
    let c: Creds;
    try {
      c = await this.creds();
    } catch (e) {
      return e instanceof Error ? e.message : String(e);
    }
    const id = `r${++this.seq}`;
    const time = now();
    const reply = new Promise<any>((resolve) => {
      this.waiting.set(id, resolve);
      setTimeout(() => this.waiting.delete(id) && resolve({ header: { status: 'timeout' }, data: { errs: { message: 'Gate did not answer in 10 s: check the order before sending it again' } } }), 10_000);
    });
    const payload = { req_id: id, timestamp: String(time), api_key: c.k, signature: await hmac512hex(c.s, apiSignText(channel, param, time)), req_param: param, ...(channel === 'futures.order_place' ? { req_header: { 'X-Gate-Channel-Id': BROKER.gate } } : {}) };
    this.ws!.send(JSON.stringify({ time, channel, event: 'api', payload }));
    const m = await reply;
    if (String(m.header?.status) === '200') return null;
    return refusal(m.data?.errs?.label, m.data?.errs?.message);
  }

  private async overRest(channel: string, param: Record<string, unknown>): Promise<string | null> {
    const { order_id, ...rest } = param as { order_id?: string } & Record<string, unknown>;
    if (channel === 'futures.order_place') return (await this.rest('POST', '/orders', {}, param)).error;
    if (channel === 'futures.order_cancel') return (await this.rest('DELETE', `/orders/${order_id}`)).error;
    if (channel === 'futures.order_amend') return (await this.rest('PUT', `/orders/${order_id}`, {}, rest)).error;
    return `No REST route for ${channel}`;
  }

  async place(req: OrderRequest): Promise<string | null> {
    const m = this.hub.byCoin.get(req.coin);
    if (!m) return `${req.coin} is not traded on Gate`;
    const g = req.guards;
    const book = await this.hub.best(req.coin).catch(() => this.hub.books[req.coin]);
    const size = this.contracts(m, req.size, req.buy);
    if (Math.abs(size) < m.minContracts) return `Below ${m.coin}'s smallest size on Gate, ${m.minContracts * m.q}`;
    const coins = Math.abs(size) * m.q;
    if (req.kind === 'stop' || req.kind === 'stopLimit') return this.stop(m, req, size, book);
    const ref = req.kind === 'market' ? (req.buy ? (book?.ask ?? 0) : (book?.bid ?? 0)) : (req.price ?? 0);
    const no = guard(m, book, req.buy, coins, ref, g, !!req.reduceOnly);
    if (no) return no;
    if ((req.tp || req.sl) && req.kind !== 'market') return 'Gate keeps a TP / SL on the position: place it from the position once the entry fills';
    const order = {
      contract: m.contract,
      size,
      price: req.kind === 'market' ? '0' : this.px(m, req.price ?? 0),
      tif: req.kind === 'market' ? 'ioc' : (TIF_IN[req.tif ?? 'Gtc'] ?? 'gtc'),
      text: textId(),
      ...(req.reduceOnly ? { reduce_only: true } : {}),
      ...(req.kind === 'market' ? { market_order_slip_ratio: String(Math.min(0.05, Math.max(0.001, g.slippage))) } : {}),
    };
    const what = `${req.buy ? 'Buy' : 'Sell'} ${coins} ${req.coin} ${req.kind === 'market' ? 'at market' : `@ ${req.price}`}`;
    const no2 = await this.request('futures.order_place', order, what);
    if (no2 || !(req.tp || req.sl)) return no2;
    // A market entry's TP / SL: on the position it made, once Gate shows it.
    await this.readAccount();
    return this.exits(req.coin, req.tp ?? null, req.sl ?? null);
  }

  /** A stop to open or add (or a reduce-only one): Gate's price-triggered order, through REST. */
  private async stop(m: Market, req: OrderRequest, size: number, book: { bid: number; ask: number } | undefined): Promise<string | null> {
    const trigger = req.trigger ?? 0;
    if (!(trigger > 0)) return 'A stop needs its trigger price';
    const limit = req.kind === 'stopLimit';
    // A buy stop waits for the price to rise to it, a sell stop for it to fall; a stop on the other side is a take profit.
    const rule = (tpslOf(req.buy, trigger, book) === 'tp') === req.buy ? 2 : 1;
    const body = {
      initial: { contract: m.contract, size, price: limit ? this.px(m, req.price ?? 0) : '0', tif: limit ? 'gtc' : 'ioc', text: textId(), ...(req.reduceOnly ? { reduce_only: true } : {}) },
      trigger: { strategy_type: 0, price_type: 0, price: this.px(m, trigger), rule },
    };
    const r = await this.rested(`${req.buy ? 'Buy' : 'Sell'} ${Math.abs(size) * m.q} ${m.coin} stop @ ${trigger}`, 'POST', '/price_orders', {}, body);
    void this.snapshot();
    return r.error;
  }

  async cancel(orders: { coin: string; oid: number }[]): Promise<string | null> {
    let first: string | null = null;
    for (const o of orders) {
      const id = this.orderIds.get(o.oid);
      if (!id) continue;
      first ??= id.startsWith('p') ? (await this.rested(`Cancel ${o.coin} trigger order`, 'DELETE', `/price_orders/${id.slice(1)}`)).error : await this.request('futures.order_cancel', { order_id: id }, `Cancel ${o.coin} order`);
    }
    if (orders.some((o) => this.orderIds.get(o.oid)?.startsWith('p'))) void this.snapshot();
    return first;
  }

  async move(o: OpenOrder, price: number): Promise<string | null> {
    const m = this.hub.byCoin.get(o.coin);
    const id = this.orderIds.get(o.oid);
    if (!m || !id) return `No such ${o.coin} order`;
    if (!id.startsWith('p')) return this.request('futures.order_amend', { order_id: id, price: this.px(m, price) }, `Move ${o.coin} ${o.buy ? 'buy' : 'sell'} to ${price}`);
    // A trigger order is moved by placing it again at the new price, then cancelling the old: never a moment without one.
    const t = this.triggers.get(id.slice(1));
    if (!t) return `No such ${o.coin} order`;
    // A stop-limit's limit moves with its trigger, the gap kept, as in Training: the trigger alone left a buy's limit
    // under where it now sets off, resting off the book once it fired. A market one (limit 0) stays at 0.
    const limit = Number(t.initial.price);
    const initial = limit > 0 && o.trigger !== null ? { ...t.initial, price: this.px(m, limit + (price - o.trigger)) } : t.initial;
    const body = { initial: { ...initial, text: textId() }, trigger: { ...t.trigger, price: this.px(m, price) }, ...(t.order_type ? { order_type: t.order_type } : {}) };
    for (const k of ['id', 'user', 'create_time', 'finish_time', 'trade_id', 'status', 'finish_as', 'reason', 'is_stop_order', 'stop_trigger', 'me_order_id']) delete (body.initial as Record<string, unknown>)[k];
    const placed = await this.rested(`Move ${o.coin} ${o.kind} to ${price}`, 'POST', '/price_orders', {}, body);
    if (placed.error) return placed.error;
    const gone = await this.rest('DELETE', `/price_orders/${id.slice(1)}`);
    void this.snapshot();
    return gone.error ? `Placed at ${price}, but the old one stays: ${gone.error}` : null;
  }

  async leverage(coin: string, lev: number, cross: boolean): Promise<string | null> {
    const m = this.hub.byCoin.get(coin);
    if (!m) return `${coin} is not traded on Gate`;
    const l = Math.min(Math.max(1, Math.round(lev)), m.maxLeverage);
    // Cross is leverage 0 with a limit; isolated, the leverage itself.
    const r = await this.rested(`${coin} ${cross ? 'cross' : 'isolated'} ${l}×`, 'POST', `/positions/${m.contract}/leverage`, cross ? { leverage: '0', cross_leverage_limit: String(l) } : { leverage: String(l) });
    if (!r.error) {
      const prev = this.state.assetData[coin];
      this.state.assetData[coin] = { leverage: l, cross, maxBuy: prev?.maxBuy ?? 0, maxSell: prev?.maxSell ?? 0 };
      this.sizes();
      this.changed();
      this.refresh();
    }
    return r.error;
  }

  /**
   * The position's TP or SL (or both): for all of it, replacing the one there;
   * or, with a `share`, a part of it beside the others.
   */
  async exits(coin: string, tp: number | null, sl: number | null, share = 1): Promise<string | null> {
    const m = this.hub.byCoin.get(coin);
    const p = this.state.positions.find((x) => x.coin === coin && x.size !== 0);
    if (!m || !p) return `No ${coin} position`;
    const long = p.size > 0;
    // Take profit: through the price the way the position gains; stop: the way it loses.
    const rule = (isTp: boolean) => (isTp === long ? 1 : 2);
    const place = (isTp: boolean, at: number, contracts: number | null) =>
      this.rested(`${coin} ${isTp ? 'TP' : 'SL'}${contracts ? ` ${Math.round(share * 100)}%` : ''} at ${at}`, 'POST', '/price_orders', {}, {
        initial: contracts ? { contract: m.contract, size: long ? -contracts : contracts, price: '0', tif: 'ioc', reduce_only: true, text: textId() } : { contract: m.contract, size: 0, price: '0', tif: 'ioc', close: true, reduce_only: true, text: textId() },
        trigger: { strategy_type: 0, price_type: 1, price: this.px(m, at), rule: rule(isTp) },
        order_type: `${contracts ? 'plan-close' : 'close'}-${long ? 'long' : 'short'}-position`,
      });
    let first: string | null = null;
    if (share < 1) {
      const at = tp ?? sl;
      if (at === null) return null;
      const isTp = tp !== null;
      const taken = this.state.orders.filter((o) => o.coin === coin && o.trigger !== null && isPartial(o, p.size) && isTp === /take profit/i.test(o.kind)).reduce((n, o) => n + o.size, 0);
      const size = partialSize(p.size, share, taken, (x) => Math.floor(x / m.q + 1e-9) * m.q);
      if (!(size > 0)) return isTp ? 'Partial take profits already cover the whole position' : 'Partial stops already cover the whole position';
      first = (await place(isTp, at, Math.round(size / m.q))).error;
    } else {
      // The whole position's replaces the one there: the new placed first, the old cancelled after.
      for (const [isTp, at] of [[true, tp], [false, sl]] as [boolean, number | null][]) {
        if (at === null) continue;
        const old = this.state.orders.filter((o) => o.coin === coin && o.positionTpsl && isTp === /take profit/i.test(o.kind));
        const r = await place(isTp, at, null);
        first ??= r.error;
        if (r.error) continue;
        for (const o of old) await this.rest('DELETE', `/price_orders/${this.orderIds.get(o.oid)!.slice(1)}`);
      }
    }
    void this.snapshot();
    return first;
  }

  async flatten(coin: string | null, g: Guards): Promise<string | null> {
    const errors: string[] = [];
    const off = (list: OpenOrder[]) =>
      pooled(list, FLATTEN_AT_ONCE, async (o) => {
        const no = await this.cancel([o]);
        if (no && !/no such order/i.test(no)) errors.push(no);
      });
    // The kill switch takes the entries off first, as Training and Hyperliquid do: one resting while the positions
    // closed could fill and open one again. Each step a few at a time: one after another, many orders took seconds;
    // all at once, Gate takes a request per order, and hundreds would run into its rate limit.
    if (coin === null) await off(this.state.orders.filter((x) => !x.reduceOnly));
    await pooled(this.state.positions.filter((x) => x.size !== 0 && (coin === null || x.coin === coin)), FLATTEN_AT_ONCE, async (p) => {
      const no = await this.place({ coin: p.coin, buy: p.size < 0, size: Math.abs(p.size), kind: 'market', reduceOnly: true, guards: { ...g, maxUsd: 0, slippage: Math.max(g.slippage, 0.02) } });
      if (no) errors.push(`${p.coin}: ${no}`);
    });
    // Then the exits, once the closes are through: the rest of the orders, or one coin's reduce-only ones and TP / SL.
    await off(this.state.orders.filter((x) => (coin === null ? x.reduceOnly : x.coin === coin && x.reduceOnly)));
    return errors.length ? errors.join('; ') : null;
  }

  async history(): Promise<PastOrder[]> {
    const past = new Map<number, PastOrder>(this.closed.map((o) => [o.oid, o]));
    const r = await this.rest('GET', '/orders', { status: 'finished', limit: 100 });
    for (const o of (r.data ?? []) as any[]) {
      const x = this.readOrder(o);
      if (x) past.set(x.oid, x);
    }
    return [...past.values()].sort((a, b) => b.statusTime - a.statusTime);
  }

  async fundingHistory(since: number): Promise<FundingPay[]> {
    if (this.ref.mode !== 'trade') return [];
    // The account book's funding entries, newest first, a thousand at most.
    const r = await this.rest('GET', '/account_book', { type: 'fund', limit: 1000, from: Math.floor(since / 1000) });
    return ((r.data ?? []) as any[]).map((f) => readFunding(f, (c) => this.hub.byContract.get(c)?.coin)).filter((f): f is FundingPay => !!f).sort((a, b) => b.time - a.time);
  }

  // ---- an algo's own orders, by their text ----

  tick(coin: string): number {
    return this.hub.byCoin.get(coin)?.tick ?? 0;
  }

  childId(): string {
    return textId();
  }

  async childPlace(children: Child[], what: string | null): Promise<string | null> {
    if (children.some((c) => !this.hub.byCoin.has(c.coin))) return 'Not traded on Gate';
    for (const c of children) this.kids.add(c.id);
    // Gate takes a hundred a second: the lot at once.
    const results = await Promise.all(
      children.map((c) => {
        const m = this.hub.byCoin.get(c.coin)!;
        return this.request('futures.order_place', { contract: m.contract, size: this.contracts(m, c.size, c.buy), price: this.px(m, c.price), tif: TIF_IN[c.tif] ?? 'gtc', text: c.id, ...(c.reduceOnly ? { reduce_only: true } : {}) }, what ?? '', what === null);
      }),
    );
    return results.find((r) => r !== null) ?? null;
  }

  private idByText(text: string): string | null {
    for (const [id, o] of this.open) if (o.cloid === text) return id;
    return null;
  }

  async childMove(c: Child, what: string | null): Promise<string | null> {
    const m = this.hub.byCoin.get(c.coin);
    const id = this.idByText(c.id);
    if (!m) return 'Not traded on Gate';
    if (!id) return 'That order is no longer open';
    return this.request('futures.order_amend', { order_id: id, price: this.px(m, c.price), size: this.contracts(m, c.size, c.buy) }, what ?? '', what === null);
  }

  async childCancel(children: Child[], what: string | null): Promise<string | null> {
    let first: string | null = null;
    for (const c of children) {
      const id = this.idByText(c.id);
      if (id) first ??= await this.request('futures.order_cancel', { order_id: id }, what ?? '', what === null);
    }
    return first;
  }

  childState(c: Child): { open: boolean; remaining: number; filled: number; avg: number; known: boolean } {
    const open = this.state.orders.find((o) => o.cloid === c.id);
    const fills = this.state.fills.filter((f) => f.cloid === c.id);
    const filled = fills.reduce((s, f) => s + f.size, 0);
    const avg = filled > 0 ? fills.reduce((s, f) => s + f.size * f.price, 0) / filled : 0;
    if (open) return { open: true, remaining: open.size, filled: Math.max(filled, open.origSize - open.size), avg, known: true };
    return { open: false, remaining: 0, filled, avg, known: fills.length > 0 || this.closed.some((o) => o.cloid === c.id) };
  }
}

/**
 * A key made on Gate's API page, pasted: kept once Gate takes a login signed
 * with it and shows its futures account. `keep` is the worker's.
 */
export async function gateImport(network: Network, label: string, apiKey: string, secret: string, keep: (ref: Omit<AccountRef, 'id' | 'created'>, secret?: Uint8Array) => Promise<string | null>): Promise<string | null> {
  const c: Creds = { k: apiKey.trim(), s: secret.trim() };
  if (!c.k || !c.s) return 'The API key and its secret are both needed';
  try {
    (await login(GATE[network].ws, c)).ws.close();
  } catch (e) {
    return e instanceof Error ? e.message : String(e);
  }
  const bytes = new TextEncoder().encode(JSON.stringify(c));
  try {
    return await keep({ venue: 'gate', network, owner: c.k, label, mode: 'trade', agent: c.k, validUntil: 0 }, bytes);
  } finally {
    bytes.fill(0);
  }
}

/** One funding entry of the account book: seconds, and the change to the balance (paid below zero). Gate gives no rate there. */
export function readFunding(f: any, coinOf: (contract: string) => string | undefined): FundingPay | null {
  const coin = coinOf(f.contract);
  if (!coin) return null;
  return { coin, time: Math.trunc(num(f.time) * 1000), amount: num(f.change), rate: NaN, size: 0 };
}
