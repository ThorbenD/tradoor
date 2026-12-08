/**
 * Kraken: spot, and perpetuals on Kraken Futures.
 *
 * Here: its chart sockets (`CANDLES`) and candle pages (`rows`).
 */
import { INTERVALS, intervalName } from '../../engine/intervals';
import { type Venue } from '../../lib/markets';
import { num, relay, type Json, type Protocol, type Rows } from '../kit';
import { inRange } from '../kit-bars';

/** Kraken spot, v2: bars start at `interval_begin`. */
function spotCandles(urls: string[]): Protocol {
  return {
    urls,
    topic: (spec, venue) => (spec.kind === 'kline' ? `ohlc|${spec.symbol}|${intervalName(venue, spec.interval)}` : ''),
    frames: (method, topics) =>
      topics.map((t) => {
        const [channel, symbol, interval] = t.split('|');
        return { method, params: { channel, symbol: [symbol], interval: Number(interval) } };
      }),
    read(m, emit) {
      if (m.channel !== 'ohlc' || !Array.isArray(m.data)) return;
      for (const d of m.data as Json[]) {
        emit(`ohlc|${d.symbol}|${d.interval}`, { kind: 'kline', openTime: Date.parse(String(d.interval_begin)), open: num(d.open), high: num(d.high), low: num(d.low), close: num(d.close), volume: num(d.volume), lastTradeId: 0, closed: false });
      }
    },
    heartbeat: { method: 'ping' },
  };
}

/** Kraken Futures: candle feeds by length; a heartbeat feed keeps it open. */
function futuresCandles(urls: string[]): Protocol {
  return {
    urls,
    topic: (spec, venue) => (spec.kind === 'kline' ? `candles_trade_${intervalName(venue, spec.interval)}|${spec.symbol}` : ''),
    frames: (event, topics) =>
      topics.map((t) => {
        const [feed, product] = t.split('|');
        return { event, feed, product_ids: [product] };
      }),
    read(m, emit) {
      const feed = typeof m.feed === 'string' ? m.feed : '';
      if (feed.startsWith('candles_trade_') && m.candle && typeof m.candle === 'object') {
        const c = m.candle as Json;
        emit(`${feed.replace(/_snapshot$/, '')}|${m.product_id}`, { kind: 'kline', openTime: num(c.time), open: num(c.open), high: num(c.high), low: num(c.low), close: num(c.close), volume: num(c.volume), lastTradeId: 0, closed: false });
      }
    },
    open: [{ event: 'subscribe', feed: 'heartbeat' }],
  };
}

/** Chart sockets, by name. */
export const CANDLES: Record<string, () => Protocol> = {
  'kraken-spot': () => spotCandles(['wss://ws.kraken.com/v2', ...relay('kraken-spot')]),
  'kraken-perp': () => futuresCandles(['wss://futures.kraken.com/ws/v1', ...relay('kraken-perp')]),
};

/** Candle rows, oldest first, in coins (see kit's `Rows`). */
export const rows: Rows = async (venue, native, interval, range, limit, getJson, ms) => {
  const name = INTERVALS[venue as Venue]?.[interval] ?? interval;
  const end = range.end ?? Date.now();
  switch (venue) {    case 'kraken-spot': {
      // Only the latest 720 bars are served: paging back past them finds nothing.
      let url = `https://api.kraken.com/0/public/OHLC?pair=${encodeURIComponent(native)}&interval=${name}`;
      if (range.start !== undefined) url += `&since=${Math.floor(range.start / 1000) - 1}`;
      const body = (await getJson(url)) as { error?: string[]; result?: Record<string, unknown> };
      if (body.error?.length) throw new Error(body.error[0]);
      const rows = Object.entries(body.result ?? {}).find(([k]) => k !== 'last')?.[1] as (string | number)[][] | undefined;
      return inRange((rows ?? []).map((r) => [num(r[0]) * 1000, num(r[1]), num(r[2]), num(r[3]), num(r[4]), num(r[6])]), range);
    }
    case 'kraken-perp': {
      const from = range.start ?? end - limit * ms;
      const url = `https://futures.kraken.com/api/charts/v1/trade/${native}/${name}?from=${Math.floor(from / 1000)}&to=${Math.ceil(end / 1000)}`;
      const body = (await getJson(url)) as { candles?: { time: number; open: string; high: string; low: string; close: string; volume: string }[] };
      return inRange((body.candles ?? []).map((k) => [k.time, num(k.open), num(k.high), num(k.low), num(k.close), num(k.volume)]), range);
    }
    default:
      throw new Error(`no candle loader for ${venue}`);
  }
};
