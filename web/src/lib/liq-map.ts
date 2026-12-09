/**
 * The liquidation map's arithmetic, apart from its drawing: the server's
 * ladder folded by exchange, the running totals either side of the price, and
 * the round numbers its axes are marked at. See bins/server/src/liq_map.rs for
 * how the ladder is estimated.
 */
import type { LiqMap } from './api';

/** The leverages the server assumes, in the order of the `lev` bits. */
export const LIQ_LEVERAGE = [5, 10, 20, 25, 50, 100] as const;
export const LEV_ALL = (1 << LIQ_LEVERAGE.length) - 1;

/** The leverage choices offered: all of them, or one end of the mix. */
export const LEV_CHOICES: readonly { bits: number; label: string }[] = [
  { bits: LEV_ALL, label: 'All leverage' },
  { bits: 0b000011, label: '5–10×' },
  { bits: 0b001100, label: '20–25×' },
  { bits: 0b110000, label: '50–100×' },
];

/** Each exchange's colour in the stacks: told apart at a glance, on a dark or a light page. */
export const LIQ_COLORS: Record<string, string> = {
  binance: '#f0b90b',
  bybit: '#ff7a3d',
  okx: '#7d9bd1',
  deribit: '#2ec4b6',
  hyperliquid: '#97fce4',
  blofin: '#b48cf2',
  bitfinex: '#16b157',
  kraken: '#7b61ff',
  htx: '#2a6ff0',
};

const NAMES: Record<string, string> = { binance: 'Binance', bybit: 'Bybit', okx: 'OKX', deribit: 'Deribit', hyperliquid: 'Hyperliquid', blofin: 'BloFin', bitfinex: 'Bitfinex', kraken: 'Kraken', htx: 'HTX' };

/** One exchange's rows: its stablecoin and coin-margined contracts together. */
export interface Stack {
  exchange: string;
  name: string;
  color: string;
  long: number[];
  short: number[];
  /** When the exchange's record starts inside the window, else null. */
  since: number | null;
}

/** `binance-usdt` → `binance`. */
export const exchangeOf = (venue: string): string => venue.split('-')[0] ?? venue;

/** The map's venues summed by exchange, those in `off` left out, in the server's order. */
export function byExchange(map: LiqMap, off: readonly string[] = []): Stack[] {
  const out: Stack[] = [];
  map.venues.forEach((v, i) => {
    const exchange = exchangeOf(v.id);
    if (off.includes(exchange)) return;
    let stack = out.find((s) => s.exchange === exchange);
    if (!stack) {
      const rows = map.long[i]?.length ?? 0;
      stack = { exchange, name: NAMES[exchange] ?? exchange, color: LIQ_COLORS[exchange] ?? '#888888', long: new Array(rows).fill(0), short: new Array(rows).fill(0), since: null };
      out.push(stack);
    }
    map.long[i]?.forEach((x, r) => (stack.long[r]! += x));
    map.short[i]?.forEach((x, r) => (stack.short[r]! += x));
    // Recorded since inside the window: the latest start of its contracts.
    if (v.since !== null && v.since > map.from + 3_600_000) stack.since = Math.max(stack.since ?? 0, v.since);
  });
  return out;
}

/** The row the price is in. */
export const priceRow = (map: Pick<LiqMap, 'price' | 'low' | 'step'>, rows: number): number => Math.min(rows - 1, Math.max(0, Math.floor((map.price - map.low) / map.step)));

/**
 * What would be liquidated by the time price reached each row: the longs at
 * and above it for a row below the price, the shorts at and below it for a
 * row above. Null on the other side.
 */
export function cumulative(stacks: readonly Stack[], rows: number, at: number): { long: (number | null)[]; short: (number | null)[] } {
  const long: (number | null)[] = new Array(rows).fill(null);
  const short: (number | null)[] = new Array(rows).fill(null);
  let sum = 0;
  for (let r = Math.min(at, rows - 1); r >= 0; r--) {
    for (const s of stacks) sum += s.long[r] ?? 0;
    long[r] = sum;
  }
  sum = 0;
  for (let r = Math.max(at, 0); r < rows; r++) {
    for (const s of stacks) sum += s.short[r] ?? 0;
    short[r] = sum;
  }
  return { long, short };
}

/** About `count` round values from 0 to past `max`, the last at or above it. */
export function niceTicks(max: number, count = 4): number[] {
  if (!(max > 0)) return [0];
  const raw = max / count;
  const p = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].map((m) => m * p).find((s) => s >= raw) ?? 10 * p;
  const out: number[] = [];
  for (let v = 0; v < max + step * 0.999; v += step) out.push(Number(v.toPrecision(12)));
  return out;
}

/** Round prices between `lo` and `hi`, about `count` of them. */
export function priceTicks(lo: number, hi: number, count: number): number[] {
  if (!(hi > lo) || count < 1) return [];
  const raw = (hi - lo) / count;
  const p = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].map((m) => m * p).find((s) => s >= raw) ?? 10 * p;
  const out: number[] = [];
  for (let v = Math.ceil(lo / step) * step; v <= hi; v += step) out.push(Number(v.toPrecision(12)));
  return out;
}

/** Rows for a plot this wide: about four pixels a bar, in steps of twenty so a resize seldom asks again. */
export const rowsFor = (width: number): number => Math.min(400, Math.max(40, Math.round(width / 4 / 20) * 20));

export { liqCoin } from '../engine/liq-levels';
