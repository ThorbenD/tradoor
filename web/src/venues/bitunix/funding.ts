/**
 * Bitunix: perpetuals, sized in coins. Its REST answers no page, so candles
 * come through the server's relay.
 *
 * Here: a perpetual's funding history (`funding`), for the strategy tester.
 */
import { num, MOST_PAGES, type Funding } from '../kit';

/** A perpetual's funding settlements from `from` to `to` (lib/funding). */
export const funding: Funding = async (native, from, to, add, ask) => {
  // Newest first, a hundred a page, back from the end; through the server, as BingX's.
        let end = to;
  for (let page = 0; page < MOST_PAGES; page++) {
    const body = (await ask(`https://fapi.bitunix.com/api/v1/futures/market/get_funding_rate_history?native=${native}&endTime=${end}&limit=100`, false)) as { data?: { fundingRate: string; fundingTime: string }[] };
    const list = Array.isArray(body.data) ? body.data : [];
    for (const f of list) add(f.fundingTime, f.fundingRate);
    const oldest = Math.min(...list.map((f) => num(f.fundingTime)));
    if (list.length < 100 || oldest <= from) break;
    end = oldest - 1;
  }
};
