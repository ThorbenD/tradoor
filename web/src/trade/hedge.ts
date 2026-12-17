/**
 * A hedge: a position covered by the other side of another coin, as a share
 * of its value. Pure, so the Hedge row's order is tested apart from it.
 */

export interface HedgePlan {
  /** Buy (a long) to cover a short, sell to cover a long. */
  buy: boolean;
  /** Its value in dollars and its size in the other coin. */
  usd: number;
  size: number;
  /** What it does to a position already held in that coin: none, adds to it, makes it smaller, or turns it round. */
  effect: 'new' | 'adds' | 'reduces' | 'flips';
}

/** Too small for the exchange (Hyperliquid's $10), or no price yet: null. */
export function planHedge(position: { size: number; value: number }, share: number, price: number, held = 0, minUsd = 10): HedgePlan | null {
  const usd = Math.abs(position.value) * Math.min(1, Math.max(0, share));
  if (!(price > 0) || !(usd >= minUsd) || !position.size) return null;
  const buy = position.size < 0;
  const size = usd / price;
  const effect = !held || held > 0 === buy ? (held ? 'adds' : 'new') : size > Math.abs(held) * 1.0001 ? 'flips' : 'reduces';
  return { buy, usd, size, effect };
}
