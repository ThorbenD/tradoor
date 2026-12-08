/**
 * OKX: spot and USDT perpetuals. A swap's sizes are contracts (`ctVal` coins
 * each).
 *
 * Here: a perpetual's funding history (`funding`), for the strategy tester.
 */
import { num, MOST_PAGES, type Funding } from '../kit';

/** A perpetual's funding settlements from `from` to `to` (lib/funding). */
export const funding: Funding = async (native, from, to, add, ask) => {
  let after = to + 1;
  for (let page = 0; page < MOST_PAGES; page++) {
    const body = (await ask(`https://www.okx.com/api/v5/public/funding-rate-history?instId=${encodeURIComponent(native)}&after=${after}&limit=100`)) as { code?: string; data?: { fundingTime: string; realizedRate?: string; fundingRate: string }[] };
    const list = body.code === '0' ? (body.data ?? []) : [];
    if (list.length === 0) break;
    for (const f of list) add(f.fundingTime, f.realizedRate || f.fundingRate);
    after = Math.min(...list.map((f) => num(f.fundingTime)));
    if (after <= from || list.length < 100) break;
  }
};
