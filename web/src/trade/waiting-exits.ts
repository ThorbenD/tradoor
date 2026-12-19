/**
 * Closing orders that wait on an entry, not on the position: a ladder's stops (the Scale tab's), each sized
 * to a resting order of the other side, which it guards once that one fills. Until then they are no part of
 * the position's TP / SL (the Positions panel leaves them out) and the chart says whose they are.
 */
import { isExit, type OpenOrder } from './protocol';

/** The ids of `coin`'s closing orders that each match a resting entry of the other side, size for size. */
export function waitingExits(orders: OpenOrder[], coin: string): Set<string> {
  const left = orders.filter((o) => o.coin === coin && !isExit(o) && o.trigger === null);
  const out = new Set<string>();
  for (const x of orders) {
    if (x.coin !== coin || !isExit(x) || x.positionTpsl) continue;
    const i = left.findIndex((e) => e.buy !== x.buy && Math.abs(e.size - x.size) <= x.size * 1e-6);
    if (i < 0) continue;
    left.splice(i, 1);
    out.add(String(x.oid));
  }
  return out;
}
