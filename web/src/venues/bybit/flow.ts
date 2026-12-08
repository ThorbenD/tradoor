/**
 * Bybit: spot and USDT perpetuals.
 *
 * Here: every trade and the order book (`FLOW`), for the DOM, the tape and
 * footprints.
 */
import { num, relay, chunks, type Json, type Protocol } from '../kit';
import { book } from '../kit-frames';

/**
 * Bybit: the thousand best levels a side, a snapshot then changes every 200ms.
 * An update id of 1 is the exchange restarted, and is a snapshot too.
 */
function flowSocket(urls: string[]): Protocol {
  return {
    urls,
    topic: (spec) => (spec.kind === 'book' ? `orderbook.1000.${spec.symbol}` : `publicTrade.${spec.symbol}`),
    frames: (op, topics) => chunks(topics, 10).map((args) => ({ op, args, req_id: args.join(',') })),
    read(m, emit) {
      const topic = m.topic;
      if (typeof topic !== 'string') return;
      if (topic.startsWith('publicTrade.') && Array.isArray(m.data)) {
        for (const t of m.data as Json[]) emit(topic, { kind: 'print', time: num(t.T), price: num(t.p), qty: num(t.v), buy: t.S === 'Buy' });
      } else if (topic.startsWith('orderbook.') && m.data && typeof m.data === 'object') {
        const d = m.data as Json;
        emit(topic, book(m.type === 'snapshot' || d.u === 1, d.b, d.a));
      }
    },
    heartbeat: { op: 'ping' },
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'bybit-spot': () => flowSocket(['wss://stream.bybit.com/v5/public/spot', ...relay('bybit-spot')]),
  'bybit-perp': () => flowSocket(['wss://stream.bybit.com/v5/public/linear', ...relay('bybit-perp')]),
};
