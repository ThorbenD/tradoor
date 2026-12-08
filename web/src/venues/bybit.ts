/**
 * Bybit: spot and USDT perpetuals. Its chart sockets and candle pages are still with the engine's own (streams, history).
 */
import { num, MOST_PAGES, type Funding } from './kit';

/** A perpetual's funding settlements from `from` to `to` (lib/funding). */
export const funding: Funding = async (native, from, to, add, ask) => {
  let end = to;
  for (let page = 0; page < MOST_PAGES && end >= from; page++) {
    const body = (await ask(`https://api.bybit.com/v5/market/funding/history?category=linear&symbol=${native}&startTime=${from}&endTime=${end}&limit=200`)) as { retCode?: number; result?: { list?: { fundingRate: string; fundingRateTimestamp: string }[] } };
    const list = body.retCode === 0 ? (body.result?.list ?? []) : [];
    if (list.length === 0) break;
    for (const f of list) add(f.fundingRateTimestamp, f.fundingRate);
    end = Math.min(...list.map((f) => num(f.fundingRateTimestamp))) - 1;
    if (list.length < 200) break;
  }
};
