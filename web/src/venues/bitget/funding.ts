/**
 * Bitget: spot and USDT perpetuals.
 *
 * Here: a perpetual's funding history (`funding`), for the strategy tester.
 */
import { num, MOST_PAGES, type Funding } from '../kit';

/** A perpetual's funding settlements from `from` to `to` (lib/funding). */
export const funding: Funding = async (native, from, to, add, ask) => {
  for (let page = 1; page <= MOST_PAGES; page++) {
    const body = (await ask(`https://api.bitget.com/api/v2/mix/market/history-fund-rate?native=${native}&productType=usdt-futures&pageSize=100&pageNo=${page}`)) as { code?: string; data?: { fundingRate: string; fundingTime: string }[] };
    const list = body.code === '00000' ? (body.data ?? []) : [];
    if (list.length === 0) break;
    for (const f of list) add(f.fundingTime, f.fundingRate);
    if (Math.min(...list.map((f) => num(f.fundingTime))) <= from || list.length < 100) break;
  }
};
