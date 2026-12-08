/**
 * Aster: spot and perpetuals, speaking as Binance does on every socket and in
 * every answer.
 *
 * Here: its chart sockets (`CANDLES`) and candle pages (`rows`).
 */
import { num, relay, type Json, type Protocol, type Rows, type StreamMsg } from '../kit';
import { bar } from '../kit-bars';

/** Aster: Binance's stream, except that nothing is pushed for a quiet market, so the subscriptions are asked for to show the socket is up. */
function candleSocket(urls: string[]): Protocol {
  let id = 0;
  return {
    urls,
    quiet: true,
    topic: (spec) => (spec.kind === 'kline' ? `${spec.symbol.toLowerCase()}@kline_${spec.interval}` : ''),
    frames: (op, topics) => [{ method: op.toUpperCase(), params: topics, id: ++id }],
    read(m, emit) {
      if (m.e !== 'kline' || !m.k) return;
      const k = m.k as Json;
      emit(`${String(m.s).toLowerCase()}@kline_${k.i}`, { ...bar(num(k.t), k.o, k.h, k.l, k.c, num(k.v), k.x === true), buy: num(k.V) } as StreamMsg);
    },
    heartbeat: { method: 'LIST_SUBSCRIPTIONS', id: 0 },
  };
}

/** Chart sockets, by name. */
export const CANDLES: Record<string, () => Protocol> = {
  'aster-spot': () => candleSocket(['wss://sstream.asterdex.com/ws', ...relay('aster-spot')]),
  'aster-perp': () => candleSocket(['wss://fstream.asterdex.com/ws', ...relay('aster-perp')]),
};

/** Candle rows, oldest first, in coins (see kit's `Rows`). */
export const rows: Rows = async (venue, native, interval, range, limit, getJson, ms) => {
  switch (venue) {
    case 'aster-spot':
    case 'aster-perp': {
      let url = venue === 'aster-perp' ? 'https://fapi.asterdex.com/fapi/v1/klines' : 'https://sapi.asterdex.com/api/v1/klines';
      url += `?symbol=${native}&interval=${interval}&limit=${limit}`;
      if (range.start !== undefined) url += `&startTime=${range.start}`;
      if (range.end !== undefined) url += `&endTime=${range.end}`;
      // Binance's rows, the takers' volume with them.
      return ((await getJson(url)) as unknown[][]).map((r) => [num(r[0]), num(r[1]), num(r[2]), num(r[3]), num(r[4]), num(r[5]), num(r[9])]);
    }
    default:
      throw new Error(`no candle loader for ${venue}`);
  }
};
