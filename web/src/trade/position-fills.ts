/**
 * The fills that built a position still open, however long ago: the chart keeps its opening arrow while it is
 * held, where other fills go after a day. Walked back from the newest: the fills since the position was last
 * flat (or the other way) sum to its size, and the one that took it from flat or turned it is the first of them.
 */
import type { Fill } from './protocol';

/** `fills` newest first, as the venues give them; `size` the position's, short below 0. Their `tid`s. */
export function positionFills(fills: readonly Fill[], coin: string, size: number, most = 200): Set<number> {
  const out = new Set<number>();
  if (!size) return out;
  const long = size > 0, want = Math.abs(size), eps = want * 1e-9;
  // In hedge mode a coin has a long and a short: a fill told as the other side's alone is not this one's.
  const other = long ? /short/i : /long/i, own = long ? /long/i : /short/i;
  let built = 0;
  for (const f of fills) {
    if (f.coin !== coin || (other.test(f.dir) && !own.test(f.dir))) continue;
    out.add(f.tid);
    built += (f.buy === long ? 1 : -1) * f.size;
    // What this fill and the later ones did is all the position: before it, it was flat or the other way.
    if (built >= want - eps || out.size >= most) break;
  }
  return out;
}
