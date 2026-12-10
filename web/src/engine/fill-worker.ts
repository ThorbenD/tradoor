/**
 * The history fill: a market's candles fetched back to its listing, a closed
 * month at a time, and kept in this browser (candle-store) for the charts to
 * read. For the markets the server keeps no files of — every ticker but a few.
 *
 * One market at a time, the one the page says a chart shows; only while the
 * page is on screen. Straight to the exchange from this browser, never through
 * the tradoor server: an exchange a page reaches only through the server's
 * relay, or that this network blocks, is not filled. Inside a quarter of what
 * each exchange allows this address (fill-limits), stopping at its first
 * refusal. The months that closed since the last visit come first, then the
 * older ones, newest first, until a month comes back empty: the listing, or
 * as far as the exchange keeps. What it is doing is told to the page.
 */
import { parseMarket, type MarketRef } from '../lib/markets';
import { isBinance, listen, quietUntil, throttled } from '../lib/binance-quiet';
import { intervalEnd, intervalMs, pageLimit, RELAYED, rowsIn, type Row } from './exchange-rest';
import { allHeld, forget, held, keep, keyOf, mark, monthAfter, monthOf, STORABLE, type Held } from './candle-store';
import { encodeTdc, gzip } from './tdc-write';
import { FillLimits, weightOf } from './fill-limits';

export type FillState =
  /** Fetching: back to `from` so far. */
  | 'filling'
  /** The exchange asked to wait, or its share is spent: going on at `until`. */
  | 'waiting'
  /** Back to the listing, or as far as the exchange keeps. */
  | 'done'
  /** The server keeps this market's files: nothing to fill. */
  | 'server'
  /** The exchange reaches a page only through the tradoor server, or its history does not suit a fill. */
  | 'relayed'
  /** This network does not reach the exchange. */
  | 'unreachable'
  /** The space set aside is full of this market alone. */
  | 'full'
  | 'failed';

export interface FillStatus {
  market: string;
  interval: string;
  state: FillState;
  /** The oldest bar kept, when any is. */
  from?: number;
  listed?: boolean;
  bytes?: number;
  until?: number;
  /** The exchange, for `waiting` and `unreachable`. */
  host?: string;
}

export type FillMessage =
  | { t: 'want'; market: string; interval: string }
  | { t: 'drop' }
  | { t: 'visible'; on: boolean }
  | { t: 'settings'; on: boolean; cap: number }
  | { t: 'forgot' };

/** Exchanges whose history pages do not go through a page's own call: Nado's through the relay, Hyperliquid's a POST that keeps only its last 5,000 bars. */
const NOT_FILLED = /^(nado|hyperliquid|index)/;

let target: { market: string; interval: string } | null = null;
let visible = true;
let on = true;
let cap = 500e6;
const limits = new FillLimits();
let wake: (() => void) | null = null;

/** Sleeps `ms`, or until a message changes what to do. */
const nap = (ms: number) =>
  new Promise<void>((resolve) => {
    const timer = setTimeout(resolve, Math.max(0, Math.min(ms, 2 ** 31 - 1)));
    wake = () => {
      clearTimeout(timer);
      resolve();
    };
  });
const rouse = () => {
  const w = wake;
  wake = null;
  w?.();
};

const tell = (status: FillStatus) => postMessage(status);

/** Thrown to give up the market in hand: what to do changed, or it cannot be filled. */
class Stop extends Error {
  constructor(
    readonly state: FillState | null,
    readonly host?: string,
  ) {
    super(state ?? 'changed');
  }
}

/** A page of the exchange's, asked from this browser only, inside the fill's share. */
function asker(job: NonNullable<typeof target>, report: (until: number, host: string) => void) {
  return async (url: string): Promise<unknown> => {
    const host = new URL(url).host;
    if (RELAYED.has(host)) throw new Stop('relayed', host);
    for (;;) {
      if (target !== job || !visible || !on) throw new Stop(null);
      const quiet = Math.max(quietUntil(host), limits.pausedUntil(host));
      if (quiet) {
        report(quiet, host);
        await nap(quiet - Date.now());
        continue;
      }
      const wait = limits.reserve(host, weightOf(url));
      if (wait > 5_000) report(Date.now() + wait, host);
      if (wait > 0) await nap(wait);
      if (target !== job || !visible || !on) throw new Stop(null);
      let res: Response;
      try {
        res = await fetch(url, { signal: AbortSignal.timeout(30_000) });
      } catch {
        throw new Stop('unreachable', host);
      }
      limits.heard(host, res.status, (name) => res.headers.get(name));
      if (res.status === 429 || res.status === 418) {
        // The chart's own calls hear it too (binance-quiet): none asks into a ban.
        if (isBinance(host)) throttled(host, res.status);
        void res.body?.cancel();
        continue;
      }
      if (!res.ok) throw new Error(`${host} answered ${res.status}`);
      return res.json();
    }
  };
}

/** A closed month's bars, newest page first, stopping where the market began. */
async function fetchMonth(ref: MarketRef, interval: string, month: number, ask: (url: string) => Promise<unknown>): Promise<Row[]> {
  const ms = intervalMs(interval);
  const limit = pageLimit(ref);
  const rows = new Map<number, Row>();
  const now = Date.now();
  for (let end = monthAfter(month); end > month; ) {
    const start = Math.max(month, end - limit * ms);
    const page = await rowsIn(ref, interval, { start, end: end - 1 }, limit, ask);
    let found = 0;
    for (const r of page) {
      if (r[0]! >= start && r[0]! < end && intervalEnd(interval, r[0]!) <= now && r.slice(1, 6).every(Number.isFinite)) {
        rows.set(r[0]!, r);
        found += 1;
      }
    }
    // Nothing in a window once bars were found: the market had not begun.
    if (found === 0 && rows.size > 0) break;
    // Nothing in the month's newest window: nothing in the month.
    if (found === 0 && end === monthAfter(month)) break;
    end = start;
  }
  return [...rows.values()].sort((a, b) => a[0]! - b[0]!);
}

/** A month's bars written and counted. False when the browser would not keep them. */
async function store(h: Held, month: number, rows: Row[]): Promise<{ held: Held; ok: boolean }> {
  const col = (k: number, missing = Number.NaN) => Float64Array.from(rows, (r) => r[k] ?? missing);
  const bytes = encodeTdc(h.interval, { time: col(0), open: col(1), high: col(2), low: col(3), close: col(4), volume: col(5), buy: col(6, -1) });
  if (!bytes) return { held: h, ok: true };
  const data = await gzip(bytes);
  const next: Held = { ...h, from: Math.min(h.from, month), to: Math.max(h.to, monthAfter(month)), bytes: h.bytes + data.length };
  return { held: next, ok: await keep({ key: h.key, month, data }, next) };
}

/** Room for `need` more bytes: the markets read longest ago let go, never `key`. */
async function makeRoom(key: string, need: number): Promise<boolean> {
  const all = (await allHeld()).sort((a, b) => a.usedAt - b.usedAt);
  let total = all.reduce((sum, h) => sum + h.bytes, 0) + need;
  for (const h of all) {
    if (total <= cap) break;
    if (h.key === key) continue;
    await forget(h.market);
    total -= (await allHeld()).length === all.length ? 0 : h.bytes;
  }
  return total <= cap;
}

async function hasServerFiles(ref: MarketRef): Promise<boolean> {
  try {
    const res = await fetch(`/data/${ref.venue}/${ref.symbol}/manifest.json`, { cache: 'no-cache' });
    return res.ok && (res.headers.get('content-type') ?? '').includes('json');
  } catch {
    return false;
  }
}

async function fill(job: NonNullable<typeof target>): Promise<void> {
  const { market, interval } = job;
  const ref = parseMarket(market);
  if (!ref || NOT_FILLED.test(ref.venue) || !STORABLE.has(interval)) throw new Stop('relayed');
  if (await hasServerFiles(ref)) throw new Stop('server');
  const key = keyOf(market, interval);
  let h: Held = (await held(key)) ?? { key, market, interval, from: Infinity, to: -Infinity, listed: false, bytes: 0, usedAt: Date.now() };
  const status = (state: FillState, extra: Partial<FillStatus> = {}) => tell({ market, interval, state, from: Number.isFinite(h.from) ? h.from : undefined, listed: h.listed, bytes: h.bytes, ...extra });
  const ask = asker(job, (until, host) => status('waiting', { until, host }));
  const open = monthOf(Date.now());
  const save = async (month: number, rows: Row[]) => {
    if (!(await makeRoom(key, rows.length * 10))) throw new Stop('full');
    const out = await store(h, month, rows);
    if (!out.ok) throw new Stop('full');
    h = out.held;
  };
  // The months that closed since the last visit.
  if (Number.isFinite(h.to)) {
    for (let m = h.to; m < open; m = monthAfter(m)) {
      status('filling');
      await save(m, await fetchMonth(ref, interval, m, ask));
    }
  }
  // Then back, newest first, until a month comes back empty.
  while (!h.listed) {
    const m = Number.isFinite(h.from) ? monthAfter(h.from, -1) : monthAfter(open, -1);
    status('filling');
    const rows = await fetchMonth(ref, interval, m, ask);
    if (rows.length === 0) {
      h = { ...h, listed: true };
      if (Number.isFinite(h.from)) await mark(h);
      break;
    }
    await save(m, rows);
    // A month that starts late is the listing's: nothing older to ask for.
    if (rows[0]![0]! > m + 2 * intervalMs(interval) && rows[0]![0]! > m + 86_400_000) {
      h = { ...h, listed: true };
      await mark(h);
    }
  }
  status('done');
}

async function run(): Promise<void> {
  for (;;) {
    const job = target;
    if (!job || !visible || !on) {
      await nap(3_600_000);
      continue;
    }
    try {
      await fill(job);
      // Done: looked at again when a month closes, or when told.
      await nap(monthAfter(monthOf(Date.now())) - Date.now() + 60_000);
    } catch (e) {
      if (e instanceof Stop && e.state === null) continue;
      if (e instanceof Stop) tell({ market: job.market, interval: job.interval, state: e.state!, host: e.host });
      else tell({ market: job.market, interval: job.interval, state: 'failed' });
      // Not this market again until the page says another, or in an hour.
      if (target === job) await nap(e instanceof Stop ? 3_600_000 : 300_000);
    }
  }
}

onmessage = (e: MessageEvent<FillMessage>) => {
  const m = e.data;
  if (m.t === 'want') {
    if (target?.market !== m.market || target.interval !== m.interval) target = { market: m.market, interval: m.interval };
  } else if (m.t === 'drop') target = null;
  else if (m.t === 'visible') visible = m.on;
  else if (m.t === 'settings') ({ on, cap } = m);
  else if (m.t === 'forgot') target = target && { ...target };
  rouse();
};

listen();
void run();
