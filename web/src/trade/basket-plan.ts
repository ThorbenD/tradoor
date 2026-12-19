/** A basket's sums, apart from the page so they are tested: sizes, how a leg closes, what it has made. */

/** A leg sent: its account, coin, side, size in coins, and the price it was sent at (the side of the book it took). */
export interface OpenLeg {
  account: string;
  coin: string;
  buy: boolean;
  size: number;
  entry: number;
}

/** A size cut down to the coin's decimals: never more than the dollars asked for. */
export const roundDown = (size: number, decimals: number): number => {
  const f = 10 ** Math.max(0, decimals);
  return Math.floor(size * f + 1e-9) / f;
};

/**
 * How a leg closes, given the coin's position now (signed): reduce-only where it is held on the leg's side,
 * no more than is held; where the leg only made a position of the other side smaller, the same order the
 * other way, which gives that position back. Null where nothing is held: closed already, by hand.
 */
export function closeOrder(l: OpenLeg, held: number): { buy: boolean; size: number; reduceOnly: boolean } | null {
  if (held === 0) return null;
  const ours = l.buy ? held > 0 : held < 0;
  return { buy: !l.buy, size: ours ? Math.min(l.size, Math.abs(held)) : l.size, reduceOnly: ours };
}

/** What the legs are worth now and have made since sent, at `price` (0 where a coin has none yet: then not known). */
export function basketPnl(legs: OpenLeg[], price: (l: OpenLeg) => number): { pnl: number; value: number; known: boolean } {
  let pnl = 0;
  let value = 0;
  let known = legs.length > 0;
  for (const l of legs) {
    const px = price(l);
    if (!(px > 0)) {
      known = false;
      continue;
    }
    pnl += (px - l.entry) * l.size * (l.buy ? 1 : -1);
    value += px * l.size;
  }
  return { pnl, value, known };
}

/**
 * The most a basket could be worth: each account's margin free against what its legs take of each dollar
 * (a leg's share over its leverage). 0 where the weights or an account give nothing to go on.
 */
export function topWorth(legs: { account: string; weight: number; leverage: number }[], free: (account: string) => number): number {
  const total = legs.reduce((s, l) => s + l.weight, 0);
  if (!(total > 0)) return 0;
  const need = new Map<string, number>();
  for (const l of legs) need.set(l.account, (need.get(l.account) ?? 0) + l.weight / total / (l.leverage || 1));
  let top = Infinity;
  for (const [id, k] of need) if (k > 0) top = Math.min(top, free(id) / k);
  return Number.isFinite(top) ? Math.max(0, top) : 0;
}
