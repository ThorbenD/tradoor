/**
 * The order system's use, as counted for the status page: which fills come
 * from orders tradoor placed (each exchange's own id carries tradoor's mark),
 * and the rows sent for them. Only the exchange's account goes, hashed by the
 * server; never a key.
 */
import type { AccountRef, Fill, Venue } from './protocol';

/** The top seven bits of a Lighter order id tradoor made (ids are under 2^47). */
export const LIGHTER_TAG = 0x5d;

/** Whether this order id is one tradoor made. */
export function ours(venue: Venue, cloid: string | undefined): boolean {
  if (!cloid) return false;
  switch (venue) {
    case 'hyperliquid':
      return cloid.toLowerCase().startsWith('0x7d0a');
    case 'bitget':
      return cloid.startsWith('td');
    case 'gate':
      return cloid.startsWith('t-td');
    // Training's are paper: never counted as trading.
    case 'paper':
      return false;
    case 'lighter': {
      const n = Number(cloid);
      return Number.isSafeInteger(n) && Math.floor(n / 2 ** 40) === LIGHTER_TAG;
    }
  }
}

/** The exchange's account, as the journal names it too. */
export const accountKey = (a: AccountRef): string => `${a.owner.toLowerCase()}${a.accountIndex ? `#${a.accountIndex}` : ''}`;

export interface FillRow {
  venue: Venue;
  network: string;
  account: string;
  tid: string;
  at: number;
  notional: number;
  fee: number;
  taker: boolean;
}

/** The fills of tradoor's own orders, as sent. */
export function fillRows(a: AccountRef, fills: Fill[]): FillRow[] {
  return fills
    .filter((f) => ours(a.venue, f.cloid))
    .map((f) => ({ venue: a.venue, network: a.network, account: accountKey(a), tid: f.xid ?? String(f.tid), at: f.time, notional: Math.abs(f.price * f.size), fee: f.fee, taker: f.crossed }));
}
