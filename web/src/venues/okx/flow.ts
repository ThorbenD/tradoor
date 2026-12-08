/**
 * OKX: spot and USDT perpetuals. A swap's sizes are contracts (`ctVal` coins
 * each).
 *
 * Here: every trade and the order book (`FLOW`), for the DOM, the tape and
 * footprints.
 */
import { num, relay, chunks, type Json, type Protocol } from '../kit';
import { book } from '../kit-frames';

/** OKX: 400 levels a side, each change numbering the one before it. */
function flowSocket(urls: string[]): Protocol {
  return {
    urls,
    topic: (spec) => `${spec.kind === 'book' ? 'books' : 'trades'}|${spec.symbol}`,
    frames: (op, topics) => chunks(topics, 20).map((batch) => ({ op, args: batch.map((t) => ({ channel: t.split('|')[0], instId: t.split('|')[1] })) })),
    read(m, emit) {
      const arg = m.arg as Json | undefined;
      if (!arg || !Array.isArray(m.data)) return;
      const topic = `${arg.channel}|${arg.instId}`;
      if (arg.channel === 'trades') {
        for (const t of m.data as Json[]) emit(topic, { kind: 'print', time: num(t.ts), price: num(t.px), qty: num(t.sz), buy: t.side === 'buy' });
      } else if (arg.channel === 'books') {
        const d = (m.data as Json[])[0];
        if (!d) return;
        const reset = m.action === 'snapshot';
        emit(topic, book(reset, d.bids, d.asks, { last: num(d.seqId), prev: reset ? undefined : num(d.prevSeqId) }));
      }
    },
    heartbeat: 'ping',
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'okx-public': () => flowSocket(['wss://ws.okx.com/ws/v5/public', ...relay('okx-public')]),
};
