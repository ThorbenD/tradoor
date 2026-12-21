/**
 * A trading account's fills as round trips: a position from flat back to
 * flat, or still open. Pure, for the journal sync.
 */
import type { Fill } from './protocol';

export interface Trip {
  source: string;
  market: string;
  side: 'long' | 'short';
  entry: number;
  qty: number;
  openedAt: number;
  exit?: number;
  closedAt?: number;
  fees: number;
  leverage: number;
  /** Coins in and out as the exchange filled them, one row a minute and a kind: the journal's fills. */
  fills: TripFill[];
  /** The position's take profit and stop while it is open, as set on the exchange. */
  stop?: number;
  target?: number;
}

/** In at the entry or added; out at a gain on the average entry (take) or at a loss (cut). */
export interface TripFill {
  kind: 'entry' | 'add' | 'take' | 'cut';
  price: number;
  qty: number;
  at: number;
}

/** A trip's fills kept at most: past it, the oldest rows of a kind merge (a long TWAP). */
const MAX_FILLS = 100;

const EPS = 1e-9;

/**
 * One coin's fills as round trips. `now` is the position held now (signed):
 * what the fills start from is worked back from it, and fills before the
 * first time it is flat are left out — their trade began before the history
 * reaches, and its entry cannot be known.
 */
export function tripsOf(fills: Fill[], now: number, key: string, market: string, leverage: number): Trip[] {
  const asc = [...fills].sort((a, b) => a.time - b.time || a.tid - b.tid);
  const signed = (f: Fill) => (f.buy ? f.size : -f.size);
  let pos = now - asc.reduce((s, f) => s + signed(f), 0);
  const out: Trip[] = [];
  let open: { side: 'long' | 'short'; cost: number; qty: number; exitCost: number; exitQty: number; fees: number; at: number; fills: TripFill[] } | null = null;
  /** A row of the trip's fills, merged into the last one of its kind in the same minute. */
  const note = (kind: TripFill['kind'], price: number, qty: number, at: number) => {
    const list = open!.fills;
    const last = list[list.length - 1];
    if (last && last.kind === kind && Math.floor(last.at / 60_000) === Math.floor(at / 60_000)) {
      last.price = (last.price * last.qty + price * qty) / (last.qty + qty);
      last.qty += qty;
    } else list.push({ kind, price, qty, at });
  };
  const tol = (x: number) => Math.abs(x) < EPS * Math.max(1, Math.abs(now));
  for (const f of asc) {
    const s = signed(f);
    if (open === null && !tol(pos)) {
      // Still in a trade from before the history: wait for flat.
      pos += s;
      continue;
    }
    let left = Math.abs(s);
    let fee = f.fee;
    while (left > EPS) {
      if (open === null) {
        open = { side: s > 0 ? 'long' : 'short', cost: 0, qty: 0, exitCost: 0, exitQty: 0, fees: 0, at: f.time, fills: [] };
      }
      const adds = (open.side === 'long') === s > 0;
      if (adds) {
        // The entry is its first minute's buys (a market order fills in pieces); later ones are adds.
        const opening = open.fills.every((x) => x.kind === 'entry') && Math.floor(f.time / 60_000) === Math.floor(open.at / 60_000);
        note(opening ? 'entry' : 'add', f.price, left, f.time);
        open.cost += f.price * left;
        open.qty += left;
        open.fees += fee;
        pos += open.side === 'long' ? left : -left;
        left = 0;
      } else {
        // Takes off what is held; past flat, the rest opens the other way.
        const held = Math.abs(pos);
        const take = Math.min(left, held);
        const share = left > 0 ? take / left : 1;
        const avg = open.cost / open.qty;
        note((f.price - avg) * (open.side === 'long' ? 1 : -1) >= 0 ? 'take' : 'cut', f.price, take, f.time);
        open.exitCost += f.price * take;
        open.exitQty += take;
        open.fees += fee * share;
        fee *= 1 - share;
        pos += open.side === 'long' ? -take : take;
        left -= take;
        if (tol(pos)) {
          out.push({ source: `${key}:${open.at}`, market, side: open.side, entry: open.cost / open.qty, qty: open.qty, openedAt: open.at, exit: open.exitCost / open.exitQty, closedAt: f.time, fees: open.fees, leverage, fills: capped(open.fills) });
          pos = 0;
          open = null;
        }
      }
    }
  }
  if (open && open.qty > EPS) out.push({ source: `${key}:${open.at}`, market, side: open.side, entry: open.cost / open.qty, qty: open.qty, openedAt: open.at, fees: open.fees, leverage, fills: capped(open.fills) });
  return out;
}

/** At most MAX_FILLS rows where it can: neighbours of a kind merged, oldest first, till it fits. Rows that
 *  alternate kinds stay apart, every one, so the trip's totals hold. */
function capped(list: TripFill[]): TripFill[] {
  const out = list.map((f) => ({ ...f }));
  for (let i = 0; out.length > MAX_FILLS && i < out.length - 1; ) {
    const [a, b] = [out[i]!, out[i + 1]!];
    if (a.kind === b.kind || (a.kind === 'entry' && b.kind === 'add')) {
      a.price = (a.price * a.qty + b.price * b.qty) / (a.qty + b.qty);
      a.qty += b.qty;
      out.splice(i + 1, 1);
    } else i++;
  }
  return out;
}
