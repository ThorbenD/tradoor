/**
 * BloFin: perpetuals, speaking as OKX does with names of its own; sizes are
 * contracts.
 *
 * Here: its chart sockets (`CANDLES`) and candle pages (`rows`).
 */
import { num, relay, type Json, type Protocol, type Row, type Rows } from '../kit';
import { bar } from '../kit-bars';

/** BloFin's names for a bar length: its bars all start where the chart's do. */
const BLOFIN_NAMES: Record<string, string> = { '1h': '1H', '2h': '2H', '4h': '4H', '6h': '6H', '12h': '12H', '1d': '1D', '1w': '1W' };

/**
 * BloFin speaks as OKX does: `{op, args: [{channel, instId}]}`, the bare word `ping`
 * to stay open, and rows `[ts, o, h, l, c, contracts, coins, quote, confirm]`.
 */
function candleSocket(urls: string[]): Protocol {
  return {
    urls,
    topic: (spec) => (spec.kind === 'kline' ? `candle${BLOFIN_NAMES[spec.interval] ?? spec.interval}|${spec.symbol}` : ''),
    frames: (op, topics) => [{ op, args: topics.map((t) => ({ channel: t.split('|')[0], instId: t.split('|')[1] })) }],
    read(m, emit) {
      const arg = m.arg as Json | undefined;
      if (!arg || !Array.isArray(m.data)) return;
      for (const r of m.data as string[][]) emit(`${arg.channel}|${arg.instId}`, bar(num(r[0]), r[1], r[2], r[3], r[4], num(r[6]), r[8] === '1'));
    },
    heartbeat: 'ping',
  };
}

/** Chart sockets, by name. */
export const CANDLES: Record<string, () => Protocol> = {
  'blofin-perp': () => candleSocket(['wss://openapi.blofin.com/ws/public', ...relay('blofin-perp')]),
};

/** Candle rows, oldest first, in coins (see kit's `Rows`). */
export const rows: Rows = async (venue, native, interval, range, limit, getJson, ms) => {
  const end = range.end ?? Date.now();
  switch (venue) {
    case 'blofin-perp': {
      // As OKX pages: newest first, `after` the newest wanted plus one, `before` the oldest less one.
      let url = `https://openapi.blofin.com/api/v1/market/candles?instId=${encodeURIComponent(native)}&bar=${BLOFIN_NAMES[interval] ?? interval}&limit=${limit}&after=${end + 1}`;
      if (range.start !== undefined) url += `&before=${range.start - 1}`;
      const body = (await getJson(url)) as { code?: string; msg?: string; data?: string[][] };
      if (body.code !== '0') throw new Error(body.msg || 'BloFin refused the candle request');
      return (body.data ?? []).map((r): Row => [num(r[0]), num(r[1]), num(r[2]), num(r[3]), num(r[4]), num(r[6])]).reverse();
    }
    default:
      throw new Error(`no candle loader for ${venue}`);
  }
};
