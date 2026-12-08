/**
 * HTX: spot and USDT perpetuals. Every socket frame is gzipped and every ping
 * must be answered; its days start at 16:00 UTC, so a chart's day is folded
 * from hours.
 *
 * Here: every trade and the order book (`FLOW`), for the DOM, the tape and
 * footprints.
 */
import { num, relay, type Json, type Protocol } from '../kit';
import { book, inOrder } from '../kit-frames';

/**
 * HTX: every frame gzipped, and a ping every few seconds that must be answered.
 * The best 150 levels a side, whole. A perpetual's `amount` is contracts, on a
 * trade as in the book, and `direction` is the side that took it.
 */
function flowSocket(urls: string[]): Protocol {
  return {
    urls,
    topic: (spec) => `market.${spec.symbol}.${spec.kind === 'book' ? 'depth.step0' : 'trade.detail'}`,
    frames: (op, topics) => topics.map((ch) => ({ [op === 'subscribe' ? 'sub' : 'unsub']: ch, id: ch })),
    reply: (m) => (m.ping ? { pong: m.ping } : null),
    inflate: inOrder(),
    read(m, emit) {
      const ch = m.ch;
      const t = m.tick as Json | undefined;
      if (typeof ch !== 'string' || !t) return;
      if (ch.endsWith('.trade.detail')) {
        for (const r of t.data as Json[]) emit(ch, { kind: 'print', time: num(r.ts), price: num(r.price), qty: num(r.amount), buy: r.direction === 'buy' });
      } else if (ch.endsWith('.depth.step0')) {
        emit(ch, book(true, t.bids, t.asks));
      }
    },
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'htx-spot': () => flowSocket(['wss://api.huobi.pro/ws', ...relay('htx-spot')]),
  'htx-perp': () => flowSocket(['wss://api.hbdm.com/linear-swap-ws', ...relay('htx-perp')]),
};
