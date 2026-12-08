/**
 * Bybit: spot and USDT perpetuals.
 *
 * Here: its chart sockets (`CANDLES`) and candle pages (`rows`).
 */
import { num, relay, chunks, type Json, type Protocol, type Rows } from '../kit';
import { list } from '../kit-frames';

/** Bybit's names for a bar length. */
export const BYBIT_INTERVAL: Record<string, string> = {
  '1m': '1', '5m': '5', '15m': '15', '30m': '30',
  '1h': '60', '2h': '120', '4h': '240', '6h': '360', '12h': '720',
  '1d': 'D', '1w': 'W', '1M': 'M',
};

/**
 * Bybit: a ping every 15 seconds against its 20-second idle timeout. Trades are
 * not folded — its trade ids are strings that cannot be compared with a kline,
 * and its kline already pushes often.
 */
function candleSocket(urls: string[]): Protocol {
  return {
    urls,
    topic(spec) {
      if (spec.kind === 'kline') return `kline.${BYBIT_INTERVAL[spec.interval] ?? spec.interval}.${spec.symbol}`;
      return `${spec.kind === 'liquidations' ? 'allLiquidation' : 'publicTrade'}.${spec.symbol}`;
    },
    // Spot accepts at most ten topics a frame. The id carries the batch back:
    // Bybit refuses the whole frame over one bad topic and names only that one.
    frames: (op, topics) => chunks(topics, 10).map((args) => ({ op, args, req_id: args.join(',') })),
    refused(m) {
      if (m.op !== 'subscribe' || m.success !== false) return null;
      const named = /topic:([^\s,]+)/.exec(String(m.ret_msg ?? ''));
      return { bad: named?.[1] ?? '', batch: typeof m.req_id === 'string' && m.req_id !== '' ? m.req_id.split(',') : [] };
    },
    read(m, emit) {
      const topic = m.topic;
      if (typeof topic !== 'string') return;
      if (topic.startsWith('kline.') && Array.isArray(m.data)) {
        for (const k of m.data as Json[]) {
          // No trades are folded here, so every kline is taken whole: id 0.
          emit(topic, { kind: 'kline', openTime: num(k.start), open: num(k.open), high: num(k.high), low: num(k.low), close: num(k.close), volume: num(k.volume), lastTradeId: 0, closed: k.confirm === true });
        }
      } else if (topic.startsWith('allLiquidation.') && Array.isArray(m.data)) {
        for (const l of m.data as Json[]) {
          // Bybit reports the POSITION side: Buy means a long was liquidated.
          emit(topic, { kind: 'liquidation', time: num(l.T), price: num(l.p), qty: num(l.v), long: l.S === 'Buy' });
        }
      }
    },
    heartbeat: { op: 'ping' },
  };
}

/** Chart sockets, by name. */
export const CANDLES: Record<string, () => Protocol> = {
  'bybit-spot': () => candleSocket(['wss://stream.bybit.com/v5/public/spot', ...relay('bybit-spot')]),
  'bybit-perp': () => candleSocket(['wss://stream.bybit.com/v5/public/linear', ...relay('bybit-perp')]),
};

/** Candle rows, oldest first (see kit's `Rows`). */
export const rows: Rows = async (venue, native, interval, range, limit, getJson) => {
  const category = venue === 'bybit-perp' ? 'linear' : 'spot';
  let url = `https://api.bybit.com/v5/market/kline?category=${category}&symbol=${native}&interval=${BYBIT_INTERVAL[interval] ?? interval}&limit=${limit}`;
  if (range.start !== undefined) url += `&start=${range.start}`;
  if (range.end !== undefined) url += `&end=${range.end}`;
  const body = (await getJson(url)) as { retCode?: number; retMsg?: string; result?: { list?: string[][] } };
  if (body.retCode !== 0) throw new Error(body.retMsg || 'Bybit refused the kline request');
  // Newest first on Bybit.
  return (body.result?.list ?? []).map((r) => r.slice(0, 6).map(Number)).reverse();
};
