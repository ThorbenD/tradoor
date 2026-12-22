/** Chart timeframes, in the usual spelling (1m, 4h, 1D, 1W, 1M). The engine validates every one
 *  it is handed; this table exists so the toolbar can render without waiting
 *  for the worker to start. */

export interface TimeframeDef {
  value: string;
  label: string;
  name: string;
  /** Whether the exchange streams a candle of this length. Folded timeframes
   *  (2D, 2W, 3M…) show closed candles only. */
  live: boolean;
}

const UNIT_NAME: Record<string, string> = { s: 'second', m: 'minute', h: 'hour', d: 'day', w: 'week', M: 'month', T: 'tick', R: 'range' };
const ONE: Record<string, string[]> = { '1d': ['D', 'Daily'], '1w': ['W', 'Weekly'], '1M': ['M', 'Monthly'] };

/** A count up to 999,999 and a unit; whole minutes are spelt in minutes, hours in hours and days in days (`ChartTimeframe::parse`). */
export const isTimeframe = (v: unknown): v is string => {
  const m = typeof v === 'string' && /^([1-9]\d{0,5})([smhdwM])$/.exec(v);
  return !!m && +m[1]! % ({ s: 60, m: 60, h: 24 }[m[2]!] ?? Infinity) > 0;
};

/**
 * Bars cut by the tape, not the clock: `100T` closes every hundred trades,
 * `10R` each time the price has moved ten of the market's price steps from
 * its low or high. Cut from trades (seconds-worker): a day back where the
 * server keeps the market's trades (tape.rs), elsewhere from when a chart opens.
 */
export const isTradeBars = (v: unknown): v is string => typeof v === 'string' && /^[1-9]\d{0,5}[TR]$/.test(v);

/** Anything a chart can show: a length of time, or bars of trades. */
export const isChartTimeframe = (v: unknown): v is string => isTimeframe(v) || isTradeBars(v);

/** `7m` `3h` stay as they are; days and weeks take capitals: 2D, 3W. */
export const tfLabel = (tf: string): string => ONE[tf]?.[0] ?? tf.replace(/[dw]$/, (u) => u.toUpperCase());

export function tfName(tf: string): string {
  const n = Number.parseInt(tf, 10);
  return ONE[tf]?.[1] ?? `${n} ${UNIT_NAME[tf.slice(-1)]}${n > 1 ? 's' : ''}`;
}

export const TIMEFRAMES: readonly TimeframeDef[] = '1s 5s 15s 30s 1m 5m 15m 30m 1h 2h 4h 6h 12h 1d 2d 3d 1w 2w 1M 3M 6M 12M 1T 10T 100T 1000T 1R 10R 100R 1000R'
  .split(' ')
  .map((value) => ({ value, label: tfLabel(value), name: tfName(value), live: !/^([2-9]|1\d)[dwM]$/.test(value) }));

/** The chart bar's buttons until the reader stars their own (`WorkspaceDoc.timeframes`). */
export const FAVORITE_TIMEFRAMES = ['1m', '5m', '15m', '1h', '4h', '1d', '1w'];

/** Seconds, minutes, hours, days, weeks, months, ticks, ranges: the menu's column. */
export const tfGroup = (tf: string): number => 'smhdwMTR'.indexOf(tf.slice(-1));

// Ticks and ranges have no length: a second, as the engine draws them.
const APPROX_MS: Record<string, number> = { s: 1_000, m: 60_000, h: 3_600_000, d: 86_400_000, w: 604_800_000, M: 2_592_000_000, T: 1_000, R: 1_000 };

/** Roughly how long one bar is; a month counts as thirty days. */
export const tfMs = (tf: string): number => (Number.parseInt(tf, 10) || 1) * (APPROX_MS[tf.slice(-1)] ?? 60_000);

/** When the bar a moment falls in opens, UTC, as the exchanges cut them: a week from Monday, a month from its 1st. */
export function barStart(time: number, tf: string): number {
  const n = Number.parseInt(tf, 10) || 1;
  const unit = tf.slice(-1);
  if (unit === 'M') {
    const d = new Date(time);
    const months = d.getUTCFullYear() * 12 + d.getUTCMonth();
    const first = months - (months % n);
    return Date.UTC(Math.floor(first / 12), first % 12, 1);
  }
  // 1 January 1970 was a Thursday: Mondays fall four days on from it.
  const offset = unit === 'w' ? 4 * APPROX_MS.d! : 0;
  const span = tfMs(tf);
  return Math.floor((time - offset) / span) * span + offset;
}

const kind = (tf: string): number => (isTradeBars(tf) ? tfGroup(tf) : 0);

/** Shortest first; 7D before W, which lasts as long. Ticks after every length of time, then ranges, fewest first. */
export const tfCompare = (a: string, b: string): number => kind(a) - kind(b) || (kind(a) ? Number.parseInt(a, 10) - Number.parseInt(b, 10) : tfMs(a) - tfMs(b) || tfGroup(a) - tfGroup(b));

/** Is `a` longer than `b`? */
export const tfLonger = (a: string, b: string): boolean => tfCompare(a, b) > 0;

/** The built-in timeframes and the reader's own, shortest first. */
export const allTimeframes = (own: readonly string[]): string[] => [...new Set([...TIMEFRAMES.map((t) => t.value), ...own.filter(isChartTimeframe)])].sort(tfCompare);

/** One step shorter or longer through `list`, stopping at either end. */
export function stepTimeframe(tf: string, delta: number, list: readonly string[] = allTimeframes([])): string {
  const i = list.indexOf(tf);
  // One of the reader's own since taken out: from where it would stand.
  const at = i >= 0 ? i : list.filter((t) => tfLonger(tf, t)).length - (delta > 0 ? 1 : 0);
  return list[Math.max(0, Math.min(list.length - 1, at + delta))] ?? tf;
}
