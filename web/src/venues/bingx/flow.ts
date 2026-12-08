/**
 * BingX: spot and perpetuals. Its REST answers no page, so candles come through
 * the server's relay; every socket frame is gzipped.
 *
 * Here: every trade and the order book (`FLOW`), for the DOM, the tape and
 * footprints.
 */
import { num, relay, type Json, type Protocol } from '../kit';
import { book, inOrder } from '../kit-frames';

/**
 * BingX: the best hundred levels a side, whole, a few times a second (spot's asks
 * highest first). A perpetual's trades come in a list, a spot pair's one at a time;
 * `m` marks a sale. Frames are gzipped; the perpetuals' socket wants a `Pong` now and
 * then (see venue-pack), spot's ping is answered with itself.
 */
function flowSocket(urls: string[], spot: boolean): Protocol {
  return {
    urls,
    quiet: true,
    topic: (spec) => `${spec.symbol}@${spec.kind === 'book' ? (spot ? 'depth100' : 'depth100@100ms') : 'trade'}`,
    frames: (op, topics) => topics.map((t) => ({ id: t, reqType: op === 'subscribe' ? 'sub' : 'unsub', dataType: t })),
    reply: (m) => (m.ping ? { pong: m.ping, time: m.time } : null),
    inflate: inOrder(),
    read(m, emit) {
      const topic = m.dataType;
      const d = m.data as Json | Json[] | undefined;
      if (typeof topic !== 'string' || !d) return;
      if (topic.endsWith('@trade')) {
        for (const t of Array.isArray(d) ? d : [d]) emit(topic, { kind: 'print', time: num(t.T), price: num(t.p), qty: num(t.q), buy: t.m !== true });
      } else if (topic.includes('@depth') && !Array.isArray(d)) {
        emit(topic, book(true, d.bids, d.asks));
      }
    },
    ...(spot ? {} : { heartbeat: 'Pong' }),
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'bingx-spot': () => flowSocket(['wss://open-api-ws.bingx.com/market', ...relay('bingx-spot')], true),
  'bingx-perp': () => flowSocket(['wss://open-api-swap.bingx.com/swap-market', ...relay('bingx-perp')], false),
};
