/**
 * One exchange's public market data, as every module in this folder lays it out
 * (README.md): its chart sockets (`CANDLES`), candle pages (`rows`), and trade
 * and book sockets (`FLOW`).
 *
 * Bitstamp: spot and perpetuals. Its socket streams no candles, only trades, so the forming bar is asked for now and then (kit's `barAsker`).
 */
import { num, book, relay, direct, sec, inRange, spaced, barAsker, type Json, type Protocol, type Row, type Rows } from './kit';

const BITSTAMP_NAMES: Record<string, string> = { '1m': '60', '5m': '300', '15m': '900', '30m': '1800', '1h': '3600', '2h': '7200', '4h': '14400', '6h': '21600', '12h': '43200', '1d': '86400' };

const bitstampBars = (pair: string, step: string, query: string): string => `https://www.bitstamp.net/api/v2/ohlc/${pair}/?step=${step}&${query}`;

function bitstampRows(body: unknown): Row[] {
  const list = (body as { data?: { ohlc?: Json[] } }).data?.ohlc;
  if (!list) throw new Error('Bitstamp refused the candle request');
  return list.map((k) => [num(k.timestamp) * 1000, num(k.open), num(k.high), num(k.low), num(k.close), num(k.volume)]);
}

/** The market whose trades keep time on a Bitstamp socket, whichever charts are open. */
const BITSTAMP_CLOCK = 'btcusd';
const LIVE_TRADES = 'live_trades_';

/**
 * Bitstamp: every trade, and the last bars asked for (see barAsker). Asking for
 * a channel twice sends its trades once. A trade's id is too long for a number
 * on perpetuals, and all the chart wants of one is that it is newer than a bar
 * from REST, which carries 0. Spot's `timestamp` is in seconds and a perpetual's
 * in milliseconds, so the time is read from `microtimestamp`, the same on both.
 */
function candleSocket(urls: string[]): Protocol {
  const charts = new Set<string>();
  const pairOf = (topic: string) => topic.split('|')[1]!;
  const ask = barAsker(charts, async (topic) => {
    const [, pair, step] = topic.split('|');
    await spaced('bitstamp', 100);
    return bitstampRows(await direct(bitstampBars(pair!, step!, 'limit=2')));
  });
  const frame = (op: string, pair: string) => ({ event: `bts:${op}`, data: { channel: LIVE_TRADES + pair } });
  return {
    urls,
    quiet: true,
    topic: (spec) => (spec.kind === 'kline' ? `ohlc|${spec.symbol}|${BITSTAMP_NAMES[spec.interval] ?? spec.interval}` : ''),
    frames: (op, topics) =>
      topics.flatMap((t) => {
        const pair = pairOf(t);
        if (op === 'subscribe') charts.add(t);
        else charts.delete(t);
        if (op === 'unsubscribe' && (pair === BITSTAMP_CLOCK || [...charts].some((c) => pairOf(c) === pair))) return [];
        return [frame(op, pair)];
      }),
    read(m, emit) {
      if (m.event === 'trade') {
        const d = m.data as Json;
        const pair = String(m.channel).slice(LIVE_TRADES.length);
        for (const topic of charts) if (pairOf(topic) === pair) emit(topic, { kind: 'trade', time: Math.floor(num(d.microtimestamp) / 1000), price: num(d.price), qty: num(d.amount), lastTradeId: 1 });
      }
      ask(emit);
    },
    open: [frame('subscribe', BITSTAMP_CLOCK)],
    heartbeat: { event: 'bts:heartbeat' },
  };
}

/** Chart sockets, by name. */
export const CANDLES: Record<string, () => Protocol> = {
  'bitstamp-spot': () => candleSocket(['wss://ws.bitstamp.net', ...relay('bitstamp-spot')]),
  'bitstamp-perp': () => candleSocket(['wss://ws.bitstamp.net', ...relay('bitstamp-perp')]),
};

/** Candle rows, oldest first, in coins (see kit's `Rows`). */
export const rows: Rows = async (venue, native, interval, range, limit, getJson, ms) => {
  const end = range.end ?? Date.now();
  switch (venue) {
    case 'bitstamp-spot':
    case 'bitstamp-perp':
      // The last `limit` bars up to `end`, oldest first, whatever a start says. A
      // minute nobody traded in, or a closed market's, has a bar of its own.
      return inRange(bitstampRows(await getJson(bitstampBars(native, BITSTAMP_NAMES[interval] ?? interval, `limit=${limit}&end=${sec(end)}`))), range);
    default:
      throw new Error(`no candle loader for ${venue}`);
  }
};

/**
 * Bitstamp: the best hundred levels a side, whole, ten times a second. `type` is
 * the side that took a trade, 0 a buy. Spot's `timestamp` is in seconds and a
 * perpetual's in milliseconds, so the time is read from `microtimestamp`.
 */
function flowSocket(urls: string[]): Protocol {
  return {
    urls,
    topic: (spec) => `${spec.kind === 'book' ? 'order_book_' : 'live_trades_'}${spec.symbol}`,
    frames: (op, topics) => topics.map((channel) => ({ event: `bts:${op}`, data: { channel } })),
    read(m, emit) {
      const channel = String(m.channel);
      const d = m.data as Json;
      if (m.event === 'trade') {
        emit(channel, { kind: 'print', time: Math.floor(num(d.microtimestamp) / 1000), price: num(d.price), qty: num(d.amount), buy: d.type === 0 });
      } else if (m.event === 'data' && channel.startsWith('order_book_')) {
        emit(channel, book(true, d.bids, d.asks));
      }
    },
    heartbeat: { event: 'bts:heartbeat' },
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'bitstamp-spot': () => flowSocket(['wss://ws.bitstamp.net', ...relay('bitstamp-spot')]),
  'bitstamp-perp': () => flowSocket(['wss://ws.bitstamp.net', ...relay('bitstamp-perp')]),
};
