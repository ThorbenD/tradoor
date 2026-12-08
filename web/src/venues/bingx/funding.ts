/**
 * BingX: spot and perpetuals. Its REST answers no page, so candles come through
 * the server's relay; every socket frame is gzipped.
 *
 * Here: a perpetual's funding history (`funding`), for the strategy tester.
 */
import { num, MOST_PAGES, type Funding } from '../kit';

/** A perpetual's funding settlements from `from` to `to` (lib/funding). */
export const funding: Funding = async (native, from, to, add, ask) => {
  // Newest first, a thousand a page, back from the end.
        let end = to;
  for (let page = 0; page < MOST_PAGES; page++) {
    const body = (await ask(`https://open-api.bingx.com/openApi/swap/v2/quote/fundingRate?native=${native}&startTime=${from}&endTime=${end}&limit=1000`, false)) as { data?: { fundingRate: string; fundingTime: number }[] };
    const list = Array.isArray(body.data) ? body.data : [];
    for (const f of list) add(f.fundingTime, f.fundingRate);
    if (list.length < 1000) break;
    end = Math.min(...list.map((f) => num(f.fundingTime))) - 1;
  }
};
