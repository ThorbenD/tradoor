/**
 * Fills made into trades: a trade runs from a coin's position leaving zero to its coming back (or turning
 * round), one row however many fills it took. Pure, so it is tested apart from the panel.
 *
 * The position before each fill is worked back from the one held now, newest fill first, so a trade
 * opened before the oldest fill kept is still closed right. Its entry is then worked from what the
 * closing fills made (the exchange's closed PnL); a trade opened within the fills takes its opening
 * fills' average.
 */
import type { Fill } from './protocol';

export interface Trip {
  coin: string;
  long: boolean;
  /** The most it held, in coins. */
  size: number;
  entry: number;
  exit: number;
  opened: number;
  closed: number;
  pnl: number;
  fee: number;
  /** The fills it took, oldest first. */
  fills: Fill[];
}

interface Run {
  long: boolean;
  /** Seen from flat: its opening fills' average is the entry. */
  fromFlat: boolean;
  size: number;
  openQty: number;
  openCost: number;
  closeQty: number;
  closeValue: number;
  pnl: number;
  fee: number;
  opened: number;
  fills: Fill[];
}

const EPS = 1e-9;

/** Each coin's closed trades, newest first. `held` is the position now, signed, by coin. */
export function roundTrips(fills: Fill[], held: (coin: string) => number): Trip[] {
  const byCoin = new Map<string, Fill[]>();
  for (const f of fills) byCoin.set(f.coin, [...(byCoin.get(f.coin) ?? []), f]);
  const out: Trip[] = [];
  for (const [coin, list] of byCoin) {
    const newest = [...list].sort((a, b) => b.time - a.time || b.tid - a.tid);
    // The position before each fill, worked back from now.
    const before = new Map<Fill, number>();
    let pos = held(coin);
    for (const f of newest) {
      pos -= f.buy ? f.size : -f.size;
      before.set(f, pos);
    }
    let run: Run | null = null;
    const start = (long: boolean, fromFlat: boolean, at: number): Run => ({ long, fromFlat, size: 0, openQty: 0, openCost: 0, closeQty: 0, closeValue: 0, pnl: 0, fee: 0, opened: at, fills: [] });
    const finish = (r: Run, at: number) => {
      if (!(r.closeQty > EPS)) return;
      const exit = r.closeValue / r.closeQty;
      // From the closed PnL: a long made (exit − entry) a coin, a short (entry − exit).
      const worked = r.long ? exit - r.pnl / r.closeQty : exit + r.pnl / r.closeQty;
      const entry = r.fromFlat && r.openQty > EPS ? r.openCost / r.openQty : worked;
      out.push({ coin, long: r.long, size: r.size, entry, exit, opened: r.opened, closed: at, pnl: r.pnl, fee: r.fee, fills: r.fills });
    };
    for (const f of [...newest].reverse()) {
      let p = before.get(f)!;
      const d = f.buy ? f.size : -f.size;
      if (Math.abs(p) < EPS) p = 0;
      // A position held from before the oldest fill: a trade already under way.
      if (!run && p !== 0) run = start(p > 0, false, f.time);
      const closing = p !== 0 && d > 0 !== p > 0 ? Math.min(Math.abs(d), Math.abs(p)) : 0;
      const opening = Math.abs(d) - closing;
      if (closing > EPS && run) {
        run.fills.push(f);
        run.closeQty += closing;
        run.closeValue += closing * f.price;
        run.pnl += f.pnl;
        run.fee += (f.fee * closing) / Math.abs(d);
        if (Math.abs(p + d) < EPS || opening > EPS) {
          finish(run, f.time);
          run = null;
        }
      }
      if (opening > EPS) {
        if (!run) run = start(d > 0, true, f.time);
        if (!run.fills.includes(f)) run.fills.push(f);
        run.openQty += opening;
        run.openCost += opening * f.price;
        run.fee += (f.fee * opening) / Math.abs(d);
      }
      if (run) run.size = Math.max(run.size, Math.abs(p + d));
    }
  }
  return out.sort((a, b) => b.closed - a.closed);
}

/** A trade's move on its price, its own way: +1% where a long's exit is 1% over its entry. */
export const moveOf = (t: { long: boolean; entry: number; exit: number }): number => (t.entry > 0 ? ((t.exit - t.entry) / t.entry) * (t.long ? 1 : -1) : 0);
