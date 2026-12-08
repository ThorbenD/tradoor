/**
 * HTX: spot and USDT perpetuals. Every socket frame is gzipped and every ping
 * must be answered; its days start at 16:00 UTC, so a chart's day is folded
 * from hours.
 *
 * Here: its chart sockets (`CANDLES`) and candle pages (`rows`).
 */
import { num, relay, sec, type Ask, type Json, type Protocol, type Row, type Rows } from '../kit';
import { bar, direct, inRange, byTime, spaced, wait, folder } from '../kit-bars';
import { inOrder } from '../kit-frames';

const HTX_NAMES: Record<string, string> = { '1m': '1min', '5m': '5min', '15m': '15min', '30m': '30min', '1h': '60min', '4h': '4hour' };

const htxRow = (k: Json): Row => [num(k.id) * 1000, num(k.open), num(k.high), num(k.low), num(k.close), num(k.amount)];

/**
 * HTX: every frame gzipped, and a ping every few seconds that must be answered.
 * Frames are unpacked one after another, so bars cannot overtake each other.
 * A kline's `amount` is coins on both sides.
 */
function candleSocket(urls: string[], hours: (symbol: string) => string): Protocol {
  const days = folder(async (symbol) => ((await direct(hours(symbol))) as { data?: Json[] }).data?.map(htxRow) ?? []);
  const HOURS = /^market\.(.+)\.kline\.60min$/;
  return {
    urls,
    quiet: true,
    topic: (spec) => (spec.kind !== 'kline' ? '' : spec.interval === '1d' ? `day|${spec.symbol}` : `market.${spec.symbol}.kline.${HTX_NAMES[spec.interval] ?? spec.interval}`),
    frames: (op, topics) =>
      topics.map((t) => {
        const symbol = t.startsWith('day|') ? t.slice(4) : null;
        if (symbol) op === 'subscribe' ? days.want(symbol) : days.drop(symbol);
        const ch = symbol ? `market.${symbol}.kline.60min` : t;
        return { [op === 'subscribe' ? 'sub' : 'unsub']: ch, id: ch };
      }),
    reply: (m) => (m.ping ? { pong: m.ping } : null),
    inflate: inOrder(),
    read(m, emit) {
      days.heard(emit);
      const ch = m.ch;
      const t = m.tick as Json | undefined;
      if (typeof ch !== 'string' || !t) return;
      const row = htxRow(t);
      const hour = HOURS.exec(ch);
      if (hour) days.hour(hour[1]!, row, emit);
      emit(ch, bar(row[0]!, row[1], row[2], row[3], row[4], row[5]!));
    },
  };
}

/** HTX's bars. Its "request limit" comes with a 200, so nothing but this waits it out. */
async function htxBars(url: string, getJson: Ask): Promise<Row[]> {
  for (let attempt = 0; ; attempt += 1) {
    await spaced('htx', 120);
    const body = (await getJson(url)) as { data?: Json[]; 'err-msg'?: string };
    if (body.data) return body.data.map(htxRow);
    if (body['err-msg'] !== 'request limit' || attempt >= 3) throw new Error(body['err-msg'] || 'HTX refused the candle request');
    await wait(1000);
  }
}

/** Chart sockets, by name. */
export const CANDLES: Record<string, () => Protocol> = {
  'htx-spot': () => candleSocket(['wss://api.huobi.pro/ws', ...relay('htx-spot')], (s) => `https://api.huobi.pro/market/history/kline?symbol=${s}&period=60min&size=25`),
  'htx-perp': () => candleSocket(['wss://api.hbdm.com/linear-swap-ws', ...relay('htx-perp')], (s) => `https://api.hbdm.com/linear-swap-ex/market/history/kline?contract_code=${s}&period=60min&size=25`),
};

/** Candle rows, oldest first, in coins (see kit's `Rows`). */
export const rows: Rows = async (venue, native, interval, range, limit, getJson, ms) => {
  switch (venue) {
    case 'htx-spot': {
      // Only the latest two thousand are served, newest first: paging back past them
      // finds nothing. All of them unless this is only the forming bar being asked for.
      const size = range.end === undefined ? Math.min(2000, limit) : 2000;
      const bars = await htxBars(`https://api.huobi.pro/market/history/kline?symbol=${native}&period=${HTX_NAMES[interval] ?? interval}&size=${size}`, getJson);
      return inRange(bars.reverse(), range).slice(-limit);
    }
    case 'htx-perp':
      return byTime(range, limit, ms, async (from, to) => inRange(await htxBars(`https://api.hbdm.com/linear-swap-ex/market/history/kline?contract_code=${native}&period=${HTX_NAMES[interval] ?? interval}&from=${sec(from)}&to=${sec(to)}`, getJson), { start: from, end: to }));
    default:
      throw new Error(`no candle loader for ${venue}`);
  }
};
