/**
 * What the tradoor server records, read by a Frost Script as it reads another
 * market: `close("oi")`, `close("funding:ETH")`, `volume("liquidations-usd")`.
 * Each is fetched in steps of up to an hour, topped up every half minute, and
 * folded here into the chart's bars, six columns as a market's are:
 *
 * - `oi`: open interest summed over its venues, in coins, as candles.
 * - `funding`: the funding rate weighted by open interest, percent per eight
 *   hours, as candles; its volume is the bar's average.
 * - `liquidations`, `liquidations-usd`: positions closed out on every exchange,
 *   in coins or dollars: the volume all of them, the buyers the shorts (each a
 *   forced buy), so `delta` is shorts less longs; open to close are the volume
 *   too. A bar after the server began keeping them with none is 0.
 * - `longshort`, `longshort-binance|bybit|okx`: accounts long over accounts
 *   short, on the three exchanges averaged or on one, as candles; its volume is
 *   the percentage long, the bar's average.
 *
 * Bars a day or longer are read in days, which reach back as far as the
 * server keeps.
 */
import { coinOf } from './open-interest';

export type ServedKind = 'oi' | 'funding' | 'liquidations' | 'liquidations-usd' | 'longshort' | 'longshort-binance' | 'longshort-bybit' | 'longshort-okx';

const NAME = /^(oi|funding|liquidations|liquidations-usd|longshort(?:-binance|-bybit|-okx)?)(?::([A-Z0-9]+))?$/;
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const REFRESH_MS = 30_000;
/** How far back to ask (the server keeps closed days for good), and the most steps it answers with. */
const KEPT_MS = 20 * 365 * DAY;
const MAX_STEPS = 19_000;
/** Open interest and funding carry their last reading this long over a bar with none. */
const CARRY_MS = 2 * HOUR;

/** A script's name for something the server records, and the coin named after it, if any. */
export function readServed(name: string): { kind: ServedKind; coin: string | null } | null {
  const m = NAME.exec(name);
  return m ? { kind: m[1] as ServedKind, coin: m[2] ?? null } : null;
}

/** Steps as long as a bar up to an hour, days for bars of a day or more; the long/short ratio is kept in fives. */
export function stepFor(barMs: number, kind?: ServedKind): number {
  const shortest = kind?.startsWith('longshort') ? 5 * MINUTE : MINUTE;
  if (barMs >= DAY) return DAY;
  for (const step of [MINUTE, 5 * MINUTE, 15 * MINUTE, 30 * MINUTE]) if (barMs <= step) return Math.max(step, shortest);
  return HOUR;
}

/** Kinds whose volume is the bar's average rather than its sum. */
const averaged = (kind: ServedKind) => kind === 'funding' || kind.startsWith('longshort');

/** The server's answer as six columns a step: open, high, low, close, volume, buyers. */
interface Steps {
  time: number[];
  cols: number[][];
  since: number;
}

/** One answer as columns. */
export function stepsOf(kind: ServedKind, got: Record<string, (number | null)[] | number | null>): Steps {
  const time = got.time as number[];
  const col = (k: string) => (got[k] as number[] | undefined) ?? time.map(() => Number.NaN);
  const none = time.map(() => Number.NaN);
  if (kind === 'liquidations' || kind === 'liquidations-usd') {
    const [long, short] = kind === 'liquidations' ? [col('long'), col('short')] : [col('longUsd'), col('shortUsd')];
    return { time, cols: [none, none, none, none, long.map((l, i) => l + short[i]!), short], since: (got.since as number | null) ?? Infinity };
  }
  if (kind.startsWith('longshort')) {
    const one = kind.split('-')[1];
    const exchanges = one ? [one] : ['binance', 'bybit', 'okx'];
    const long = time.map((_, i) => {
      const read = exchanges.map((e) => (got[e] as (number | null)[] | undefined)?.[i]).filter((v): v is number => typeof v === 'number');
      return read.length > 0 ? read.reduce((a, b) => a + b, 0) / read.length : Number.NaN;
    });
    const ratio = long.map((l) => (l < 100 ? l / (100 - l) : Number.NaN));
    return { time, cols: [ratio, ratio, ratio, ratio, long, none], since: -Infinity };
  }
  return { time, cols: [col('open'), col('high'), col('low'), col('close'), kind === 'funding' ? col('mean') : none, none], since: -Infinity };
}

/** `newer` in place of `older` from its first step on. */
function merge(older: Steps, newer: Steps): Steps {
  if (newer.time.length === 0) return { ...older, since: Math.min(older.since, newer.since) };
  let keep = older.time.findIndex((t) => t >= newer.time[0]!);
  if (keep < 0) keep = older.time.length;
  return { time: [...older.time.slice(0, keep), ...newer.time], cols: older.cols.map((c, f) => [...c.slice(0, keep), ...newer.cols[f]!]), since: Math.min(older.since, newer.since) };
}

/**
 * The steps folded into bars opening at `time` (each running to the next),
 * written into `out` at `at`, a column of `n` after another.
 */
export function foldSteps(kind: ServedKind, steps: Steps, time: Float64Array, out: Float64Array, at: number): void {
  const n = time.length;
  const sums = kind === 'liquidations' || kind === 'liquidations-usd';
  let j = 0;
  let last = Number.NaN;
  let lastAt = -Infinity;
  for (let i = 0; i < n; i += 1) {
    const start = time[i]!;
    const end = i + 1 < n ? time[i + 1]! : Infinity;
    while (j < steps.time.length && steps.time[j]! < start) j += 1;
    let k = j;
    let count = 0;
    let [o, h, l, c, v, b] = [Number.NaN, -Infinity, Infinity, Number.NaN, 0, 0];
    for (; k < steps.time.length && steps.time[k]! < end; k += 1, count += 1) {
      const s = steps.cols;
      if (count === 0) o = s[0]![k]!;
      h = Math.max(h, s[1]![k]!);
      l = Math.min(l, s[2]![k]!);
      c = s[3]![k]!;
      v += s[4]![k]!;
      b += s[5]![k]!;
    }
    j = k;
    const put = (f: number, value: number) => (out[at + f * n + i] = value);
    if (sums) {
      if (count > 0 || end > steps.since) {
        for (let f = 0; f < 5; f += 1) put(f, count > 0 ? v : 0);
        put(5, count > 0 ? b : 0);
      }
      continue;
    }
    if (count > 0 && Number.isFinite(c)) {
      [o, h, l, c].forEach((x, f) => put(f, x));
      if (averaged(kind)) put(4, v / count);
      [last, lastAt] = [c, start];
    } else if (Number.isFinite(last) && start - lastAt <= CARRY_MS) {
      for (let f = 0; f < 4; f += 1) put(f, last);
      if (averaged(kind)) put(4, last);
    }
  }
}

/** One recorded series, followed for as long as a script reads it. */
export class Served {
  steps: Steps = { time: [], cols: [[], [], [], [], [], []], since: Infinity };
  private key = '';
  private timer: ReturnType<typeof setInterval> | undefined;
  private request = 0;

  constructor(
    readonly kind: ServedKind,
    private readonly coin: string,
    private readonly due: () => void,
  ) {}

  /** Its bars at `time`, into `out` at `at`: loaded first, when they are not what it follows already. */
  columns(time: Float64Array, out: Float64Array, at: number): void {
    this.cover(time);
    foldSteps(this.kind, this.steps, time, out, at);
  }

  private cover(time: Float64Array): void {
    const n = time.length;
    if (n < 2) return;
    const step = stepFor(time[n - 1]! - time[n - 2]!, this.kind);
    const edge = Math.max(Date.now() - KEPT_MS, Date.now() - step * MAX_STEPS);
    const from = Math.max(time[0]!, Math.ceil(edge / HOUR) * HOUR);
    const key = `${step}|${Math.floor(from / step)}`;
    if (key === this.key) return;
    this.stop();
    this.key = key;
    const path = this.kind === 'oi' ? 'open-interest' : this.kind === 'funding' ? 'funding' : this.kind.startsWith('longshort') ? 'long-short' : 'liquidation-history';
    const load = async (since: number, tail: boolean) => {
      const req = ++this.request;
      try {
        const res = await fetch(`/api/${path}?coin=${this.coin}&step=${step}&from=${since}`);
        if (!res.ok || req !== this.request) return;
        const got = stepsOf(this.kind, await res.json());
        this.steps = tail ? merge(this.steps, got) : got;
        this.due();
      } catch {
        // The server away: what it had stays, and it asks again next time.
      }
    };
    void load(from, false);
    this.timer = setInterval(() => {
      const t = this.steps.time;
      void load(t.length > 0 ? t[t.length - 1]! : from, t.length > 0);
    }, REFRESH_MS);
  }

  stop(): void {
    clearInterval(this.timer);
    this.timer = undefined;
    this.key = '';
    this.request += 1;
  }
}

/** The coin a chart's market trades, as the server names it: its listing's base, else its symbol's. */
export function servedCoin(base: string | undefined, symbol: string): string {
  return (base ?? coinOf(symbol)).toUpperCase().replace(/[^A-Z0-9]/g, '');
}

/** What `name` reads, the chart's coin where it names none; null where it names nothing the server records. */
export function serve(name: string, chartCoin: string | null, due: () => void): Served | null {
  const read = readServed(name);
  const coin = read?.coin ?? chartCoin;
  return read && coin ? new Served(read.kind, coin, due) : null;
}
