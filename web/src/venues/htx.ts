/**
 * One exchange's public market data, as every module in this folder lays it out
 * (README.md): its chart sockets (`CANDLES`), candle pages (`rows`), and trade
 * and book sockets (`FLOW`).
 *
 * HTX: spot and USDT perpetuals. Every socket frame is gzipped and every ping must be answered; its days start at 16:00 UTC, so a chart's day is folded from hours.
 */
import { num, bar, book, relay, direct, sec, inRange, byTime, spaced, wait, folder, inOrder, list, type Ask, type Json, type Protocol, type Row, type Rows, type LiquidationEmit } from './kit';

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

/**
 * HTX: every frame gzipped, and a ping every few seconds that must be answered.
 * The best 150 levels a side, whole. A perpetual's `amount` is contracts, on a
 * trade as in the book, and `direction` is the side that took it.
 */
function flowSocket(urls: string[]): Protocol {
  return {
    urls,
    topic: (spec) => `market.${spec.symbol}.${spec.kind === 'book' ? 'depth.step0' : 'trade.detail'}`,
    frames: (op, topics) => topics.map((ch) => ({ [op === 'subscribe' ? 'sub' : 'unsub']: ch, id: ch })),
    reply: (m) => (m.ping ? { pong: m.ping } : null),
    inflate: inOrder(),
    read(m, emit) {
      const ch = m.ch;
      const t = m.tick as Json | undefined;
      if (typeof ch !== 'string' || !t) return;
      if (ch.endsWith('.trade.detail')) {
        for (const r of t.data as Json[]) emit(ch, { kind: 'print', time: num(r.ts), price: num(r.price), qty: num(r.amount), buy: r.direction === 'buy' });
      } else if (ch.endsWith('.depth.step0')) {
        emit(ch, book(true, t.bids, t.asks));
      }
    },
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'htx-spot': () => flowSocket(['wss://api.huobi.pro/ws', ...relay('htx-spot')]),
  'htx-perp': () => flowSocket(['wss://api.hbdm.com/linear-swap-ws', ...relay('htx-perp')]),
};

/** Liquidations, every one as it happens, by socket name (lib/liquidation-direct): sizes as the exchange sends them, made coins there. */
export const LIQUIDATIONS: Record<string, () => Protocol> = {
  // Topic: `SOL-USDT`. Gzipped; `amount` is coins. It pings with `{"op":"ping"}`.
  'htx-perp': () => ({
    urls: ['wss://api.hbdm.com/linear-swap-notification'],
    quiet: true,
    topic: (spec) => spec.symbol,
    frames: (op, topics) => topics.map((t) => ({ op: op === 'subscribe' ? 'sub' : 'unsub', topic: `public.${t}.liquidation_orders` })),
    reply: (m) => (m.op === 'ping' ? { op: 'pong', ts: m.ts } : undefined),
    inflate: async (data) => {
      try {
        return await new Response(data.stream().pipeThrough(new DecompressionStream('gzip'))).text();
      } catch {
        return '';
      }
    },
    read(m, emit: LiquidationEmit) {
      const topic = typeof m.topic === 'string' ? /^public\.(.+)\.liquidation_orders$/.exec(m.topic)?.[1] : undefined;
      if (!topic) return;
      for (const d of list(m.data)) emit(topic, { kind: 'liquidation', time: num(d.created_at), price: num(d.price), qty: num(d.amount), long: d.direction === 'sell' });
    },
  }),
};
