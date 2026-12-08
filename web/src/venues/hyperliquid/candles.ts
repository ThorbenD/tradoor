/**
 * Hyperliquid: perpetuals, and trade.xyz's stocks and indices. Its API takes
 * POSTed JSON alone.
 *
 * Here: its chart sockets (`CANDLES`) and candle pages (`rows`).
 */
import { INTERVALS, intervalName } from '../../engine/intervals';
import { testnetName, type Venue } from '../../lib/markets';
import { num, relay, type Json, type Protocol, type Rows } from '../kit';
import { inRange, wait } from '../kit-bars';

/** Hyperliquid: a subscription a frame. */
function candleSocket(urls: string[]): Protocol {
  return {
    urls,
    // A testnet socket's markets come named `testnet:BTC`; the exchange knows them as `BTC`.
    topic: (spec, venue) => (spec.kind === 'kline' ? `candle|${spec.symbol.replace(/^testnet:/, '')}|${intervalName(venue, spec.interval)}` : ''),
    frames: (method, topics) =>
      topics.map((t) => {
        const [type, coin, interval] = t.split('|');
        return { method, subscription: { type, coin, interval } };
      }),
    read(m, emit) {
      const d = m.data as Json | undefined;
      if (d && m.channel === 'candle') {
        emit(`candle|${d.s}|${d.i}`, { kind: 'kline', openTime: num(d.t), open: num(d.o), high: num(d.h), low: num(d.l), close: num(d.c), volume: num(d.v), lastTradeId: 0, closed: false });
      }
    },
    heartbeat: { method: 'ping' },
  };
}

/** Chart sockets, by name. */
export const CANDLES: Record<string, () => Protocol> = {
  hyperliquid: () => candleSocket(['wss://api.hyperliquid.xyz/ws', ...relay('hyperliquid')]),
  'hyperliquid-testnet': () => candleSocket(['wss://api.hyperliquid-testnet.xyz/ws']),
};

/** Candle rows, oldest first, in coins (see kit's `Rows`). */
export const rows: Rows = async (venue, native, interval, range, limit, getJson, ms) => {
  const name = INTERVALS[venue as Venue]?.[interval] ?? interval;
  const end = range.end ?? Date.now();
  switch (venue) {    case 'hyperliquid-perp': {
      const startTime = range.start ?? end - limit * ms;
      const test = testnetName(native);
      const body = (await postJson(test ? 'https://api.hyperliquid-testnet.xyz/info' : 'https://api.hyperliquid.xyz/info', { type: 'candleSnapshot', req: { coin: test ?? native, interval: name, startTime, endTime: end } })) as { t: number; o: string; h: string; l: string; c: string; v: string }[];
      if (!Array.isArray(body)) throw new Error('Hyperliquid sent an unexpected candle response');
      return inRange(body.map((k) => [k.t, num(k.o), num(k.h), num(k.l), num(k.c), num(k.v)]), range);
    }
    default:
      throw new Error(`no candle loader for ${venue}`);
  }
};

/** POSTed JSON; Hyperliquid's API takes nothing else and is not relayed. */
async function postJson(url: string, body: unknown): Promise<unknown> {
  for (let attempt = 0; ; attempt += 1) {
    const res = await fetch(url, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });
    if (res.ok) return res.json();
    if (!(res.status === 429 || res.status >= 500) || attempt >= 3) throw new Error(`${new URL(url).host} answered ${res.status}`);
    await wait(1000 * 2 ** attempt);
  }
}
