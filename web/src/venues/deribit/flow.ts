/**
 * Deribit: perpetuals. BTC and ETH sizes are dollars, the USDC ones coins; its
 * days start at 08:00 UTC, so a chart's day is folded from hours.
 *
 * Here: every trade and the order book (`FLOW`), for the DOM, the tape and
 * footprints.
 */
import { num, relay, type Json, type Protocol } from '../kit';
import { book } from '../kit-frames';

/**
 * Deribit: the whole book and then its changes, each naming the one before. On
 * `BTC-PERPETUAL` and `ETH-PERPETUAL` sizes are dollars; on the USDC ones, named
 * with an underscore, they are coins. They leave here as coins.
 */
function flowSocket(urls: string[]): Protocol {
  const coins = (name: unknown, price: number, amount: number) => (String(name).includes('_') ? amount : amount / price);
  return {
    urls,
    topic: (spec) => (spec.kind === 'book' ? `book.${spec.symbol}.100ms` : `trades.${spec.symbol}.100ms`),
    frames: (op, channels) => [{ jsonrpc: '2.0', id: 1, method: `public/${op}`, params: { channels } }],
    read(m, emit) {
      if (m.method !== 'subscription') return;
      const { channel, data } = m.params as { channel: string; data: Json & Json[] };
      if (channel.startsWith('trades.')) {
        for (const t of data) {
          const price = num(t.price);
          emit(channel, { kind: 'print', time: num(t.timestamp), price, qty: coins(t.instrument_name, price, num(t.amount)), buy: t.direction === 'buy' });
        }
      } else if (channel.startsWith('book.')) {
        const side = (rows: unknown) => (rows as [string, number, number][]).map(([, price, amount]) => [price, coins(data.instrument_name, price, amount)]);
        emit(channel, book(data.type === 'snapshot', side(data.bids), side(data.asks), { last: num(data.change_id), prev: data.prev_change_id === undefined ? undefined : num(data.prev_change_id) }));
      }
    },
    heartbeat: { jsonrpc: '2.0', id: 0, method: 'public/test' },
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'deribit-perp': () => flowSocket(['wss://www.deribit.com/ws/api/v2', ...relay('deribit-perp')]),
};
