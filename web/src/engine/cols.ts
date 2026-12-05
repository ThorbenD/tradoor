/**
 * Bars as columns: the names and an empty run. Kept apart from history.ts with
 * no imports of its own, so the seconds worker and the ratio chunk take these
 * without taking the history code (and its wasm) with them.
 */
import type { Cols } from './history';

export const KEYS = ['time', 'open', 'high', 'low', 'close', 'volume', 'buy'] as const;

export function emptyCols(): Cols {
  const e = () => new Float64Array(0);
  return { time: e(), open: e(), high: e(), low: e(), close: e(), volume: e(), buy: e() };
}
