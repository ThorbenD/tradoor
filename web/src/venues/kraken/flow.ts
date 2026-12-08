/**
 * Kraken: spot, and perpetuals on Kraken Futures.
 *
 * Here: every trade and the order book (`FLOW`), for the DOM, the tape and
 * footprints.
 */
import { num, relay, type Json, type Protocol } from '../kit';
import { book } from '../kit-frames';

/** Kraken spot, v2: a thousand levels a side; trades with an ISO time. */
function spotFlow(urls: string[]): Protocol {
  return {
    urls,
    topic: (spec) => `${spec.kind === 'book' ? 'book' : 'trade'}|${spec.symbol}`,
    frames: (method, topics) =>
      topics.map((t) => {
        const [channel, symbol] = t.split('|');
        return { method, params: channel === 'book' ? { channel, symbol: [symbol], depth: 1000 } : { channel, symbol: [symbol] } };
      }),
    read(m, emit) {
      if (!Array.isArray(m.data)) return;
      for (const d of m.data as Json[]) {
        if (m.channel === 'trade') emit(`trade|${d.symbol}`, { kind: 'print', time: Date.parse(String(d.timestamp)), price: num(d.price), qty: num(d.qty), buy: d.side === 'buy' });
        else if (m.channel === 'book') emit(`book|${d.symbol}`, book(m.type === 'snapshot', d.bids, d.asks));
      }
    },
    heartbeat: { method: 'ping' },
  };
}

/** Kraken Futures: the whole book, then each level as it changes, one a frame. */
function futuresFlow(urls: string[]): Protocol {
  return {
    urls,
    topic: (spec) => `${spec.kind === 'book' ? 'book' : 'trade'}|${spec.symbol}`,
    frames: (event, topics) =>
      topics.map((t) => {
        const [feed, product] = t.split('|');
        return { event, feed, product_ids: [product] };
      }),
    read(m, emit) {
      const feed = m.feed;
      const print = (t: Json) => emit(`trade|${m.product_id}`, { kind: 'print', time: num(t.time), price: num(t.price), qty: num(t.qty), buy: t.side === 'buy' });
      if (feed === 'trade') print(m);
      else if (feed === 'trade_snapshot' && Array.isArray(m.trades)) for (const t of (m.trades as Json[]).slice().reverse()) print(t);
      else if (feed === 'book_snapshot') emit(`book|${m.product_id}`, book(true, m.bids, m.asks));
      else if (feed === 'book') {
        const level = [[m.price, m.qty]];
        emit(`book|${m.product_id}`, m.side === 'buy' ? book(false, level, []) : book(false, [], level));
      }
    },
    open: [{ event: 'subscribe', feed: 'heartbeat' }],
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'kraken-spot': () => spotFlow(['wss://ws.kraken.com/v2', ...relay('kraken-spot')]),
  'kraken-perp': () => futuresFlow(['wss://futures.kraken.com/ws/v1', ...relay('kraken-perp')]),
};
