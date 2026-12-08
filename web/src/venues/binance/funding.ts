/**
 * Binance: spot and USDT perpetuals, the exchange this app was built around.
 * Its chart sockets and candle pages are still with the engine's own (streams,
 * history); what is here is what the other modules share (Aster speaks as it
 * does).
 *
 * Here: a perpetual's funding history (`funding`), for the strategy tester.
 */
import { num, MOST_PAGES, type Funding } from '../kit';

/** A perpetual's funding settlements from `from` to `to` (lib/funding). */
export const funding: Funding = async (native, from, to, add, ask) => {
  let start = from;
  for (let page = 0; page < MOST_PAGES && start <= to; page++) {
    const body = (await ask(`https://fapi.binance.com/fapi/v1/fundingRate?symbol=${native}&startTime=${start}&endTime=${to}&limit=1000`)) as { fundingTime: number; fundingRate: string }[];
    if (!Array.isArray(body) || body.length === 0) break;
    for (const f of body) add(f.fundingTime, f.fundingRate);
    start = num(body[body.length - 1]!.fundingTime) + 1;
    if (body.length < 1000) break;
  }
};
