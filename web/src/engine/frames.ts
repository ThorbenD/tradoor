/**
 * The other timeframes a chart's Frost Scripts read — `timeframe("1d", f())` —
 * of the chart's own market, loaded the first time a script asks for one: the
 * history read as any chart's is and folded to that timeframe, its forming bar
 * streamed. Shaped like others.ts, but each keeps its own times.
 */
import { parseMarket } from '../lib/markets';
import { nativeOf } from '../lib/native';
import { frameDepth, MAX_FRAME_BARS, replayFrame, withLive, type LiveRow } from './frame-cols';
import type { FormulaBars, FrameInput } from './formula';
import { sliceCols, type CandleSeries, type Cols } from './history';
import { lacksUtcOf, marketInterval } from './intervals';
import type { KlineMsg, StreamHub } from './streams';

/** What the chart's worker lends. */
export interface FrameHost {
  hub: StreamHub;
  /** The chart's market. */
  market: string;
  /** A timeframe's bar length, and the stream its forming bar is built from. */
  info(timeframe: string): { barMs: number; interval: string; live: string; group: number };
  /** Where the timeframe bar holding `at` opens. */
  start(timeframe: string, at: number): number;
  /** The chart's market's series for a timeframe. */
  open(timeframe: string): Promise<CandleSeries>;
  /** A series deepened to hold `bars` of a timeframe, for a chart reaching back as far. */
  deepen(series: CandleSeries, timeframe: string, bars: number): Promise<void>;
  /** A series' bars folded to a timeframe. */
  fold(timeframe: string, c: Cols): Cols;
  /** Shorter klines combined into a timeframe's forming bar. */
  combiner(timeframe: string, history: Cols): (k: KlineMsg) => KlineMsg | null;
  /** Bars came in or moved: run the scripts again when they can afford it. */
  due(): void;
}

interface Held {
  series?: CandleSeries;
  cols: Cols | null;
  /** Streamed bars newer than the history, by open time. */
  live: Map<number, LiveRow>;
  /** The chart's first bar its history was asked to reach. */
  first: number;
  off: (() => void)[];
}

/** How long after a load failed it is tried again. */
const RETRY_MS = 15_000;

export class TimeframeFeed {
  private readonly held = new Map<string, Held>();
  /** Timeframes whose load failed, by when each may be tried again. */
  private readonly failed = new Map<string, number>();

  constructor(
    private readonly host: FrameHost,
    private readonly retryMs = RETRY_MS,
  ) {}

  /** Timeframes scripts asked for, each loaded for a chart reaching back to `first`. */
  want(timeframes: Iterable<string>, first: number): void {
    for (const tf of timeframes) {
      const h = this.held.get(tf);
      if (!h) {
        if (Date.now() < (this.failed.get(tf) ?? 0)) continue;
        const made: Held = { cols: null, live: new Map(), first, off: [] };
        this.held.set(tf, made);
        void this.load(tf, made).catch(() => this.drop(tf, made));
      } else if (h.series && first < h.first) {
        // The chart reaches further back now: so does the history behind it.
        h.first = first;
        void this.host.deepen(h.series, tf, this.depth(tf, first)).catch(() => undefined);
      }
    }
  }

  /** Only these are still read: the rest let go. */
  keep(timeframes: ReadonlySet<string>): void {
    for (const [tf, h] of this.held) {
      if (timeframes.has(tf)) continue;
      for (const off of h.off) off();
      this.held.delete(tf);
    }
  }

  /** A load that failed (the exchange out of reach, say) let go, and a run asked for once it may be tried again. */
  private drop(timeframe: string, h: Held): void {
    if (this.held.get(timeframe) !== h) return;
    for (const off of h.off) off();
    this.held.delete(timeframe);
    this.failed.set(timeframe, Date.now() + this.retryMs);
    setTimeout(() => this.host.due(), this.retryMs);
  }

  /** A bar due is not in yet: its history is asked again (the series throttles how often). */
  chase(timeframes: ReadonlySet<string>): void {
    for (const tf of timeframes) void this.held.get(tf)?.series?.refreshTail().catch(() => undefined);
  }

  /** Every timeframe whose history is in, as the scripts read it now or at a replay's cursor. */
  series(chart: FormulaBars, replayAt: number | null): FrameInput['series'] {
    const out: FrameInput['series'] = [];
    for (const [timeframe, h] of this.held) {
      if (!h.cols) continue;
      const cols =
        replayAt === null
          ? withLive(h.cols, h.live, this.host.start(timeframe, Date.now()))
          : replayFrame(h.cols, chart, this.host.start(timeframe, replayAt));
      out.push({ timeframe, cols: cols.time.length > MAX_FRAME_BARS ? sliceCols(cols, cols.time.length - MAX_FRAME_BARS) : cols });
    }
    return out;
  }

  private depth(timeframe: string, first: number): number {
    return frameDepth(first, Date.now(), this.host.info(timeframe).barMs);
  }

  private async load(timeframe: string, h: Held): Promise<void> {
    const host = this.host;
    const series = await host.open(timeframe);
    const mine = () => this.held.get(timeframe) === h;
    if (!mine()) return;
    const refold = () => {
      h.cols = host.fold(timeframe, series.cols);
      const last = h.cols.time[h.cols.time.length - 1]!;
      for (const t of h.live.keys()) if (t <= last) h.live.delete(t);
      host.due();
    };
    h.series = series;
    h.off.push(series.subscribe(refold));
    await host.deepen(series, timeframe, this.depth(timeframe, h.first));
    if (!mine()) return;
    refold();
    // A ratio has no one stream: its history is chased as bars fall due.
    const ref = parseMarket(host.market);
    if (!ref) return;
    const symbol = await nativeOf(host.market);
    if (!mine()) return;
    const tf = host.info(timeframe);
    // As the chart's own forming bar is built: a grouped one from the bars of the series, those
    // of it already closed among them, and the stream of their length.
    const streamed = tf.group > 1 ? series.interval : marketInterval(host.market, ref.venue, tf.live);
    const combine = streamed !== tf.live || tf.group > 1 ? host.combiner(timeframe, series.cols) : null;
    let running = Number.NEGATIVE_INFINITY;
    h.off.push(
      host.hub.subscribe(ref.venue, { kind: 'kline', symbol, interval: streamed, quiet: lacksUtcOf(host.market) }, {
        message: (msg) => {
          const k = msg.kind === 'kline' && (combine ? combine(msg) : msg);
          if (!k) return;
          h.live.set(k.openTime, k);
          // A bar closed, or a combined one (never said closed) gave way to the next: the
          // exchange's own copy of it is asked for, as the chart's is.
          const gaveWay = combine !== null && k.openTime > running && running > Number.NEGATIVE_INFINITY;
          running = k.openTime;
          if (k.closed || gaveWay) void series.refreshTail(gaveWay).catch(() => undefined);
          host.due();
        },
        state: () => undefined,
      }),
    );
  }
}
