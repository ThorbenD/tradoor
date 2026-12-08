/**
 * Hyperliquid: perpetuals, and trade.xyz's stocks and indices. Its API takes POSTed JSON alone. Its chart sockets and candle pages are still with the engine's own (streams-more, history-venues).
 */
import { num, MOST_PAGES, type Funding } from './kit';

async function postInfo(body: unknown): Promise<unknown> {
  const res = await fetch('https://api.hyperliquid.xyz/info', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });
  if (!res.ok) throw new Error(`api.hyperliquid.xyz answered ${res.status}`);
  return res.json();
}

/** A perpetual's funding settlements from `from` to `to` (lib/funding). */
export const funding: Funding = async (native, from, to, add, ask) => {
  let start = from;
  for (let page = 0; page < MOST_PAGES * 3 && start <= to; page++) {
    const body = (await postInfo({ type: 'fundingHistory', native, startTime: start, endTime: to })) as { time: number; fundingRate: string }[];
    if (!Array.isArray(body) || body.length === 0) break;
    for (const f of body) add(f.time, f.fundingRate);
    start = num(body[body.length - 1]!.time) + 1;
    if (body.length < 500) break;
  }
};
