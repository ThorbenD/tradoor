/** Past this many bars from one trade's jump the rest of the gap is left open: a thin book's bad print must not stall the tape. */
export const MAX_JUMP_BARS = 500;

/**
 * Where range bars close as a trade at `at` reaches a bar spanning `low` to
 * `high`, all in whole price steps: each bar closes at its low plus `steps`
 * (or high less them) and the next opens there, so a jump of several ranges
 * leaves a bar for each. Empty when the trade fits in the bar.
 */
export function rangeCloses(high: number, low: number, at: number, steps: number): number[] {
  const out: number[] = [];
  while (Math.max(high, at) - Math.min(low, at) > steps && out.length < MAX_JUMP_BARS) {
    const edge = at > high ? low + steps : high - steps;
    out.push(edge);
    high = low = edge;
  }
  return out;
}
