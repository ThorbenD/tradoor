/**
 * Binance: spot and USDT perpetuals, the exchange this app was built around.
 * Its chart sockets and candle pages are still with the engine's own (streams,
 * history); what is here is what the other modules share (Aster speaks as it
 * does).
 *
 * Here: every trade and the order book (`FLOW`), for the DOM, the tape and
 * footprints.
 */
import { num, relay, chunks, type Protocol } from '../kit';
import { book } from '../kit-frames';

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'binance-spot': () => flowSocket(['wss://stream.binance.com:9443/ws', 'wss://data-stream.binance.vision/ws', ...relay('binance-spot')]),
  // Futures split their streams: trades on `market`, the book on `public`.
  'binance-perp': () => flowSocket(['wss://fstream.binance.com/market/ws', 'wss://fstream.binance.com/ws', ...relay('binance-perp')]),
  'binance-perp-book': () => flowSocket(['wss://fstream.binance.com/public/ws', 'wss://fstream.binance.com/ws', ...relay('binance-perp-book')]),
};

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
