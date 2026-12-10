/**
 * The bars of another timeframe (`timeframe(…)`) as they are handed to a
 * script: how many to hold, what a replay may see of them, and the streamed
 * ones past the history. Apart from the loader so a test can read them.
 */

/** A series' columns, as history's `Cols` and formula's `FormulaBars` are: spelt here so this file imports nothing. */
interface Cols {
  time: Float64Array;
  open: Float64Array;
  high: Float64Array;
  low: Float64Array;
  close: Float64Array;
  volume: Float64Array;
  buy: Float64Array;
}
type ChartBars = Omit<Cols, 'buy'> & { buy?: Float64Array };

/** Bars before the chart's first, for what a function remembers to settle. */
export const WARMUP = 1000;
/** As crates/frost-script's MAX_FRAME_BARS. */
export const MAX_FRAME_BARS = 5000;

/** A streamed bar, as far as it is read here. */
export interface LiveRow {
  openTime: number;
  open: number;
  high: number;
  low: number;
  close: number;
  volume: number;
  buy?: number;
  closed: boolean;
}

/** Bars of a timeframe `tfMs` long to hold for a chart reaching back to `first`. */
export function frameDepth(first: number, now: number, tfMs: number): number {
  const span = Math.ceil((now - first) / tfMs);
  return Math.min(MAX_FRAME_BARS, WARMUP + (span > 0 ? span : 0));
}

/** The first `n` of `c`'s rows with `more` after them. */
function followed(c: Cols, n: number, more: number[][]): Cols {
  const column = (from: Float64Array, k: number): Float64Array => {
    const out = new Float64Array(n + more.length);
    out.set(from.subarray(0, n));
    more.forEach((row, i) => (out[n + i] = row[k]!));
    return out;
  };
  return { time: column(c.time, 0), open: column(c.open, 1), high: column(c.high, 2), low: column(c.low, 3), close: column(c.close, 4), volume: column(c.volume, 5), buy: column(c.buy, 6) };
}

/**
 * A series as a replay sees it: the bars opened before `start` (where the bar
 * the cursor stands in opens), then that one folded from the chart's bars, where
 * they reach back to it — never the exchange's, which has seen its end.
 */
export function replayFrame(cols: Cols, chart: ChartBars, start: number): Cols {
  let n = cols.time.length;
  while (n > 0 && cols.time[n - 1]! >= start) n -= 1;
  const t = chart.time;
  const from = t.findIndex((x) => x >= start);
  if (from < 0 || !(t[0]! <= start)) return followed(cols, n, []);
  let [high, low, volume, buy] = [chart.high[from]!, chart.low[from]!, 0, 0];
  for (let i = from; i < t.length; i += 1) {
    high = Math.max(high, chart.high[i]!);
    low = Math.min(low, chart.low[i]!);
    volume += chart.volume[i]!;
    const bought = chart.buy?.[i] ?? -1;
    buy = buy < 0 || bought < 0 ? -1 : buy + bought;
  }
  return followed(cols, n, [[start, chart.open[from]!, high, low, chart.close[t.length - 1]!, volume, buy]]);
}

/**
 * The history with the streamed bars after it: those the exchange said closed,
 * and the one opening at `running`. One that ran past its end unsaid may be
 * missing trades, and is left for the history to bring.
 */
export function withLive(cols: Cols, live: ReadonlyMap<number, LiveRow>, running: number): Cols {
  const last = cols.time.length > 0 ? cols.time[cols.time.length - 1]! : Number.NEGATIVE_INFINITY;
  const more = [...live.values()]
    .filter((k) => k.openTime > last && (k.closed || k.openTime >= running))
    .sort((a, b) => a.openTime - b.openTime)
    // The running bar's buyers come only as it closes.
    .map((k) => [k.openTime, k.open, k.high, k.low, k.close, k.volume, k.closed ? (k.buy ?? -1) : -1]);
  return more.length > 0 ? followed(cols, cols.time.length, more) : cols;
}
