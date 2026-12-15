/**
 * Bitget in the trade worker: USDT perpetuals on its unified trading account
 * (UTA, API v3), on the real exchange or its demo. One hub a network: the
 * markets (read over public REST, which browsers may call), one public socket
 * for best bids and asks and the books a DOM draws. Each account has a
 * private socket of its own, logged in with an HMAC of its API secret:
 * orders, cancels and changes go over it, and its balance, positions,
 * orders, fills and TP / SL come back on it.
 *
 * Bitget refuses signed REST calls from a browser (no CORS for its private
 * routes), so what exists only there — leverage, a position's TP / SL, stop
 * orders, the orders open before this page — waits for `rest` to have a way
 * there; each says so instead of failing quietly.
 *
 * Every order carries tradoor's broker code (`apiCode`), see `../broker.ts`.
 */
import { BROKER } from '../broker';
import type { AccountRef, Fill, Guards, Link, MarketInfo, Network, OpenOrder, OrderRequest, PastOrder, Position } from '../protocol';
import { emptyState, Follows, guard, num, throttle, TF_MS, type Candle, type Child, type Conn, type Env, type Hub } from './common';

export const BITGET: Record<Network, { ws: string; app: string }> = {
  mainnet: { ws: 'wss://ws.bitget.com/v3/ws', app: 'https://www.bitget.com' },
  testnet: { ws: 'wss://wspap.bitget.com/v3/ws', app: 'https://www.bitget.com' },
};
const REST = 'https://api.bitget.com';
const CATEGORY = 'USDT-FUTURES';
const WS_CATEGORY = 'usdt-futures';

/** What only Bitget's REST API does, which a browser cannot reach. */
const REST_ONLY = (what: string) => `Bitget takes ${what} over its REST API only, which tradoor cannot reach from the browser yet: set it on Bitget for now`;

interface Market extends MarketInfo {
  symbol: string;
  tick: number;
  step: number;
  minQty: number;
}

/** An account's key as kept: the API key, its secret and passphrase, one JSON. */
interface Creds {
  k: string;
  s: string;
  p: string;
}

const enc = new TextEncoder();

export async function sign(secret: string, text: string): Promise<string> {
  const key = await crypto.subtle.importKey('raw', enc.encode(secret), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  const sig = new Uint8Array(await crypto.subtle.sign('HMAC', key, enc.encode(text)));
  let s = '';
  for (const b of sig) s += String.fromCharCode(b);
  return btoa(s);
}

/** The docs give the login's time in ms and show it in seconds: the one that worked, kept. */
let loginUnit: 'ms' | 's' = 'ms';

/** A private socket, logged in: resolves once Bitget says so, rejects with its words. */
function login(url: string, c: Creds): Promise<WebSocket> {
  const attempt = (unit: 'ms' | 's') =>
    new Promise<WebSocket>((resolve, reject) => {
      const ws = new WebSocket(url);
      const timer = setTimeout(() => (ws.close(), reject(new Error('Bitget did not answer the login'))), 10_000);
      ws.onopen = async () => {
        const ts = String(unit === 'ms' ? Date.now() : Math.floor(Date.now() / 1000));
        ws.send(JSON.stringify({ op: 'login', args: [{ apiKey: c.k, passphrase: c.p, timestamp: ts, sign: await sign(c.s, `${ts}GET/user/verify`) }] }));
      };
      ws.onmessage = (e) => {
        const m = parse(e.data);
        if (m?.event === 'login' && String(m.code) === '0') {
          clearTimeout(timer);
          loginUnit = unit;
          ws.onmessage = null;
          resolve(ws);
        } else if (m?.event === 'error') {
          clearTimeout(timer);
          ws.close();
          reject(Object.assign(new Error(loginWords(m)), { code: String(m.code) }));
        }
      };
      ws.onerror = () => (clearTimeout(timer), reject(new Error('Bitget could not be reached')));
    });
  return attempt(loginUnit).catch((e: Error & { code?: string }) => {
    // A key Bitget does not know is not a matter of the clock: only another refusal tries the other unit.
    if (e.code === undefined || e.code === '30011') throw e;
    return attempt(loginUnit === 'ms' ? 's' : 'ms');
  });
}

const parse = (d: unknown): any => {
  if (typeof d !== 'string' || d === 'pong') return null;
  try {
    return JSON.parse(d);
  } catch {
    return null;
  }
};

const loginWords = (m: any) => (String(m.code) === '30011' ? 'Bitget does not know this API key (a demo key works on Demo only, a real one on the real exchange)' : String(m.code) === '30012' || /passphrase/i.test(m.msg) ? 'Wrong passphrase for this API key' : String(m.code) === '30013' || /sign/i.test(m.msg) ? 'Wrong secret for this API key' : `Bitget refused the login: ${m.msg ?? m.code}`);

/** Bitget's refusals in words, where its own are terse. */
const WORDS: Record<string, string> = {
  '12001': 'Not enough balance for it',
  '40762': 'Larger than the balance allows',
  '45110': "Under Bitget's smallest order for this market",
  '43027': "Under Bitget's smallest order for this market",
  '40774': 'The account is in hedge mode and the order is not, or the other way round: switch it on Bitget',
  '25232': 'Reduce only, and there is no position for it to reduce',
  '25212': 'That order id is in use',
  '22046': "Past Bitget's lowest price for now",
  '22047': "Past Bitget's highest price for now",
  '40815': 'A buy above the best bid is refused here',
  '40816': 'A sell under the best ask is refused here',
  '45118': 'Too many open orders on this market',
  '25204': 'Bitget has no such order',
  '30004': 'Not logged in yet: try again',
};
const refusal = (code: unknown, msg: unknown) => WORDS[String(code)] ?? (msg ? `${msg} (${code})` : `Refused (${code})`);

export class BitgetHub implements Hub {
  markets = new Map<string, MarketInfo>();
  byCoin = new Map<string, Market>();
  bySymbol = new Map<string, Market>();
  books: Record<string, { bid: number; ask: number }> = {};
  link: Link = 'closed';
  private ws: WebSocket | null = null;
  private retry = 0;
  private ping = 0;
  private pingAt = 0;
  private conns = new Map<string, BitgetConn>();
  private followed = new Set<string>();
  private ladders = new Set<string>();
  private sides = new Map<string, { bids: Map<number, number>; asks: Map<number, number> }>();
  private depthOut = new Map<string, () => void>();
  private closed = false;
  private sayBooks = throttle(80, () => this.env.say({ t: 'books', venue: 'bitget', network: this.network, books: this.books }));

  constructor(
    readonly network: Network,
    readonly env: Env,
  ) {}

  get api() {
    return BITGET[this.network];
  }

  /** Public REST: plain GETs, which Bitget lets a browser make. */
  async get(path: string): Promise<any> {
    const res = await fetch(`${REST}${path}`);
    const body = await res.json().catch(() => ({ code: res.status, msg: `Bitget answered ${res.status}` }));
    if (body.code !== '00000') throw new Error(body.msg ?? `Bitget answered ${body.code}`);
    return body.data;
  }

  async start() {
    // The demo trades the real exchange's symbols, so one list does for both.
    const list = (await this.get(`/api/v3/market/instruments?category=${CATEGORY}`)) as any[];
    for (const i of list) {
      if (i.status !== 'online' || i.quoteCoin !== 'USDT' || i.type !== 'perpetual') continue;
      const coin = String(i.symbol).replace(/USDT$/, '');
      const pxDecimals = num(i.pricePrecision);
      const m: Market = {
        coin,
        symbol: i.symbol,
        szDecimals: num(i.quantityPrecision),
        pxDecimals,
        maxLeverage: num(i.maxLeverage) || 1,
        minUsd: num(i.minOrderAmount) || 5,
        tick: num(i.priceMultiplier) || 10 ** -pxDecimals,
        step: num(i.quantityMultiplier) || 10 ** -num(i.quantityPrecision),
        minQty: num(i.minOrderQty),
      };
      this.byCoin.set(coin, m);
      this.bySymbol.set(m.symbol, m);
      this.markets.set(coin, m);
    }
    this.env.say({ t: 'markets', venue: 'bitget', network: this.network, markets: [...this.byCoin.values()].map(({ coin, szDecimals, pxDecimals, maxLeverage, minUsd }) => ({ coin, szDecimals, pxDecimals, maxLeverage, minUsd })) });
    this.connect();
  }

  add(conn: Conn) {
    const c = conn as unknown as BitgetConn;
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
    this.env.say({ t: 'link', venue: 'bitget', network: this.network, link: l });
  }

  private send(msg: object) {
    if (this.open()) this.ws!.send(JSON.stringify(msg));
  }

  private topics = (coins: Iterable<string>, topic: string) => [...coins].flatMap((c) => (this.byCoin.has(c) ? [{ instType: WS_CATEGORY, topic, symbol: this.byCoin.get(c)!.symbol }] : []));

  /** Subscribes or not, fifty to a message: Bitget counts messages, fifty in five seconds. */
  private ask(op: 'subscribe' | 'unsubscribe', args: object[]) {
    for (let i = 0; i < args.length; i += 50) this.send({ op, args: args.slice(i, i + 50) });
  }

  private connect() {
    if (this.closed) return;
    this.setLink('connecting');
    const sock = new WebSocket(`${this.api.ws}/public`);
    this.ws = sock;
    sock.onopen = () => {
      if (this.ws !== sock) return;
      this.retry = 0;
      this.setLink('open');
      this.ask('subscribe', [...this.topics(this.followed, 'ticker'), ...this.topics(this.ladders, 'books50')]);
      clearInterval(this.ping);
      // A ping every five seconds keeps the socket (Bitget drops it after two minutes without) and times the line.
      const ping = () => this.open() && ((this.pingAt = performance.now()), sock.send('ping'));
      ping();
      this.ping = setInterval(ping, 5_000) as unknown as number;
    };
    sock.onmessage = (e) => {
      if (this.ws !== sock) return;
      if (e.data === 'pong') {
        if (this.pingAt) this.env.say({ t: 'rtt', venue: 'bitget', network: this.network, ms: Math.round(performance.now() - this.pingAt) });
        this.pingAt = 0;
        return;
      }
      this.onMessage(parse(e.data));
    };
    sock.onclose = () => {
      if (this.ws !== sock) return;
      this.ws = null;
      this.setLink('closed');
      setTimeout(() => this.connect(), [1000, 2000, 5000, 10_000][Math.min(this.retry++, 3)]);
    };
  }

  private onMessage(m: any) {
    if (!m?.arg || !Array.isArray(m.data)) return;
    const market = this.bySymbol.get(m.arg.symbol);
    if (!market) return;
    if (m.arg.topic === 'ticker') {
      const t = m.data[0];
      if (!t) return;
      this.books[market.coin] = { bid: num(t.bid1Price), ask: num(t.ask1Price) };
      for (const c of this.conns.values()) c.priced();
      this.sayBooks();
    } else if (m.arg.topic === 'books50') this.readBook(market.coin, m.data[0], m.action === 'snapshot');
  }

  /** The book as a snapshot, then changes: a size of 0 takes a level away. */
  private readBook(coin: string, ob: any, snapshot: boolean) {
    if (!ob) return;
    let s = this.sides.get(coin);
    if (!s || snapshot) this.sides.set(coin, (s = { bids: new Map(), asks: new Map() }));
    for (const [key, side] of [['b', s.bids], ['a', s.asks]] as const)
      for (const [p, q] of (ob[key] ?? []) as [string, string][]) {
        if (num(q) > 0) side.set(num(p), num(q));
        else side.delete(num(p));
      }
    let say = this.depthOut.get(coin);
    if (!say) {
      say = throttle(100, () => {
        const cur = this.sides.get(coin);
        if (!cur) return;
        const bids = [...cur.bids].sort((x, y) => y[0] - x[0]).slice(0, 30);
        const asks = [...cur.asks].sort((x, y) => x[0] - y[0]).slice(0, 30);
        this.env.say({ t: 'depth', venue: 'bitget', network: this.network, coin, bids, asks });
      });
      this.depthOut.set(coin, say);
    }
    say();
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
    this.ask('unsubscribe', this.topics([...this.ladders].filter((c) => !nextLadders.has(c)), 'books50'));
    for (const c of this.ladders) if (!nextLadders.has(c)) this.sides.delete(c);
    this.ask('subscribe', this.topics([...nextLadders].filter((c) => !this.ladders.has(c)), 'books50'));
    this.ladders = nextLadders;
    const next = new Set([...coins, ...tickets.map((t) => t.coin)].filter((c) => this.byCoin.has(c)));
    this.ask('unsubscribe', this.topics([...this.followed].filter((c) => !next.has(c)), 'ticker'));
    this.ask('subscribe', this.topics([...next].filter((c) => !this.followed.has(c)), 'ticker'));
    this.followed = next;
  }

  async candles(coin: string, tf: string, count: number): Promise<Candle[]> {
    const m = this.byCoin.get(coin);
    if (!m || !TF_MS[tf]) return [];
    const interval = tf.replace(/h$/, 'H').replace(/d$/, 'D');
    const rows = (await this.get(`/api/v3/market/candles?category=${CATEGORY}&symbol=${m.symbol}&interval=${interval}&limit=${Math.min(count, 1000)}`)) as string[][];
    return rows.map((r) => ({ t: num(r[0]), o: num(r[1]), h: num(r[2]), l: num(r[3]), c: num(r[4]), usd: num(r[6]) })).sort((a, b) => a.t - b.t);
  }

  /** The best bid and ask now: the stream's, or asked for when the coin is not followed. */
  async best(coin: string): Promise<{ bid: number; ask: number }> {
    const b = this.books[coin];
    if (b && b.bid > 0 && b.ask > 0) return b;
    const m = this.byCoin.get(coin);
    if (!m) throw new Error(`${coin} is not traded on Bitget`);
    const t = ((await this.get(`/api/v3/market/tickers?category=${CATEGORY}&symbol=${m.symbol}`)) as any[])[0];
    const fresh = { bid: num(t?.bid1Price), ask: num(t?.ask1Price) };
    if (!(fresh.bid > 0 && fresh.ask > 0)) throw new Error(`No price for ${coin}`);
    return fresh;
  }
}

/** A client order id of tradoor's own: Bitget takes up to 32 of [0-9A-Za-z_:#-+]. */
const clientOid = () => `td${Date.now().toString(36)}${crypto.getRandomValues(new Uint32Array(1))[0]!.toString(36)}`;

const TIF_IN: Record<string, string> = { Gtc: 'gtc', Alo: 'post_only', Ioc: 'ioc' };
const TIF_OUT: Record<string, string> = { gtc: 'Gtc', post_only: 'Alo', ioc: 'Ioc', fok: 'Ioc' };
const yes = (v: unknown) => String(v).toLowerCase() === 'yes';

export class BitgetConn implements Conn {
  state = emptyState();
  private ws: WebSocket | null = null;
  private stopped = true;
  private retry = 0;
  private timer = 0;
  private ping = 0;
  /** Requests on the socket waiting for their answer, by id. */
  private waiting = new Map<string, (m: any) => void>();
  private seq = 0;
  /** Waiting for the socket to be logged in. */
  private ready: Promise<void> = new Promise(() => {});
  private readyNow: () => void = () => {};
  /** Bitget's order ids are 19 digits, past what a number holds: each gets a small one of tradoor's. */
  private ids = new Map<string, number>();
  private orderIds = new Map<number, string>();
  private positions = new Map<string, Position & { hedge: boolean }>();
  private open = new Map<string, OpenOrder>();
  private exitsOpen = new Map<string, OpenOrder>();
  /** Orders seen leaving the open list this session, newest first (at most 100). */
  private closed: PastOrder[] = [];
  private hedge = false;
  private available = 0;
  private changed = throttle(50, () => {
    this.state.at = Date.now();
    this.hub.env.say({ t: 'state', account: this.ref.id, state: this.state });
  });

  constructor(
    public ref: AccountRef,
    private hub: BitgetHub,
  ) {
    this.renew();
  }

  private renew() {
    this.ready = new Promise((r) => (this.readyNow = r));
  }

  private idOf(orderId: string): number {
    let n = this.ids.get(orderId);
    if (n === undefined) {
      n = this.ids.size + 1;
      this.ids.set(orderId, n);
      this.orderIds.set(n, orderId);
    }
    return n;
  }

  /** The key for one use: read, parsed, and its bytes wiped. */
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

  subscribe() {
    if (!this.stopped) return;
    this.stopped = false;
    void this.connect();
  }

  unsubscribe() {
    this.stopped = true;
    clearTimeout(this.timer);
    clearInterval(this.ping);
    this.ws?.close();
    this.ws = null;
  }

  private async connect() {
    if (this.stopped) return;
    let sock: WebSocket;
    try {
      sock = await login(`${this.hub.api.ws}/private`, await this.creds());
    } catch (e) {
      // Locked keys or a refusal: tried again, slower each time, until the keys open or the key is fixed.
      const msg = e instanceof Error ? e.message : String(e);
      if (!/locked/.test(msg) && this.retry === 0) this.hub.env.say({ t: 'error', message: `${this.ref.label}: ${msg}` });
      this.timer = setTimeout(() => void this.connect(), [5000, 15_000, 30_000, 60_000][Math.min(this.retry++, 3)]) as unknown as number;
      return;
    }
    if (this.stopped) return sock.close();
    this.ws = sock;
    this.retry = 0;
    sock.send(JSON.stringify({ op: 'subscribe', args: ['account', 'position', 'order', 'fill'].map((topic) => ({ instType: 'UTA', topic })).concat([{ instType: 'UTA', topic: 'strategy-order', symbol: 'default' } as never]) }));
    clearInterval(this.ping);
    this.ping = setInterval(() => sock.readyState === WebSocket.OPEN && sock.send('ping'), 25_000) as unknown as number;
    sock.onmessage = (e) => this.ws === sock && this.onMessage(parse(e.data));
    sock.onclose = () => {
      if (this.ws !== sock) return;
      this.ws = null;
      clearInterval(this.ping);
      this.renew();
      for (const w of this.waiting.values()) w({ event: 'error', code: 'closed', msg: 'The line to Bitget closed: check the order before sending it again' });
      this.waiting.clear();
      this.timer = setTimeout(() => void this.connect(), 1000) as unknown as number;
    };
    this.readyNow();
  }

  private onMessage(m: any) {
    if (!m) return;
    if (m.id !== undefined && this.waiting.has(String(m.id))) {
      const w = this.waiting.get(String(m.id))!;
      this.waiting.delete(String(m.id));
      return w(m);
    }
    const topic = m.arg?.topic;
    if (!topic || !Array.isArray(m.data)) return;
    if (topic === 'account') this.readAccount(m.data[0], m.action === 'snapshot');
    else if (topic === 'position') this.readPositions(m.data, m.action === 'snapshot');
    else if (topic === 'order') this.readOrders(m.data);
    else if (topic === 'fill') this.readFills(m.data);
    else if (topic === 'strategy-order') this.readExits(m.data);
  }

  private readAccount(a: any, snapshot: boolean) {
    if (!a) return;
    const has = (k: string) => snapshot || a[k] !== undefined;
    if (has('totalEquity')) this.state.value = num(a.totalEquity);
    if (has('imr')) this.state.marginUsed = num(a.imr);
    const usdt = (a.coin as any[] | undefined)?.find((c) => c.coin === 'USDT');
    if (usdt || snapshot) this.available = num(usdt?.available);
    this.state.withdrawable = this.available;
    this.sizes();
    this.changed();
  }

  private readPositions(list: any[], snapshot: boolean) {
    if (snapshot) this.positions.clear();
    for (const p of list) {
      const key = `${p.symbol}:${p.posSide}`;
      this.hedge = p.holdMode === 'hedge_mode';
      const m = this.hub.bySymbol.get(p.symbol);
      if (!m || p.positionStatus === 'ended' || !(num(p.size) > 0)) {
        this.positions.delete(key);
        continue;
      }
      const size = num(p.size) * (p.posSide === 'short' ? -1 : 1);
      const margin = num(p.marginSize);
      const mark = num(p.markPrice) || num(p.avgPrice);
      this.positions.set(key, {
        coin: m.coin,
        size,
        entry: num(p.avgPrice),
        value: Math.abs(size) * mark,
        pnl: num(p.unrealisedPnl),
        roe: margin > 0 ? num(p.unrealisedPnl) / margin : 0,
        liquidation: num(p.liqPrice) > 0 ? num(p.liqPrice) : null,
        leverage: num(p.leverage),
        cross: p.marginMode !== 'isolated',
        margin,
        funding: num(p.totalFundingFee),
        hedge: this.hedge,
      });
      const prev = this.state.assetData[m.coin];
      this.state.assetData[m.coin] = { leverage: num(p.leverage) || (prev?.leverage ?? 0), cross: p.marginMode !== 'isolated', maxBuy: prev?.maxBuy ?? 0, maxSell: prev?.maxSell ?? 0 };
    }
    this.state.positions = [...this.positions.values()].map(({ hedge: _, ...p }) => p);
    this.state.notional = this.state.positions.reduce((s, p) => s + p.value, 0);
    this.sizes();
    this.changed();
  }

  private readOrder(o: any): PastOrder | null {
    const m = this.hub.bySymbol.get(o.symbol);
    if (!m) return null;
    const qty = num(o.qty);
    return {
      coin: m.coin,
      oid: this.idOf(String(o.orderId)),
      cloid: o.clientOid ? String(o.clientOid) : null,
      buy: o.side === 'buy',
      price: num(o.price) || num(o.avgPrice),
      size: Math.max(0, qty - num(o.cumExecQty)),
      origSize: qty,
      kind: o.orderType === 'market' ? 'Market' : 'Limit',
      trigger: null,
      triggerCondition: '',
      reduceOnly: yes(o.reduceOnly) || o.tradeSide === 'close',
      positionTpsl: false,
      tif: TIF_OUT[o.timeInForce] ?? null,
      time: num(o.createdTime),
      status: o.orderStatus ?? '',
      statusTime: num(o.updatedTime) || num(o.createdTime),
    };
  }

  private readOrders(list: any[]) {
    for (const o of list) {
      const r = this.readOrder(o);
      if (!r) continue;
      const id = String(o.orderId);
      if (o.orderStatus === 'new' || o.orderStatus === 'live' || o.orderStatus === 'partially_filled') {
        const { status: _s, statusTime: _t, ...open } = r;
        this.open.set(id, open);
        continue;
      }
      this.open.delete(id);
      this.closed = [r, ...this.closed.filter((c) => c.oid !== r.oid)].slice(0, 100);
      // Bitget undoing an order it took is said aloud, but not an algo's (a chase re-places its own).
      if (o.orderStatus === 'cancelled' && o.cancelReason && o.cancelReason !== 'normal_cancel' && !this.kids.has(r.cloid ?? ''))
        this.hub.env.activity(this.ref.id, `${r.buy ? 'Buy' : 'Sell'} ${r.origSize} ${r.coin}${r.price ? ` @ ${r.price}` : ''}`)('refused', `Bitget cancelled it: ${String(o.cancelReason).replace(/_/g, ' ')}`, true);
    }
    this.listOrders();
  }

  /** TP / SL set on the position (on Bitget, or by an entry's preset): shown, and cancelled from Bitget for now. */
  private readExits(list: any[]) {
    for (const o of list) {
      const m = this.hub.bySymbol.get(o.symbol);
      const id = String(o.orderId);
      if (!m || o.status !== 'pending') {
        this.exitsOpen.delete(id);
        continue;
      }
      const tp = o.triggerType === 'takeProfit';
      const trigger = num(tp ? o.takeProfit : o.stopLoss) || num(o.triggerPrice);
      this.exitsOpen.set(id, {
        coin: m.coin,
        oid: this.idOf(id),
        cloid: o.clientOid ? String(o.clientOid) : null,
        buy: o.side === 'buy',
        price: num(tp ? o.tpLimitPrice : o.slLimitPrice),
        size: num(o.qty),
        origSize: num(o.qty),
        kind: tp ? 'Take Profit Market' : 'Stop Market',
        trigger: trigger || null,
        triggerCondition: trigger ? `at ${trigger}` : '',
        reduceOnly: true,
        positionTpsl: o.type === 'tpsl',
        tif: null,
        time: num(o.createdTime),
      });
    }
    this.listOrders();
  }

  private listOrders() {
    this.state.orders = [...this.open.values(), ...this.exitsOpen.values()];
    this.changed();
  }

  private readFills(list: any[]) {
    const known = new Set(this.state.fills.map((f) => f.tid));
    const fresh: Fill[] = [];
    for (const f of list) {
      const m = this.hub.bySymbol.get(f.symbol);
      const tid = this.idOf(`x${f.execId}`);
      if (!m || known.has(tid)) continue;
      const fee = ((f.feeDetail ?? []) as any[]).reduce((s, d) => s + Math.abs(num(d.fee)), 0);
      fresh.push({
        coin: m.coin,
        price: num(f.execPrice),
        size: num(f.execQty),
        buy: f.side === 'buy',
        time: num(f.execTime) || num(f.updatedTime),
        dir: `${f.tradeSide === 'close' ? 'Close' : 'Open'} ${f.holdSide === 'short' ? 'Short' : 'Long'}`,
        pnl: num(f.execPnl),
        fee,
        oid: this.idOf(String(f.orderId)),
        tid,
        crossed: f.tradeScope === 'taker',
        ...(f.clientOid ? { cloid: String(f.clientOid) } : {}),
      });
    }
    if (!fresh.length) return;
    this.state.fills = [...fresh, ...this.state.fills].sort((a, b) => b.time - a.time).slice(0, 2000);
    this.changed();
  }

  /** A new price: the most a buy or sell can be moves with it. */
  priced() {
    if (this.sizes()) this.changed();
  }

  /** The most a buy or a sell can be, in coins, for each priced market: what is free times the leverage. */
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

  // ---- requests over the private socket ----

  /** One request: its answer, or Bitget's refusal in words. A request is never sent twice. */
  private async request(topic: string, args: object[], broker: boolean): Promise<{ error: string | null; data: any }> {
    if (this.ref.mode !== 'trade') return { error: 'Watching only: this account has no API key', data: null };
    if (this.stopped) this.subscribe();
    const late = new Promise<'late'>((r) => setTimeout(() => r('late'), 10_000));
    if ((await Promise.race([this.ready.then(() => 'ok' as const), late])) === 'late') return { error: 'Not logged in to Bitget: unlock the keys or check the API key', data: null };
    const id = String(++this.seq);
    const reply = new Promise<any>((resolve) => {
      this.waiting.set(id, resolve);
      setTimeout(() => this.waiting.delete(id) && resolve({ event: 'error', code: 'timeout', msg: 'Bitget did not answer in 10 s: check the order before sending it again' }), 10_000);
    });
    this.ws!.send(JSON.stringify({ op: 'trade', id, category: WS_CATEGORY, topic, args, ...(broker ? { apiCode: BROKER.bitget } : {}) }));
    const m = await reply;
    if (m.event === 'error' || String(m.code) !== '0') return { error: refusal(m.code, m.msg), data: m.args };
    // A batch answers per order: the first refusal is the batch's.
    const bad = (m.args as any[] | undefined)?.find((a) => a.code !== undefined && String(a.code) !== '0' && String(a.code) !== '00000');
    return { error: bad ? refusal(bad.code, bad.msg) : null, data: m.args };
  }

  /** A request noted in the activity: sent, then how it went. */
  private async run(what: string, topic: string, args: object[], broker: boolean, quiet = false): Promise<string | null> {
    const note = quiet ? () => {} : this.hub.env.activity(this.ref.id, what);
    note('sent', '');
    const r = await this.request(topic, args, broker);
    note(r.error ? 'refused' : 'ok', r.error ?? 'accepted');
    return r.error;
  }

  private qty = (m: Market, size: number) => fixed(Math.floor(size / m.step + 1e-9) * m.step, m.szDecimals);
  private px = (m: Market, price: number) => fixed(Math.round(price / m.tick) * m.tick, m.pxDecimals);

  /** The side of a position an order takes: in hedge mode said by `posSide`, else by reduce-only. */
  private sideOf(buy: boolean, reduce: boolean): Record<string, string> {
    if (this.hedge) return { side: buy ? 'buy' : 'sell', posSide: reduce ? (buy ? 'short' : 'long') : buy ? 'long' : 'short' };
    return { side: buy ? 'buy' : 'sell', ...(reduce ? { reduceOnly: 'YES' } : {}) };
  }

  async place(req: OrderRequest): Promise<string | null> {
    const m = this.hub.byCoin.get(req.coin);
    if (!m) return `${req.coin} is not traded on Bitget`;
    if (req.kind === 'stop' || req.kind === 'stopLimit') return REST_ONLY('stop orders');
    const g = req.guards;
    const book = await this.hub.best(req.coin).catch(() => this.hub.books[req.coin]);
    const size = num(this.qty(m, req.size));
    if (!(size > 0) || (size < m.minQty && !req.reduceOnly)) return `Below ${m.coin}'s smallest size on Bitget, ${m.minQty}`;
    const ref = req.kind === 'market' ? (req.buy ? (book?.ask ?? 0) : (book?.bid ?? 0)) : (req.price ?? 0);
    const no = guard(m, book, req.buy, size, ref, g, !!req.reduceOnly);
    if (no) return no;
    const order: Record<string, string> = { symbol: m.symbol, qty: this.qty(m, req.size), orderType: req.kind, clientOid: clientOid(), ...this.sideOf(req.buy, !!req.reduceOnly) };
    if (req.kind === 'limit') Object.assign(order, { price: this.px(m, req.price ?? 0), timeInForce: TIF_IN[req.tif ?? 'Gtc'] ?? 'gtc' });
    else order.slippageTolerance = String(Math.min(0.05, Math.max(0.01, Math.round(g.slippage * 100) / 100)));
    if (req.tp) order.takeprofit = this.px(m, req.tp);
    if (req.sl) order.stoploss = this.px(m, req.sl);
    const what = `${req.buy ? 'Buy' : 'Sell'} ${size} ${req.coin} ${req.kind === 'market' ? 'at market' : `@ ${req.price}`}${req.tp ? `, TP ${req.tp}` : ''}${req.sl ? `, SL ${req.sl}` : ''}`;
    return this.run(what, 'place-order', [order], true);
  }

  async cancel(orders: { coin: string; oid: number }[]): Promise<string | null> {
    const ids = orders.flatMap((o) => (this.orderIds.has(o.oid) && !this.isExit(o.oid) ? [this.orderIds.get(o.oid)!] : []));
    if (orders.some((o) => this.isExit(o.oid)) && !ids.length) return REST_ONLY("cancelling a position's TP / SL");
    if (!ids.length) return null;
    return this.cancelIds(ids.map((orderId) => ({ orderId })), ids.length === 1 ? `Cancel ${orders[0]!.coin} order` : `Cancel ${ids.length} orders`);
  }

  private isExit = (oid: number) => this.exitsOpen.has(this.orderIds.get(oid) ?? '');

  /** Cancels twenty to a batch, as many batches as it takes. */
  private async cancelIds(list: ({ orderId: string } | { clientOid: string })[], what: string, quiet = false): Promise<string | null> {
    if (list.length === 1) return this.run(what, 'cancel-order', list, false, quiet);
    let first: string | null = null;
    for (let i = 0; i < list.length; i += 20) first ??= await this.run(what, 'batch-cancel', list.slice(i, i + 20), false, quiet);
    return first;
  }

  async move(o: OpenOrder, price: number): Promise<string | null> {
    const m = this.hub.byCoin.get(o.coin);
    const orderId = this.orderIds.get(o.oid);
    if (!m || !orderId) return `No such ${o.coin} order`;
    if (o.trigger !== null) return REST_ONLY('moving a TP / SL');
    return this.run(`Move ${o.coin} ${o.buy ? 'buy' : 'sell'} to ${price}`, 'modify-order', [{ orderId, symbol: m.symbol, price: this.px(m, price), autoCancel: 'no' }], false);
  }

  async leverage(): Promise<string | null> {
    return REST_ONLY('leverage and margin mode');
  }

  async exits(): Promise<string | null> {
    return REST_ONLY("a position's TP / SL (an entry's own TP / SL works)");
  }

  async flatten(coin: string | null, g: Guards): Promise<string | null> {
    const errors: string[] = [];
    for (const p of this.state.positions.filter((x) => x.size !== 0 && (coin === null || x.coin === coin))) {
      const no = await this.place({ coin: p.coin, buy: p.size < 0, size: Math.abs(p.size), kind: 'market', reduceOnly: true, guards: { ...g, maxUsd: 0, slippage: Math.max(g.slippage, 0.02) } });
      if (no) errors.push(`${p.coin}: ${no}`);
    }
    // The kill switch also takes every order off; one coin closed keeps its entries.
    const orders = [...this.open.entries()].filter(([, o]) => (coin === null ? true : o.coin === coin && o.reduceOnly)).map(([orderId]) => ({ orderId }));
    if (orders.length) {
      const no = await this.cancelIds(orders, coin === null ? 'Cancel every order' : `Cancel ${coin}'s reduce-only orders`);
      if (no) errors.push(no);
    }
    if (coin === null ? this.exitsOpen.size : [...this.exitsOpen.values()].some((o) => o.coin === coin)) errors.push("Its TP / SL stay on Bitget: cancel them there (they go with the position's close)");
    return errors.length ? errors.join('; ') : null;
  }

  async history(): Promise<PastOrder[]> {
    // Bitget's order history is REST only: the orders seen closing here, this session.
    return [...this.closed];
  }

  // ---- an algo's own orders, by client order id ----

  /** The client ids of algos' orders. */
  private kids = new Set<string>();

  tick(coin: string): number {
    return this.hub.byCoin.get(coin)?.tick ?? 0;
  }

  childId(): string {
    return clientOid();
  }

  private childOrder(c: Child): Record<string, string> {
    const m = this.hub.byCoin.get(c.coin)!;
    return { symbol: m.symbol, qty: this.qty(m, c.size), orderType: 'limit', price: this.px(m, c.price), timeInForce: TIF_IN[c.tif] ?? 'gtc', clientOid: c.id, ...this.sideOf(c.buy, c.reduceOnly) };
  }

  async childPlace(children: Child[], what: string | null): Promise<string | null> {
    if (children.some((c) => !this.hub.byCoin.has(c.coin))) return 'Not traded on Bitget';
    for (const c of children) this.kids.add(c.id);
    const orders = children.map((c) => this.childOrder(c));
    // A batch takes no reduce-only (nor, so, a hedge-mode close): those go one by one.
    if (orders.length === 1 || orders.some((o) => o.reduceOnly || (this.hedge && o.posSide !== (o.side === 'buy' ? 'long' : 'short')))) {
      let first: string | null = null;
      for (const o of orders) first ??= await this.run(what ?? '', 'place-order', [o], true, what === null);
      return first;
    }
    let first: string | null = null;
    for (let i = 0; i < orders.length; i += 20) first ??= await this.run(what ?? '', 'batch-place', orders.slice(i, i + 20), true, what === null);
    return first;
  }

  async childMove(c: Child, what: string | null): Promise<string | null> {
    const m = this.hub.byCoin.get(c.coin);
    if (!m) return 'Not traded on Bitget';
    return this.run(what ?? '', 'modify-order', [{ clientOid: c.id, symbol: m.symbol, price: this.px(m, c.price), qty: this.qty(m, c.size), autoCancel: 'no' }], false, what === null);
  }

  async childCancel(children: Child[], what: string | null): Promise<string | null> {
    if (!children.length) return null;
    return this.cancelIds(children.map((c) => ({ clientOid: c.id })), what ?? '', what === null);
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

/** A number as Bitget takes it: a plain decimal string, never an exponent. */
export const fixed = (v: number, decimals: number) => v.toFixed(Math.max(0, Math.min(12, decimals)));

/**
 * A key made on Bitget's API page, pasted: kept once Bitget takes a login
 * signed with it and shows its unified account. `keep` is the worker's.
 */
export async function bitgetImport(
  network: Network,
  label: string,
  apiKey: string,
  secret: string,
  passphrase: string,
  keep: (ref: Omit<AccountRef, 'id' | 'created'>, secret?: Uint8Array) => Promise<string | null>,
): Promise<string | null> {
  const c: Creds = { k: apiKey.trim(), s: secret.trim(), p: passphrase };
  if (!c.k || !c.s || !c.p) return 'The API key, its secret and its passphrase are all needed';
  let ws: WebSocket;
  try {
    ws = await login(`${BITGET[network].ws}/private`, c);
  } catch (e) {
    return e instanceof Error ? e.message : String(e);
  }
  // A key of a classic account logs in but has no unified account to show.
  const uta = await new Promise<string | null>((resolve) => {
    const timer = setTimeout(() => resolve('Bitget showed no unified account for this key: switch the account to UTA on Bitget'), 8000);
    ws.onmessage = (e) => {
      const m = parse(e.data);
      if (m?.arg?.topic === 'account' && Array.isArray(m.data)) (clearTimeout(timer), resolve(null));
      else if (m?.event === 'error') (clearTimeout(timer), resolve(`Bitget refused the account's stream: ${m.msg ?? m.code} — is the account on UTA?`));
    };
    ws.send(JSON.stringify({ op: 'subscribe', args: [{ instType: 'UTA', topic: 'account' }] }));
  });
  ws.close();
  if (uta) return uta;
  const bytes = enc.encode(JSON.stringify(c));
  try {
    return await keep({ venue: 'bitget', network, owner: c.k, label, mode: 'trade', agent: c.k, validUntil: 0 }, bytes);
  } finally {
    bytes.fill(0);
  }
}
