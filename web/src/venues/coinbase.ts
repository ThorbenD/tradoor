/**
 * One exchange's public market data, as every module in this folder lays it out
 * (README.md): its chart sockets (`CANDLES`), candle pages (`rows`), and trade
 * and book sockets (`FLOW`).
 *
 * Coinbase: spot. Its socket streams no candles, only matches, so the forming bar is asked for now and then (kit's `barAsker`).
 */
import { num, book, relay, direct, iso, inRange, byTime, spaced, barAsker, type Protocol, type Row, type Rows } from './kit';

const COINBASE_NAMES: Record<string, string> = { '1m': '60', '5m': '300', '15m': '900', '1h': '3600', '6h': '21600', '1d': '86400' };

/** `[time, low, high, open, close, volume]`, newest first. */
const coinbaseRows = (list: number[][]): Row[] => list.map((k) => [k[0]! * 1000, k[3]!, k[2]!, k[1]!, k[4]!, k[5]!]).reverse();

/**
 * Coinbase: every match, and the last bars asked for (see barAsker). One
 * product's heartbeat, a frame a second, keeps a quiet socket from looking dead
 * and is what the asking keeps time by.
 */
function candleSocket(urls: string[]): Protocol {
  const charts = new Set<string>();
  const productOf = (topic: string) => topic.split('|')[1];
  const ask = barAsker(charts, async (topic) => {
    const [, product, granularity] = topic.split('|');
    await spaced('coinbase', 110);
    const now = Date.now();
    const list = (await direct(`https://api.exchange.coinbase.com/products/${product}/candles?granularity=${granularity}&start=${iso(now - 2_000 * Number(granularity))}&end=${iso(now)}`)) as number[][];
    return Array.isArray(list) ? coinbaseRows(list.slice(0, 2)) : [];
  });
  return {
    urls,
    quiet: true,
    topic: (spec) => (spec.kind === 'kline' ? `candles|${spec.symbol}|${COINBASE_NAMES[spec.interval] ?? spec.interval}` : ''),
    frames: (type, topics) =>
      topics.flatMap((t) => {
        const product = productOf(t);
        if (type === 'subscribe') charts.add(t);
        else charts.delete(t);
        // Two charts on a product share its matches: the last one out ends them.
        if (type === 'unsubscribe' && [...charts].some((c) => productOf(c) === product)) return [];
        return [{ type, product_ids: [product], channels: ['matches'] }];
      }),
    read(m, emit) {
      if (m.type === 'match') {
        for (const topic of charts) if (productOf(topic) === m.product_id) emit(topic, { kind: 'trade', time: Date.parse(String(m.time)), price: num(m.price), qty: num(m.size), lastTradeId: num(m.trade_id) });
      } else if (m.type === 'heartbeat') ask(emit);
    },
    open: [{ type: 'subscribe', product_ids: ['BTC-USD'], channels: ['heartbeat'] }],
  };
}

/** Chart sockets, by name. */
export const CANDLES: Record<string, () => Protocol> = {
  'coinbase-spot': () => candleSocket(['wss://ws-feed.exchange.coinbase.com', ...relay('coinbase-spot')]),
};

/** Candle rows, oldest first, in coins (see kit's `Rows`). */
export const rows: Rows = async (venue, native, interval, range, limit, getJson, ms) => {
  const end = range.end ?? Date.now();
  switch (venue) {
    case 'coinbase-spot':
      return byTime(range, limit, ms, async (from, to) => {
        await spaced('coinbase', 110);
        // A minute nobody traded in has no row.
        const url = `https://api.exchange.coinbase.com/products/${native}/candles?granularity=${COINBASE_NAMES[interval] ?? interval}&start=${iso(from)}&end=${iso(to)}`;
        return inRange(coinbaseRows((await getJson(url)) as number[][]), { start: from, end: to });
      });
    default:
      throw new Error(`no candle loader for ${venue}`);
  }
};

/**
 * Coinbase: `side` on a match is the maker's, so the taker went the other way.
 * `level2` wants a key, and `level2_batch` does not: the whole book once, which
 * can be a megabyte, then its changes. One product's heartbeat keeps a quiet
 * socket from looking dead.
 */
function flowSocket(urls: string[]): Protocol {
  return {
    urls,
    topic: (spec) => `${spec.kind === 'book' ? 'level2_batch' : 'matches'}|${spec.symbol}`,
    frames: (type, topics) =>
      topics.map((t) => {
        const [channel, product] = t.split('|');
        return { type, product_ids: [product], channels: [channel] };
      }),
    read(m, emit) {
      if (m.type === 'match') {
        emit(`matches|${m.product_id}`, { kind: 'print', time: Date.parse(String(m.time)), price: num(m.price), qty: num(m.size), buy: m.side === 'sell' });
      } else if (m.type === 'snapshot') {
        emit(`level2_batch|${m.product_id}`, book(true, m.bids, m.asks));
      } else if (m.type === 'l2update') {
        const side = (name: string) => (m.changes as string[][]).filter((c) => c[0] === name).map((c) => [c[1], c[2]]);
        emit(`level2_batch|${m.product_id}`, book(false, side('buy'), side('sell')));
      }
    },
    open: [{ type: 'subscribe', product_ids: ['BTC-USD'], channels: ['heartbeat'] }],
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'coinbase-spot': () => flowSocket(['wss://ws-feed.exchange.coinbase.com', ...relay('coinbase-spot')]),
};
