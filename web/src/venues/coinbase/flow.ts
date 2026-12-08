/**
 * Coinbase: spot. Its socket streams no candles, only matches, so the forming
 * bar is asked for now and then (kit's `barAsker`).
 *
 * Here: every trade and the order book (`FLOW`), for the DOM, the tape and
 * footprints.
 */
import { num, relay, type Protocol } from '../kit';
import { book } from '../kit-frames';

/**
 * Coinbase: `side` on a match is the maker's, so the taker went the other way.
 * `level2` wants a key, and `level2_batch` does not: the whole book once, which
 * can be a megabyte, then its changes. One product's heartbeat keeps a quiet
 * socket from looking dead.
 */
function flowSocket(urls: string[]): Protocol {
  return {
    urls,
    topic: (spec) => `${spec.kind === 'book' ? 'level2_batch' : 'matches'}|${spec.symbol}`,
    frames: (type, topics) =>
      topics.map((t) => {
        const [channel, product] = t.split('|');
        return { type, product_ids: [product], channels: [channel] };
      }),
    read(m, emit) {
      if (m.type === 'match') {
        emit(`matches|${m.product_id}`, { kind: 'print', time: Date.parse(String(m.time)), price: num(m.price), qty: num(m.size), buy: m.side === 'sell' });
      } else if (m.type === 'snapshot') {
        emit(`level2_batch|${m.product_id}`, book(true, m.bids, m.asks));
      } else if (m.type === 'l2update') {
        const side = (name: string) => (m.changes as string[][]).filter((c) => c[0] === name).map((c) => [c[1], c[2]]);
        emit(`level2_batch|${m.product_id}`, book(false, side('buy'), side('sell')));
      }
    },
    open: [{ type: 'subscribe', product_ids: ['BTC-USD'], channels: ['heartbeat'] }],
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'coinbase-spot': () => flowSocket(['wss://ws-feed.exchange.coinbase.com', ...relay('coinbase-spot')]),
};
