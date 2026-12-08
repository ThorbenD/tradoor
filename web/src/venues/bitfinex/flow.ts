/**
 * Bitfinex: spot and perpetuals (`tBTCF0:USTF0`). Its candles answer no page,
 * so they come through the server's relay; a socket numbers its channels.
 *
 * Here: every trade and the order book (`FLOW`), for the DOM, the tape and
 * footprints.
 */
import { relay, type Protocol } from '../kit';
import { book, list } from '../kit-frames';

/**
 * Bitfinex numbers a subscription when it answers, and sends only that number
 * after. Every trade comes twice, `te` and then `tu`, and the last few, newest
 * first, on subscribing; a negative amount is a sale. A book row is `[price,
 * orders, amount]`: no orders is the level gone, and a negative amount an ask.
 */
function flowSocket(urls: string[]): Protocol {
  const topics = new Map<number, string>();
  const channels = new Map<string, number>();
  return {
    urls,
    topic: (spec) => `${spec.kind === 'book' ? 'book' : 'trades'}|${spec.symbol}`,
    frames: (op, list) =>
      list.flatMap((t): unknown[] => {
        const [channel, symbol] = t.split('|');
        if (op === 'subscribe') return [channel === 'book' ? { event: 'subscribe', channel, symbol, prec: 'P0', freq: 'F0', len: '100' } : { event: 'subscribe', channel, symbol }];
        const chanId = channels.get(t);
        return chanId === undefined ? [] : [{ event: 'unsubscribe', chanId }];
      }),
    read(m, emit) {
      if (!Array.isArray(m)) {
        if (m.event === 'subscribed') {
          const t = `${m.channel}|${m.symbol}`;
          topics.set(m.chanId as number, t);
          channels.set(t, m.chanId as number);
        }
        return;
      }
      const [chan, first, second] = m as unknown as [number, unknown, unknown];
      const topic = topics.get(chan);
      if (!topic) return;
      if (topic.startsWith('trades')) {
        const rows = (first === 'te' ? [second] : Array.isArray(first) && Array.isArray(first[0]) ? first.slice().reverse() : []) as number[][];
        for (const r of rows) emit(topic, { kind: 'print', time: r[1]!, price: r[3]!, qty: Math.abs(r[2]!), buy: r[2]! > 0 });
      } else if (Array.isArray(first)) {
        const whole = Array.isArray(first[0]);
        const rows = (whole ? first : [first]) as number[][];
        const side = (bids: boolean) => rows.filter((r) => r[2]! > 0 === bids).map((r) => [r[0], r[1] === 0 ? 0 : Math.abs(r[2]!)]);
        emit(topic, book(whole, side(true), side(false)));
      }
    },
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'bitfinex-spot': () => flowSocket(['wss://api-pub.bitfinex.com/ws/2', ...relay('bitfinex-spot')]),
  'bitfinex-perp': () => flowSocket(['wss://api-pub.bitfinex.com/ws/2', ...relay('bitfinex-perp')]),
};
