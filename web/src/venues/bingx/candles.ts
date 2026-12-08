/**
 * BingX: spot and perpetuals. Its REST answers no page, so candles come through
 * the server's relay; every socket frame is gzipped.
 *
 * Here: its chart sockets (`CANDLES`) and candle pages (`rows`).
 */
import { num, relay, type Json, type Protocol, type Row, type Rows } from '../kit';
import { bar, inRange, byTime } from '../kit-bars';
import { inOrder } from '../kit-frames';

/** BingX spot's socket names for a bar length; its perpetuals use the chart's own. Spot's days start at 16:00 UTC, so it is not asked for those. */
const BINGX_SPOT_NAMES: Record<string, string> = { '1m': '1min', '5m': '5min', '15m': '15min', '30m': '30min', '1h': '60min', '2h': '2hour', '4h': '4hour' };

/**
 * BingX: gzip frames on both sockets. Its perpetuals say `Ping` as text and close a
 * socket that sends no `Pong` for half a minute, and one sent unasked every fifteen
 * seconds is taken; its spot pings with JSON and wants the same ping back as a pong.
 */
function candleSocket(urls: string[], spot: boolean): Protocol {
  return {
    urls,
    quiet: true,
    topic: (spec) => (spec.kind === 'kline' ? `${spec.symbol}@kline_${spot ? (BINGX_SPOT_NAMES[spec.interval] ?? spec.interval) : spec.interval}` : ''),
    frames: (op, topics) => topics.map((t) => ({ id: t, reqType: op === 'subscribe' ? 'sub' : 'unsub', dataType: t })),
    reply: (m) => (m.ping ? { pong: m.ping, time: m.time } : null),
    inflate: inOrder(),
    read(m, emit) {
      const topic = m.dataType;
      if (typeof topic !== 'string' || !topic.includes('@kline_')) return;
      // Spot sends a bar as `K` with its start as `t`; a perpetual a list, the start as `T`.
      const data = m.data as Json | Json[] | undefined;
      for (const k of spot ? [(data as Json | undefined)?.K as Json | undefined] : Array.isArray(data) ? data : []) {
        if (k) emit(topic, bar(num(spot ? k.t : k.T), k.o, k.h, k.l, k.c, num(k.v)));
      }
    },
    ...(spot ? {} : { heartbeat: 'Pong' }),
  };
}

/** Chart sockets, by name. */
export const CANDLES: Record<string, () => Protocol> = {
  'bingx-spot': () => candleSocket(['wss://open-api-ws.bingx.com/market', ...relay('bingx-spot')], true),
  'bingx-perp': () => candleSocket(['wss://open-api-swap.bingx.com/swap-market', ...relay('bingx-perp')], false),
};

/** Candle rows, oldest first, in coins (see kit's `Rows`). */
export const rows: Rows = async (venue, native, interval, range, limit, getJson, ms) => {
  const end = range.end ?? Date.now();
  switch (venue) {
    case 'bingx-perp': {
      // `limit` bars up to the end, newest first. Through the relay: BingX answers no page.
      const body = (await getJson(`https://open-api.bingx.com/openApi/swap/v3/quote/klines?symbol=${native}&interval=${interval}&limit=${limit}&endTime=${end}`)) as { data?: Json[]; msg?: string };
      if (!Array.isArray(body.data)) throw new Error(body.msg || 'BingX refused the candle request');
      return inRange(body.data.map((k): Row => [num(k.time), num(k.open), num(k.high), num(k.low), num(k.close), num(k.volume)]).sort((a, b) => a[0]! - b[0]!), range);
    }
    case 'bingx-spot':
      return byTime(range, limit, ms, async (from, to) => {
        // `[time, open, high, low, close, coins, close time, quote volume]`, newest first. Its
        // minute bars are kept a week: an older page answers with a message and no rows.
        const body = (await getJson(`https://open-api.bingx.com/openApi/spot/v2/market/kline?symbol=${native}&interval=${interval}&startTime=${from}&endTime=${to}&limit=${limit}`)) as { data?: unknown[][] };
        if (!Array.isArray(body.data)) return [];
        return inRange(body.data.map((r): Row => [num(r[0]), num(r[1]), num(r[2]), num(r[3]), num(r[4]), num(r[5])]).sort((a, b) => a[0]! - b[0]!), { start: from, end: to });
      });
    default:
      throw new Error(`no candle loader for ${venue}`);
  }
};
