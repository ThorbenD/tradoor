/**
 * BloFin: perpetuals, speaking as OKX does with names of its own; sizes are
 * contracts.
 *
 * Here: every trade and the order book (`FLOW`), for the DOM, the tape and
 * footprints.
 */
import { num, relay, type Json, type Protocol } from '../kit';
import { book } from '../kit-frames';

/**
 * BloFin: OKX's frames with names of its own. Every level, a snapshot then changes,
 * each change naming the one before it; sizes are contracts, as on a trade.
 */
function flowSocket(urls: string[]): Protocol {
  return {
    urls,
    topic: (spec) => `${spec.kind === 'book' ? 'books' : 'trades'}|${spec.symbol}`,
    frames: (op, topics) => [{ op, args: topics.map((t) => ({ channel: t.split('|')[0], instId: t.split('|')[1] })) }],
    read(m, emit) {
      const arg = m.arg as Json | undefined;
      if (!arg) return;
      const topic = `${arg.channel}|${arg.instId}`;
      if (arg.channel === 'trades' && Array.isArray(m.data)) {
        for (const t of m.data as Json[]) emit(topic, { kind: 'print', time: num(t.ts), price: num(t.price), qty: num(t.size), buy: t.side === 'buy' });
      } else if (arg.channel === 'books' && m.data && typeof m.data === 'object') {
        const d = m.data as Json;
        const reset = m.action === 'snapshot';
        emit(topic, book(reset, d.bids, d.asks, { last: num(d.seqId), prev: reset ? undefined : num(d.prevSeqId) }));
      }
    },
    heartbeat: 'ping',
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'blofin-perp': () => flowSocket(['wss://openapi.blofin.com/ws/public', ...relay('blofin-perp')]),
};
