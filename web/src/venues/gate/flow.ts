/**
 * Gate: spot and USDT perpetuals. A perpetual's sizes are contracts
 * (`quanto_multiplier` coins each), turned into coins by the reader.
 *
 * Here: every trade and the order book (`FLOW`), for the DOM, the tape and
 * footprints.
 */
import { num, relay, type Json, type Protocol } from '../kit';
import { book } from '../kit-frames';

/**
 * Gate: the best hundred levels a side, whole, ten times a second. A spot trade
 * is one to a frame and names the side that took it; a perpetual's come in a
 * list, a negative size being a sale, and the last hundred seconds' arrive on
 * subscribing. A ping carries the time, and one without it goes unanswered.
 */
function flowSocket(urls: string[], side: 'spot' | 'futures'): Protocol {
  const now = () => Math.floor(Date.now() / 1000);
  const quotes = (rows: unknown) => (Array.isArray(rows) ? rows.map((r) => [(r as Json).p, (r as Json).s]) : rows);
  return {
    urls,
    topic: (spec) => `${side}.${spec.kind === 'book' ? 'order_book' : 'trades'}|${spec.symbol}`,
    frames: (event, topics) =>
      topics.map((t) => {
        const [channel, symbol] = t.split('|');
        return { time: now(), channel, event, payload: channel!.endsWith('book') ? [symbol, '100', side === 'spot' ? '100ms' : '0'] : [symbol] };
      }),
    read(m, emit) {
      const r = m.result as Json;
      if (m.event === 'update' && m.channel === 'spot.trades') {
        emit(`spot.trades|${r.currency_pair}`, { kind: 'print', time: Math.floor(num(r.create_time_ms)), price: num(r.price), qty: num(r.amount), buy: r.side === 'buy' });
      } else if (m.event === 'update' && m.channel === 'futures.trades' && Array.isArray(m.result)) {
        for (const t of m.result as Json[]) emit(`futures.trades|${t.contract}`, { kind: 'print', time: num(t.create_time_ms), price: num(t.price), qty: Math.abs(num(t.size)), buy: num(t.size) > 0 });
      } else if (m.event === 'update' && m.channel === 'spot.order_book') {
        emit(`spot.order_book|${r.s}`, book(true, r.bids, r.asks));
      } else if (m.event === 'all' && m.channel === 'futures.order_book') {
        emit(`futures.order_book|${r.contract}`, book(true, quotes(r.bids), quotes(r.asks)));
      }
    },
    get heartbeat() {
      return { time: now(), channel: `${side}.ping` };
    },
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'gate-spot': () => flowSocket(['wss://api.gateio.ws/ws/v4/', ...relay('gate-spot')], 'spot'),
  'gate-perp': () => flowSocket(['wss://fx-ws.gateio.ws/v4/ws/usdt', ...relay('gate-perp')], 'futures'),
};
