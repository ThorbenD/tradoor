/**
 * Binance: spot and USDT perpetuals, the exchange this app was built around.
 * Its chart sockets and candle pages are still with the engine's own (streams,
 * history); what is here is what the other modules share (Aster speaks as it does).
 */
import { num, book, chunks, MOST_PAGES, type Protocol, type Funding } from './kit';

/**
 * Binance: aggregated trades, and the book's changes every 100ms — the book
 * itself comes from REST (lib/orderflow lines the two up). A futures change
 * names the one before it (`pu`); a spot change follows on from it (`U`).
 * Nothing at all is pushed for a quiet market, so the subscription list is
 * asked for now and then to show the socket is alive.
 */
export function flowSocket(urls: string[]): Protocol {
  let id = 0;
  return {
    urls,
    topic: (spec) => `${spec.symbol.toLowerCase()}@${spec.kind === 'book' ? 'depth@100ms' : 'aggTrade'}`,
    frames: (op, topics) => chunks(topics, 100).map((params) => ({ method: op.toUpperCase(), params, id: ++id })),
    read(m, emit) {
      const s = typeof m.s === 'string' ? m.s.toLowerCase() : '';
      if (m.e === 'aggTrade') {
        // `m`: the buyer was the maker, so the taker sold.
        emit(`${s}@aggTrade`, { kind: 'print', time: num(m.T), price: num(m.p), qty: num(m.q), buy: m.m === false });
      } else if (m.e === 'depthUpdate') {
        const first = num(m.U);
        emit(`${s}@depth@100ms`, book(false, m.b, m.a, { first, last: num(m.u), prev: m.pu === undefined ? first - 1 : num(m.pu) }));
      }
    },
    heartbeat: { method: 'LIST_SUBSCRIPTIONS', id: 0 },
  };
}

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
