/**
 * OKX: spot and USDT perpetuals. A swap's sizes are contracts (`ctVal` coins
 * each).
 *
 * Here: its chart sockets (`CANDLES`) and candle pages (`rows`).
 */
import { INTERVALS, intervalName } from '../../engine/intervals';
import { type Venue } from '../../lib/markets';
import { num, relay, chunks, type Json, type Protocol, type Rows } from '../kit';
import { bar } from '../kit-bars';

/**
 * OKX puts candles on its `business` socket, spot and swaps alike. Rows are
 * `[ts, o, h, l, c, vol, volCcy, volCcyQuote, confirm]`, and a swap's `vol` is
 * contracts, so its `volCcy` is taken.
 */
function candleSocket(urls: string[]): Protocol {
  return {
    urls,
    topic: (spec, venue) => (spec.kind === 'kline' ? `candle${intervalName(venue, spec.interval)}|${spec.symbol}` : ''),
    frames: (op, topics) => chunks(topics, 20).map((batch) => ({ op, args: batch.map((t) => ({ channel: t.split('|')[0], instId: t.split('|')[1] })) })),
    read(m, emit) {
      const arg = m.arg as Json | undefined;
      if (!arg || !Array.isArray(m.data)) return;
      const inst = String(arg.instId);
      const swap = inst.endsWith('-SWAP');
      for (const r of m.data as string[][]) {
        emit(`${arg.channel}|${inst}`, { kind: 'kline', openTime: num(r[0]), open: num(r[1]), high: num(r[2]), low: num(r[3]), close: num(r[4]), volume: num(r[swap ? 6 : 5]), lastTradeId: 0, closed: r[8] === '1' });
      }
    },
    heartbeat: 'ping',
  };
}

/** Chart sockets, by name. */
export const CANDLES: Record<string, () => Protocol> = {
  'okx-business': () => candleSocket(['wss://ws.okx.com/ws/v5/business', ...relay('okx-business')]),
};

/** Candle rows, oldest first, in coins (see kit's `Rows`). */
export const rows: Rows = async (venue, native, interval, range, limit, getJson, ms) => {
  const name = INTERVALS[venue as Venue]?.[interval] ?? interval;
  const end = range.end ?? Date.now();
  switch (venue) {    case 'okx-spot':

    case 'okx-perp': {
      let url = `https://www.okx.com/api/v5/market/history-candles?instId=${encodeURIComponent(native)}&bar=${name}&limit=${limit}&after=${end + 1}`;
      if (range.start !== undefined) url += `&before=${range.start - 1}`;
      const body = (await getJson(url)) as { code?: string; msg?: string; data?: string[][] };
      if (body.code !== '0') throw new Error(body.msg || 'OKX refused the candle request');
      // Newest first. A swap's volume is in contracts; `volCcy` is the coins.
      const volume = venue === 'okx-perp' ? 6 : 5;
      return (body.data ?? []).map((r) => [num(r[0]), num(r[1]), num(r[2]), num(r[3]), num(r[4]), num(r[volume])]).reverse();
    }
    default:
      throw new Error(`no candle loader for ${venue}`);
  }
};
