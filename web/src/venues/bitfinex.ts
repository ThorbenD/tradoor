/**
 * One exchange's public market data, as every module in this folder lays it out
 * (README.md): its chart sockets (`CANDLES`), candle pages (`rows`), and trade
 * and book sockets (`FLOW`).
 *
 * Bitfinex: spot and perpetuals (`tBTCF0:USTF0`). Its candles answer no page, so they come through the server's relay; a socket numbers its channels.
 */
import { num, bar, book, relay, everyMarket, type Protocol, type Rows, type LiquidationEmit } from './kit';

const BITFINEX_NAMES: Record<string, string> = { '1d': '1D', '1w': '1W' };

/**
 * Bitfinex numbers a subscription when it answers, and sends only that number
 * after: `[chanId, row]`, `[chanId, [rows, newest first]]` on subscribing, and
 * `[chanId, "hb"]` to show the channel is alive. A candle is `[time, open,
 * close, high, low, volume]`.
 */
function candleSocket(urls: string[]): Protocol {
  const topics = new Map<number, string>();
  const channels = new Map<string, number>();
  return {
    urls,
    quiet: true,
    topic: (spec) => (spec.kind === 'kline' ? `trade:${BITFINEX_NAMES[spec.interval] ?? spec.interval}:${spec.symbol}` : ''),
    frames: (op, list) =>
      list.flatMap((key): unknown[] => {
        if (op === 'subscribe') return [{ event: 'subscribe', channel: 'candles', key }];
        const chanId = channels.get(key);
        return chanId === undefined ? [] : [{ event: 'unsubscribe', chanId }];
      }),
    read(m, emit) {
      if (!Array.isArray(m)) {
        if (m.event === 'subscribed') {
          topics.set(m.chanId as number, String(m.key));
          channels.set(String(m.key), m.chanId as number);
        }
        return;
      }
      const [chan, body] = m as unknown as [number, unknown];
      const topic = topics.get(chan);
      if (!topic || !Array.isArray(body)) return;
      const k = (Array.isArray(body[0]) ? body[0] : body) as number[];
      if (k.length >= 6) emit(topic, bar(k[0]!, k[1], k[3], k[4], k[2], k[5]!));
    },
  };
}

/** Chart sockets, by name. */
export const CANDLES: Record<string, () => Protocol> = {
  'bitfinex-spot': () => candleSocket(['wss://api-pub.bitfinex.com/ws/2', ...relay('bitfinex-spot')]),
  'bitfinex-perp': () => candleSocket(['wss://api-pub.bitfinex.com/ws/2', ...relay('bitfinex-perp')]),
};

/** Candle rows, oldest first, in coins (see kit's `Rows`). */
export const rows: Rows = async (venue, native, interval, range, limit, getJson, ms) => {
  const end = range.end ?? Date.now();
  switch (venue) {
    case 'bitfinex-spot':
    case 'bitfinex-perp': {
      // Newest first, whatever the range. Through the relay, which is why few pages matter: see limits.
      let url = `https://api-pub.bitfinex.com/v2/candles/trade:${BITFINEX_NAMES[interval] ?? interval}:${native}/hist?limit=${limit}&end=${end}`;
      if (range.start !== undefined) url += `&start=${range.start}`;
      const body = (await getJson(url)) as number[][];
      return body.map((k) => [k[0]!, k[1]!, k[3]!, k[4]!, k[2]!, k[5]!]).reverse();
    }
    default:
      throw new Error(`no candle loader for ${venue}`);
  }
};

/**
 * Bitfinex numbers a subscription when it answers, and sends only that number
 * after. Every trade comes twice, `te` and then `tu`, and the last few, newest
 * first, on subscribing; a negative amount is a sale. A book row is `[price,
 * orders, amount]`: no orders is the level gone, and a negative amount an ask.
 */
function flowSocket(urls: string[]): Protocol {
  const topics = new Map<number, string>();
  const channels = new Map<string, number>();
  return {
    urls,
    topic: (spec) => `${spec.kind === 'book' ? 'book' : 'trades'}|${spec.symbol}`,
    frames: (op, list) =>
      list.flatMap((t): unknown[] => {
        const [channel, symbol] = t.split('|');
        if (op === 'subscribe') return [channel === 'book' ? { event: 'subscribe', channel, symbol, prec: 'P0', freq: 'F0', len: '100' } : { event: 'subscribe', channel, symbol }];
        const chanId = channels.get(t);
        return chanId === undefined ? [] : [{ event: 'unsubscribe', chanId }];
      }),
    read(m, emit) {
      if (!Array.isArray(m)) {
        if (m.event === 'subscribed') {
          const t = `${m.channel}|${m.symbol}`;
          topics.set(m.chanId as number, t);
          channels.set(t, m.chanId as number);
        }
        return;
      }
      const [chan, first, second] = m as unknown as [number, unknown, unknown];
      const topic = topics.get(chan);
      if (!topic) return;
      if (topic.startsWith('trades')) {
        const rows = (first === 'te' ? [second] : Array.isArray(first) && Array.isArray(first[0]) ? first.slice().reverse() : []) as number[][];
        for (const r of rows) emit(topic, { kind: 'print', time: r[1]!, price: r[3]!, qty: Math.abs(r[2]!), buy: r[2]! > 0 });
      } else if (Array.isArray(first)) {
        const whole = Array.isArray(first[0]);
        const rows = (whole ? first : [first]) as number[][];
        const side = (bids: boolean) => rows.filter((r) => r[2]! > 0 === bids).map((r) => [r[0], r[1] === 0 ? 0 : Math.abs(r[2]!)]);
        emit(topic, book(whole, side(true), side(false)));
      }
    },
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'bitfinex-spot': () => flowSocket(['wss://api-pub.bitfinex.com/ws/2', ...relay('bitfinex-spot')]),
  'bitfinex-perp': () => flowSocket(['wss://api-pub.bitfinex.com/ws/2', ...relay('bitfinex-perp')]),
};

/** Liquidations, every one as it happens, by socket name (lib/liquidation-direct): sizes as the exchange sends them, made coins there. */
export const LIQUIDATIONS: Record<string, () => Protocol> = {
  // Topic: `tSOLF0:USTF0`. One channel for every position closed out; a row closed by the exchange and not the trader.
  'bitfinex-perp': () => ({
    urls: ['wss://api-pub.bitfinex.com/ws/2'],
    quiet: true,
    topic: (spec) => spec.symbol,
    frames: everyMarket({ event: 'subscribe', channel: 'status', key: 'liq:global' }),
    read(m, emit: LiquidationEmit) {
      const payload = (m as unknown as unknown[])[1];
      if (!Array.isArray(payload)) return;
      const list = (Array.isArray(payload[0]) ? payload : [payload]) as unknown[][];
      const now = Date.now();
      for (const a of list) {
        if (a[0] !== 'pos' || a[8] || a[10] || a[11]) continue;
        const amount = num(a[5]);
        // The first frame is the last day's: only what is happening now is news.
        if (now - num(a[2]) > 60_000) continue;
        emit(String(a[4]), { kind: 'liquidation', time: num(a[2]), price: num(a[6]), qty: Math.abs(amount), long: amount > 0 });
      }
    },
  }),
};
