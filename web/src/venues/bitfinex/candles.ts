/**
 * Bitfinex: spot and perpetuals (`tBTCF0:USTF0`). Its candles answer no page,
 * so they come through the server's relay; a socket numbers its channels.
 *
 * Here: its chart sockets (`CANDLES`) and candle pages (`rows`).
 */
import { relay, type Protocol, type Rows } from '../kit';
import { bar } from '../kit-bars';
import { list } from '../kit-frames';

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
