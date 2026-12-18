/**
 * What an open position has already made or lost: its partial closes, the fees of every fill since it
 * opened (from flat, or flipped), and the funding it has paid or taken. Read from the fills the
 * exchange gives, newest first, worked back from the position now; fills older than those given are
 * not counted (`whole` says whether the opening was found).
 */
import type { Fill, FundingPay } from './protocol';

export interface Realized {
  /** Closes less fees plus funding. */
  total: number;
  /** The partial closes' PnL, before fees. */
  closes: number;
  /** Fees paid (a rebate below zero). */
  fees: number;
  funding: number;
  /** The fill that opened the position was among those read. */
  whole: boolean;
}

const EPS = 1e-9;

/** `size` is the position now, signed; `funding` taken above zero, paid below. */
export function realizedOf(fills: Fill[], coin: string, size: number, funding: number): Realized {
  const newest = fills.filter((f) => f.coin === coin).sort((a, b) => b.time - a.time || b.tid - a.tid);
  let pos = size, closes = 0, fees = 0, whole = false;
  for (const f of newest) {
    const before = pos - (f.buy ? f.size : -f.size);
    if (Math.abs(before) < EPS || Math.sign(before) !== Math.sign(size)) {
      // The fill that opened it: from flat all its fee is this position's; flipped, only the share that opened
      // it (its PnL closed the one before).
      const opening = Math.abs(before) < EPS ? 1 : Math.abs(pos) / f.size;
      fees += f.fee * Math.min(1, opening);
      whole = true;
      break;
    }
    closes += f.pnl;
    fees += f.fee;
    pos = before;
  }
  return { total: closes - fees + funding, closes, fees, funding, whole };
}

/** What a trade paid or took in funding while it was open: its coin's payments from its opening to its closing. */
export const fundingWhileOpen = (pays: FundingPay[], t: { coin: string; opened: number; closed: number }): number =>
  pays.reduce((s, f) => (f.coin === t.coin && f.time >= t.opened && f.time <= t.closed ? s + f.amount : s), 0);
