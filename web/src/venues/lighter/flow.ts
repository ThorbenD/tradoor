/**
 * Lighter: perpetuals, each market a number.
 *
 * Here: every trade and the order book (`FLOW`), for the DOM, the tape and
 * footprints.
 */
import { num, relay, type Json, type Protocol } from '../kit';
import { book } from '../kit-frames';

/** Lighter: markets by number; asked with a slash, answered with a colon. */
function flowSocket(urls: string[]): Protocol {
  return {
    urls,
    topic: (spec) => `${spec.kind === 'book' ? 'order_book' : 'trade'}/${spec.symbol}`,
    frames: (type, topics) => topics.map((channel) => ({ type, channel })),
    read(m, emit) {
      const channel = typeof m.channel === 'string' ? m.channel.replace(':', '/') : '';
      const type = typeof m.type === 'string' ? m.type : '';
      if (channel.startsWith('trade/') && Array.isArray(m.trades)) {
        // The maker was the ask: the taker bought.
        for (const t of (m.trades as Json[]).slice().reverse()) emit(channel, { kind: 'print', time: num(t.timestamp), price: num(t.price), qty: num(t.size), buy: t.is_maker_ask === true });
      } else if (channel.startsWith('order_book/') && m.order_book && typeof m.order_book === 'object') {
        const d = m.order_book as Json;
        emit(channel, book(type.startsWith('subscribed'), d.bids, d.asks));
      }
    },
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  lighter: () => flowSocket(['wss://mainnet.zklighter.elliot.ai/stream', ...relay('lighter')]),
};
