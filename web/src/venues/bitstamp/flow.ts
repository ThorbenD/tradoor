/**
 * Bitstamp: spot and perpetuals. Its socket streams no candles, only trades, so
 * the forming bar is asked for now and then (kit's `barAsker`).
 *
 * Here: every trade and the order book (`FLOW`), for the DOM, the tape and
 * footprints.
 */
import { num, relay, type Json, type Protocol } from '../kit';
import { book } from '../kit-frames';

/**
 * Bitstamp: the best hundred levels a side, whole, ten times a second. `type` is
 * the side that took a trade, 0 a buy. Spot's `timestamp` is in seconds and a
 * perpetual's in milliseconds, so the time is read from `microtimestamp`.
 */
function flowSocket(urls: string[]): Protocol {
  return {
    urls,
    topic: (spec) => `${spec.kind === 'book' ? 'order_book_' : 'live_trades_'}${spec.symbol}`,
    frames: (op, topics) => topics.map((channel) => ({ event: `bts:${op}`, data: { channel } })),
    read(m, emit) {
      const channel = String(m.channel);
      const d = m.data as Json;
      if (m.event === 'trade') {
        emit(channel, { kind: 'print', time: Math.floor(num(d.microtimestamp) / 1000), price: num(d.price), qty: num(d.amount), buy: d.type === 0 });
      } else if (m.event === 'data' && channel.startsWith('order_book_')) {
        emit(channel, book(true, d.bids, d.asks));
      }
    },
    heartbeat: { event: 'bts:heartbeat' },
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'bitstamp-spot': () => flowSocket(['wss://ws.bitstamp.net', ...relay('bitstamp-spot')]),
  'bitstamp-perp': () => flowSocket(['wss://ws.bitstamp.net', ...relay('bitstamp-perp')]),
};
