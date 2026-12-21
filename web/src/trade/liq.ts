/** Liquidation protection's arithmetic (trade/protect), kept apart so it is tested without a page. */
import type { OpenOrder, Position } from './protocol';

/** Where the guard stop goes: the buffer (a fraction of the price) before liquidation, on the position's side of it. */
export const guardPrice = (long: boolean, liq: number, buffer: number): number => (long ? liq * (1 + buffer) : liq * (1 - buffer));

/** Whether a stop at `x` is still between the mark and the liquidation. */
export const inGuardRange = (long: boolean, liq: number, mark: number, x: number): boolean => (long ? x < mark && x > liq : x > mark && x < liq);

/**
 * Where the liquidation guard goes: `buffer` short of the liquidation, but never nearer the mark than halfway to it
 * (`tight`): 50x on a coin whose maintenance is 1% has its liquidation 1% away, and a guard 1% short of that sat at
 * the entry, closing the trade on its first tick. Null with no room between the two.
 */
export function guardAt(long: boolean, liq: number, mark: number, buffer: number): { at: number; tight: boolean } | null {
  const spot = guardPrice(long, liq, buffer);
  const half = (mark + liq) / 2;
  const tight = long ? half < spot : half > spot;
  const at = Number((tight ? half : spot).toPrecision(5));
  return inGuardRange(long, liq, mark, at) ? { at, tight } : null;
}

/** How far the mark is from liquidation, as a fraction of the mark. */
export const distance = (mark: number, liq: number): number => (mark > 0 ? Math.abs(mark - liq) / mark : 1);

/** The position's mark, from what it is up or down. */
export const markOf = (p: Pick<Position, 'entry' | 'pnl' | 'size'>): number => p.entry + p.pnl / p.size;

/** The closing stops on a coin: reduce-only, triggered, on the side that takes the position off. */
export const stopsOf = (orders: OpenOrder[], coin: string, long: boolean): OpenOrder[] => orders.filter((o) => o.coin === coin && o.reduceOnly && o.trigger !== null && o.buy === !long);

/** A stop that already protects before the guard: one between the guard and the mark. */
export const covers = (o: Pick<OpenOrder, 'trigger'>, long: boolean, guard: number): boolean => (long ? o.trigger! >= guard : o.trigger! <= guard);

/**
 * Where an order not yet sent would be liquidated, opened alone at `entry`: isolated, when its own
 * margin is gone but the maintenance part (half the initial margin at the coin's most leverage); cross,
 * when the margin available behind it is gone to that part. Other positions on the account are left
 * out, so it is an estimate. Null where there is none (a long whose margin covers the price going to 0).
 */
export function orderLiq(o: { entry: number; size: number; long: boolean; leverage: number; maxLeverage: number; cross: boolean; free: number }): number | null {
  if (!(o.entry > 0 && o.size > 0 && o.leverage > 0 && o.maxLeverage > 0)) return null;
  const worth = o.entry * o.size;
  const maint = (worth * 0.5) / o.maxLeverage;
  const cushion = o.cross ? Math.max(o.free, worth / o.leverage) - maint : worth / o.leverage - maint;
  const liq = o.entry + ((o.long ? -1 : 1) * cushion) / o.size;
  return liq > 0 ? liq : null;
}

/**
 * What a position makes or loses closed at `price`, after the closing fee (a fraction of what it closes),
 * and that as a share of its margin (null without one): a TP's or an SL's estimate before it is set.
 */
export function exitPnl(o: { entry: number; size: number; margin: number; price: number; fee: number }): { pnl: number; roe: number | null } {
  const pnl = (o.price - o.entry) * o.size - Math.abs(o.size) * o.price * o.fee;
  return { pnl, roe: o.margin > 0 ? pnl / o.margin : null };
}
