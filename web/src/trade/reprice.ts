/**
 * A position at the price now. Bitget and Gate push a position only when it
 * changes, so its PnL, return and value stood at the last push while the
 * price moved; each tick of their tickers works them out again here.
 */
import type { Position } from './protocol';

/** The position worth what it is at `price`, or null where that is no change worth a word (under half a cent). */
export function reprice<P extends Position>(p: P, price: number): P | null {
  if (!(price > 0) || !(p.entry > 0)) return null;
  const pnl = (price - p.entry) * p.size;
  if (Math.abs(pnl - p.pnl) < 0.005) return null;
  return { ...p, pnl, roe: p.margin > 0 ? pnl / p.margin : p.roe, value: Math.abs(p.size) * price };
}

/** The middle of a book's best prices, or the one side there is. */
export const midOf = (b: { bid: number; ask: number } | undefined): number => (!b ? 0 : b.bid > 0 && b.ask > 0 ? (b.bid + b.ask) / 2 : b.bid || b.ask);
