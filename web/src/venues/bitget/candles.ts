/**
 * Bitget: spot and USDT perpetuals.
 *
 * Here: its chart sockets (`CANDLES`) and candle pages (`rows`).
 */
import { INTERVALS } from '../../engine/intervals';
import { type Venue } from '../../lib/markets';
import { num, relay, chunks, type Json, type Protocol, type Rows } from '../kit';
import { inRange } from '../kit-bars';

/** Bitget's v2 public socket carries spot and futures, told apart by `instType`. */
function candleSocket(urls: string[]): Protocol {
  const kind = (venue: Venue) => (venue === 'bitget-perp' ? 'USDT-FUTURES' : 'SPOT');
  return {
    urls,
    topic: (spec, venue) => (spec.kind === 'kline' ? `${kind(venue)}|candle${INTERVALS['bitget-perp']![spec.interval] ?? spec.interval}|${spec.symbol}` : ''),
    frames: (op, topics) =>
      chunks(topics, 20).map((batch) => ({
        op,
        args: batch.map((t) => {
          const [instType, channel, instId] = t.split('|');
          return { instType, channel, instId };
        }),
      })),
    read(m, emit) {
      const arg = m.arg as Json | undefined;
      if (!arg || !Array.isArray(m.data)) return;
      const topic = `${arg.instType}|${arg.channel}|${arg.instId}`;
      for (const r of m.data as string[][]) emit(topic, { kind: 'kline', openTime: num(r[0]), open: num(r[1]), high: num(r[2]), low: num(r[3]), close: num(r[4]), volume: num(r[5]), lastTradeId: 0, closed: false });
    },
    heartbeat: 'ping',
  };
}

/** Chart sockets, by name. */
export const CANDLES: Record<string, () => Protocol> = {
  bitget: () => candleSocket(['wss://ws.bitget.com/v2/ws/public', ...relay('bitget')]),
};

/** Candle rows, oldest first, in coins (see kit's `Rows`). */
export const rows: Rows = async (venue, native, interval, range, limit, getJson, ms) => {
  const name = INTERVALS[venue as Venue]?.[interval] ?? interval;
  const end = range.end ?? Date.now();
  switch (venue) {    case 'bitget-spot':

    case 'bitget-perp': {
      const path = venue === 'bitget-perp' ? `mix/market/history-candles?productType=usdt-futures&` : 'spot/market/history-candles?';
      const url = `https://api.bitget.com/api/v2/${path}symbol=${native}&granularity=${name}&limit=${limit}&endTime=${end}`;
      const body = (await getJson(url)) as { code?: string; msg?: string; data?: string[][] };
      if (body.code !== '00000') throw new Error(body.msg || 'Bitget refused the candle request');
      return inRange((body.data ?? []).map((r) => [num(r[0]), num(r[1]), num(r[2]), num(r[3]), num(r[4]), num(r[5])]), range);
    }
    default:
      throw new Error(`no candle loader for ${venue}`);
  }
};
