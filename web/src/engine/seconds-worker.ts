/**
 * Seconds built from trades, in a worker of their own: the engine worker
 * starts it with the first seconds chart, so the trade sockets and this code
 * cost nothing to anyone who never opens one, and a busy tape never takes a
 * moment from the charts' frames. Each market's trades are folded into
 * one-second bars here; the forming one goes to the engine at most ten times a
 * second, a closed one at once.
 *
 * Ticks and ranges (`100T`, `10R`) are cut from the same trades: a bar every
 * hundred of them, or each time the price has spanned ten price steps. Each
 * opens at its first trade's time, a millisecond on from the last bar at
 * least, so no two share a time on the chart. Where the server keeps the
 * market's last day of trades (bins/server/src/tape.rs), they are cut from
 * that day first, then the live trades go on from where it ends.
 */
import { listenPrints } from '../lib/orderflow';
import { MAX_BARS, readTape, TAPE_HOUR, TAPE_HOURS } from '../lib/tape';
import type { SocketState } from './streams';

const SECOND = 1_000;
/** A second's bar is closed this long after it ends with no trade of the next one: a print can arrive a moment late. */
const GRACE_MS = 600;
/** The forming bar goes to the engine no more often than this. */
const SEND_MS = 100;
/** The server's hour filling is asked for once the stream has begun, so the two overlap; a quiet one is not waited on longer. */
const FIRST_PRINT_MS = 3_000;

/** `[time, open, high, low, close, volume, buy]` */
export type SecondBar = [number, number, number, number, number, number, number];
/** `key`: the market, or `market|100T` for ticks and ranges; `step`: a range's price step. */
export type SecondsIn = { t: 'open' | 'close'; key: string; step?: number };
export type SecondsOut =
  | { t: 'bar'; key: string; bar: SecondBar; closed: boolean }
  /** Ticks and ranges closed since the last word, oldest first, and the one forming. */
  | { t: 'cut'; key: string; closed: SecondBar[]; bar: SecondBar | null }
  | { t: 'state'; key: string; state: SocketState };

const post = (m: SecondsOut): void => self.postMessage(m);

class Builder {
  protected bar: SecondBar | null = null;
  /** The newest second sent closed: a print older than it is too late for any bar. */
  protected last = Number.NEGATIVE_INFINITY;
  protected due: ReturnType<typeof setTimeout> | undefined;
  readonly off: () => void;

  constructor(protected readonly key: string) {
    this.off = listenPrints(key.split('|')[0]!, {
      print: (time, price, qty, buy) => this.print(time, price, qty, buy),
      state: (state) => post({ t: 'state', key, state }),
    });
  }

  protected print(time: number, price: number, qty: number, buy: boolean): void {
    const at = time - (time % SECOND);
    let b = this.bar;
    if (at <= this.last || (b && at < b[0])) return;
    if (b && at > b[0]) {
      this.close();
      b = null;
    }
    if (!b) this.bar = [at, price, price, price, price, qty, buy ? qty : 0];
    else add(b, price, qty, buy);
    this.send();
  }

  /** The forming bar to the engine, ten times a second at most. */
  protected send(): void {
    this.due ??= setTimeout(() => {
      this.due = undefined;
      this.flush();
    }, SEND_MS);
  }

  protected flush(): void {
    if (this.bar) post({ t: 'bar', key: this.key, bar: this.bar, closed: false });
  }

  /** The bar whose second is over, closed if no trade of the next one closed it. */
  tick(now: number): void {
    if (this.bar && now >= this.bar[0] + SECOND + GRACE_MS) this.close();
  }

  protected close(): void {
    const b = this.bar;
    if (!b) return;
    clearTimeout(this.due);
    this.due = undefined;
    this.bar = null;
    this.last = b[0];
    post({ t: 'bar', key: this.key, bar: b, closed: true });
  }

  /** A bar opening at a trade's time, a millisecond past the last one at least. */
  protected open(time: number, price: number): SecondBar {
    return (this.bar = [Math.max(time, this.last + 1), price, price, price, price, 0, 0]);
  }
}

function add(b: SecondBar, price: number, qty: number, buy: boolean): void {
  if (price > b[2]) b[2] = price;
  if (price < b[3]) b[3] = price;
  b[4] = price;
  b[5] += qty;
  if (buy) b[6] += qty;
}

/**
 * Bars cut by the tape. On a busy one they close many times a second: they
 * go to the engine together with the forming one, ten times a second at
 * most, so the chart works its studies out again once for all of them.
 */
abstract class Cut extends Builder {
  private done: SecondBar[] = [];
  /** Live trades heard while the server's day is read, cut after it; null once it has been. */
  private waiting: [number, number, number, boolean][] | null = [];
  private heard: (() => void) | undefined;

  constructor(key: string) {
    super(key);
    void this.replay();
  }

  protected abstract cut(time: number, price: number, qty: number, buy: boolean): void;

  protected override print(time: number, price: number, qty: number, buy: boolean): void {
    if (!this.waiting) return this.cut(time, price, qty, buy);
    this.waiting.push([time, price, qty, buy]);
    this.heard?.();
  }

  /** The server's last day of the market's trades cut first, where it keeps one, then the live ones heard meanwhile. */
  private async replay(): Promise<void> {
    const market = this.key.split('|')[0]!;
    await new Promise<void>((done) => {
      this.heard = done;
      setTimeout(done, FIRST_PRINT_MS);
    });
    this.heard = undefined;
    const now = Date.now();
    const filling = now - (now % TAPE_HOUR);
    const hours = Array.from({ length: TAPE_HOURS }, (_, i) => filling - (TAPE_HOURS - i) * TAPE_HOUR);
    const last = await tapeHour(market, filling);
    const files = last === undefined ? [] : [...(await Promise.all(hours.map((h) => tapeHour(market, h)))), last];
    let until = Number.NEGATIVE_INFINITY;
    files.forEach((raw, i) => {
      if (raw) readTape(hours[i] ?? filling, raw, (time, price, qty, buy) => {
        this.cut(time, price, qty, buy);
        until = time;
      });
    });
    const live = this.waiting ?? [];
    this.waiting = null;
    for (const [time, price, qty, buy] of live) if (time > until) this.cut(time, price, qty, buy);
    if (this.done.length > MAX_BARS) this.done.splice(0, this.done.length - MAX_BARS);
    clearTimeout(this.due);
    this.due = undefined;
    this.flush();
  }

  protected override close(): void {
    const b = this.bar;
    if (!b) return;
    this.bar = null;
    this.last = b[0];
    this.done.push(b);
    // A day of ones (1T) is millions of bars: only the newest are kept.
    if (this.done.length > 2 * MAX_BARS) this.done.splice(0, this.done.length - MAX_BARS);
    if (!this.waiting) this.send();
  }

  protected override flush(): void {
    post({ t: 'cut', key: this.key, closed: this.done, bar: this.bar });
    this.done = [];
  }

  override tick(): void {}
}

/** A bar every `count` trades, closed with the last of them. */
class Ticks extends Cut {
  private trades = 0;

  constructor(key: string, private readonly count: number) {
    super(key);
  }

  protected cut(time: number, price: number, qty: number, buy: boolean): void {
    add(this.bar ?? this.open(time, price), price, qty, buy);
    this.trades += 1;
    if (this.trades < this.count) return this.send();
    this.trades = 0;
    this.close();
  }
}

/**
 * A bar each `steps` price steps of range: a trade that would stretch it
 * further closes it as it stands, and the next opens at that trade. So every
 * bar opens on a trade and holds one at least; a jump (a sweep through a thin
 * book) shows as a gap between two bars, not as bars no trade made.
 */
class Ranges extends Cut {
  /** The decimals the step is written to: a price in steps back to one with no float dust. */
  private readonly digits: number;

  constructor(key: string, private readonly steps: number, private readonly step: number) {
    super(key);
    this.digits = Math.max(0, Math.round(-Math.log10(step)));
  }

  protected cut(time: number, price: number, qty: number, buy: boolean): void {
    // Counted in whole steps, so a range is exact however the price is written.
    const at = Math.round(price / this.step);
    const p = Number((at * this.step).toFixed(this.digits));
    let b = this.bar;
    if (b && Math.max(Math.round(b[2] / this.step), at) - Math.min(Math.round(b[3] / this.step), at) > this.steps) {
      this.close();
      b = null;
    }
    add(b ?? this.open(time, p), p, qty, buy);
    this.send();
  }
}

/**
 * An hour of the server's tape, sent gzip-encoded and so unzipped by the
 * browser; still zipped where a cache holds it as first served (zipped twice)
 * or a proxy passed it on as it came. Null where the server has none for
 * that hour, undefined where it keeps none of the market's at all.
 */
async function tapeHour(market: string, hour: number): Promise<Uint8Array | null | undefined> {
  try {
    const res = await fetch(`/api/tape?market=${encodeURIComponent(market)}&hour=${hour}`);
    if (res.status === 400) return undefined;
    if (!res.ok) return null;
    const bytes = new Uint8Array(await res.arrayBuffer());
    if (bytes[0] !== 0x1f || bytes[1] !== 0x8b) return bytes;
    return new Uint8Array(await new Response(new Blob([bytes]).stream().pipeThrough(new DecompressionStream('gzip'))).arrayBuffer());
  } catch {
    return null;
  }
}

const builders = new Map<string, Builder>();
let timer: ReturnType<typeof setInterval> | undefined;

function builder(key: string, step: number): Builder {
  const bars = /\|(\d+)([TR])$/.exec(key);
  if (!bars) return new Builder(key);
  return bars[2] === 'T' ? new Ticks(key, +bars[1]!) : new Ranges(key, +bars[1]!, step);
}

self.onmessage = (e: MessageEvent<SecondsIn>) => {
  const { t, key, step = 0 } = e.data;
  if (t === 'open' && !builders.has(key)) builders.set(key, builder(key, step));
  if (t === 'close') {
    builders.get(key)?.off();
    builders.delete(key);
  }
  if (builders.size > 0) timer ??= setInterval(() => builders.forEach((b) => b.tick(Date.now())), 250);
  else {
    clearInterval(timer);
    timer = undefined;
  }
};
