/**
 * Binance: spot and USDT perpetuals, the exchange this app was built around.
 * Its chart sockets and candle pages are still with the engine's own (streams,
 * history); what is here is what the other modules share (Aster speaks as it
 * does).
 *
 * Here: its chart sockets (`CANDLES`) and candle pages (`rows`).
 */
import { num, relay, chunks, type Ask, type Json, type Protocol, type Rows } from '../kit';

/**
 * Binance: a bare `/ws` socket and SUBSCRIBE frames. Streams named in the URL
 * path are silently dropped on some networks — the handshake succeeds and
 * nothing is pushed — while a SUBSCRIBE on the bare path is not.
 */
function candleSocket(urls: string[]): Protocol {
  let id = 0;
  return {
    urls,
    topic(spec) {
      const s = spec.symbol.toLowerCase();
      if (spec.kind === 'kline') return `${s}@kline_${spec.interval}`;
      return `${s}@${spec.kind === 'trades' ? 'aggTrade' : 'forceOrder'}`;
    },
    // Every frame counts against a five-a-second limit, so topics travel in batches.
    frames: (op, topics) => chunks(topics, 100).map((params) => ({ method: op.toUpperCase(), params, id: ++id })),
    read(m, emit) {
      const s = typeof m.s === 'string' ? m.s.toLowerCase() : '';
      if (m.e === 'kline' && m.k && typeof m.k === 'object') {
        const k = m.k as Json;
        emit(`${s}@kline_${k.i}`, {
          kind: 'kline',
          openTime: num(k.t),
          open: num(k.o),
          high: num(k.h),
          low: num(k.l),
          close: num(k.c),
          volume: num(k.v),
          buy: num(k.V),
          lastTradeId: typeof k.L === 'number' ? k.L : -1,
          closed: k.x === true,
        });
      } else if (m.e === 'aggTrade') {
        emit(`${s}@aggTrade`, { kind: 'trade', time: num(m.T), price: num(m.p), qty: num(m.q), lastTradeId: typeof m.l === 'number' ? m.l : -1 });
      } else if (m.e === 'forceOrder' && m.o && typeof m.o === 'object') {
        const o = m.o as Json;
        // `p` is the order's limit price, set through the book so the position
        // is certain to close — a percent or more off the market. `ap` is what
        // it actually filled at, which is where the hit belongs on the chart.
        const filled = num(o.ap);
        // A forced SELL closes a long position.
        emit(`${String(o.s ?? '').toLowerCase()}@forceOrder`, {
          kind: 'liquidation',
          time: num(o.T),
          price: filled > 0 ? filled : num(o.p),
          qty: num(o.q),
          long: o.S === 'SELL',
        });
      }
    },
  };
}

/**
 * Chart sockets, by name. Its USD-M futures split their streams: trades and
 * candles on `market`, the book on `public`; the bare `/ws` takes everything.
 */
export const CANDLES: Record<string, () => Protocol> = {
  'binance-spot': () => candleSocket(['wss://stream.binance.com:9443/ws', 'wss://data-stream.binance.vision/ws', ...relay('binance-spot')]),
  'binance-perp': () => candleSocket(['wss://fstream.binance.com/market/ws', 'wss://fstream.binance.com/ws', ...relay('binance-perp')]),
};

const SPOT_HOSTS = ['https://api.binance.com', 'https://data-api.binance.vision'];

let spotHost = 0;

/** api.binance.com is unreachable from some networks; its market-data mirror is not. */
async function spot(query: string, getJson: Ask): Promise<unknown> {
  for (let i = 0; ; i += 1) {
    const index = (spotHost + i) % SPOT_HOSTS.length;
    try {
      const body = await getJson(SPOT_HOSTS[index]! + query);
      spotHost = index;
      return body;
    } catch (e) {
      if (!(e instanceof TypeError) || i >= SPOT_HOSTS.length - 1) throw e;
    }
  }
}

/** Candle rows, oldest first, the takers' volume with them (see kit's `Rows`). */
export const rows: Rows = async (venue, native, interval, range, limit, getJson) => {
  const path = venue === 'binance-perp' ? '/fapi/v1/klines' : '/api/v3/klines';
  let query = `${path}?symbol=${native}&interval=${interval}&limit=${limit}`;
  if (range.start !== undefined) query += `&startTime=${range.start}`;
  if (range.end !== undefined) query += `&endTime=${range.end}`;
  const body = venue === 'binance-perp' ? await getJson(`https://fapi.binance.com${query}`) : await spot(query, getJson);
  if (!Array.isArray(body)) throw new Error('Binance sent an unexpected kline response');
  return (body as unknown[][]).map((r) => [Number(r[0]), Number(r[1]), Number(r[2]), Number(r[3]), Number(r[4]), Number(r[5]), Number(r[9])]);
};
