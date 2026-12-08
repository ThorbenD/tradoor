/**
 * BloFin: perpetuals, speaking as OKX does with names of its own; sizes are
 * contracts.
 *
 * Here: a perpetual's funding history (`funding`), for the strategy tester.
 */
import { num, MOST_PAGES, type Funding } from '../kit';

/** A perpetual's funding settlements from `from` to `to` (lib/funding). */
export const funding: Funding = async (native, from, to, add, ask) => {
  // As OKX's: newest first, a hundred a page, back from `after`.
        let after = to + 1;
  for (let page = 0; page < MOST_PAGES; page++) {
    const body = (await ask(`https://openapi.blofin.com/api/v1/market/funding-rate-history?instId=${encodeURIComponent(native)}&after=${after}&limit=100`)) as { code?: string; data?: { fundingTime: string; fundingRate: string }[] };
    const list = body.code === '0' ? (body.data ?? []) : [];
    if (list.length === 0) break;
    for (const f of list) add(f.fundingTime, f.fundingRate);
    after = Math.min(...list.map((f) => num(f.fundingTime)));
    if (after <= from || list.length < 100) break;
  }
};
