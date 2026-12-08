/**
 * Bitget: spot and USDT perpetuals.
 *
 * Here: every trade and the order book (`FLOW`), for the DOM, the tape and
 * footprints.
 */
import { type Venue } from '../../lib/markets';
import { num, relay, chunks, type Json, type Protocol } from '../kit';
import { book } from '../kit-frames';

/** Bitget: every level, a snapshot then changes; spot and futures on one socket. */
function flowSocket(urls: string[]): Protocol {
  const kind = (venue: Venue) => (venue === 'bitget-perp' ? 'USDT-FUTURES' : 'SPOT');
  return {
    urls,
    topic: (spec, venue) => `${kind(venue)}|${spec.kind === 'book' ? 'books' : 'trade'}|${spec.symbol}`,
    frames: (op, topics) =>
      chunks(topics, 20).map((batch) => ({
        op,
        args: batch.map((t) => {
          const [instType, channel, instId] = t.split('|');
          return { instType, channel, instId };
        }),
      })),
    read(m, emit) {
      const arg = m.arg as Json | undefined;
      if (!arg || !Array.isArray(m.data)) return;
      const topic = `${arg.instType}|${arg.channel}|${arg.instId}`;
      if (arg.channel === 'trade') {
        // Newest first, the snapshot on subscribing as much as the rest.
        for (const t of (m.data as Json[]).slice().reverse()) emit(topic, { kind: 'print', time: num(t.ts), price: num(t.price), qty: num(t.size), buy: t.side === 'buy' });
      } else if (arg.channel === 'books') {
        const d = (m.data as Json[])[0];
        if (d) emit(topic, book(m.action === 'snapshot', d.bids, d.asks));
      }
    },
    heartbeat: 'ping',
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  bitget: () => flowSocket(['wss://ws.bitget.com/v2/ws/public', ...relay('bitget')]),
};
