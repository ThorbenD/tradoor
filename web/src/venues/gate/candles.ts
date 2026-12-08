/**
 * Gate: spot and USDT perpetuals. A perpetual's sizes are contracts
 * (`quanto_multiplier` coins each), turned into coins by the reader.
 *
 * Here: its chart sockets (`CANDLES`) and candle pages (`rows`).
 */
import { num, relay, sec, type Json, type Protocol, type Rows } from '../kit';
import { bar, inRange, byTime } from '../kit-bars';

/** Gate's spot week is `7d`, its perpetuals' `1w`: its perpetuals' `7d` starts on a Thursday. */
const gateName = (venue: string, interval: string): string => (venue === 'gate-spot' && interval === '1w' ? '7d' : interval);

const GATE_TIDY_FROM = Date.UTC(2023, 0, 1);

/** Gate. A ping carries the time; one without it is dropped, and so is the socket. */
function candleSocket(urls: string[], side: 'spot' | 'futures'): Protocol {
  const now = () => Math.floor(Date.now() / 1000);
  return {
    urls,
    quiet: true,
    topic: (spec, venue) => (spec.kind === 'kline' ? `${side}.candlesticks|${gateName(venue, spec.interval)}|${spec.symbol}` : ''),
    frames: (event, topics) =>
      topics.map((t) => {
        const [channel, ...payload] = t.split('|');
        return { time: now(), channel, event, payload };
      }),
    read(m, emit) {
      if (m.event !== 'update' || m.channel !== `${side}.candlesticks`) return;
      for (const r of (Array.isArray(m.result) ? m.result : [m.result]) as Json[]) {
        const name = String(r.n);
        const at = name.indexOf('_');
        // `a`: spot counts coins here, a perpetual the quote's turnover.
        const close = num(r.c);
        emit(`${side}.candlesticks|${name.slice(0, at)}|${name.slice(at + 1)}`, bar(num(r.t) * 1000, r.o, r.h, r.l, close, side === 'spot' ? num(r.a) : num(r.a) / close, r.w === true));
      }
    },
    get heartbeat() {
      return { time: now(), channel: `${side}.ping` };
    },
  };
}

/** Chart sockets, by name. */
export const CANDLES: Record<string, () => Protocol> = {
  'gate-spot': () => candleSocket(['wss://api.gateio.ws/ws/v4/', ...relay('gate-spot')], 'spot'),
  'gate-perp': () => candleSocket(['wss://fx-ws.gateio.ws/v4/ws/usdt', ...relay('gate-perp')], 'futures'),
};

/** Candle rows, oldest first, in coins (see kit's `Rows`). */
export const rows: Rows = async (venue, native, interval, range, limit, getJson, ms) => {
  switch (venue) {
    case 'gate-spot':
    case 'gate-perp':
      return byTime(range, limit, ms, async (from, to) => {
        // It keeps the last ten thousand bars of a length, and refuses to look further.
        const oldest = Date.now() - 9_990 * ms;
        if (to < oldest) return [];
        const query = `interval=${gateName(venue, interval)}&from=${sec(Math.max(from, oldest, 0))}&to=${sec(to)}`;
        if (venue === 'gate-spot') {
          // `[time, quote volume, close, high, low, open, coin volume, closed]`
          const body = (await getJson(`https://api.gateio.ws/api/v4/spot/candlesticks?currency_pair=${native}&${query}`)) as string[][];
          // Its weekly bars before 2023 run to ten decimals, and a chart reads its decimals off its bars.
          const price = (t: number, v: unknown) => (interval === '1w' && t < GATE_TIDY_FROM ? Number(num(v).toPrecision(5)) : num(v));
          return inRange(body.map((r) => { const t = num(r[0]) * 1000; return [t, price(t, r[5]), price(t, r[3]), price(t, r[4]), price(t, r[2]), num(r[6])]; }), { start: from, end: to });
        }
        // `v` is contracts; `sum`, the turnover, over the close is the coins near enough.
        const body = (await getJson(`https://api.gateio.ws/api/v4/futures/usdt/candlesticks?contract=${native}&${query}`)) as Json[];
        return inRange(body.map((k) => [num(k.t) * 1000, num(k.o), num(k.h), num(k.l), num(k.c), num(k.sum) / num(k.c)]), { start: from, end: to });
      });
    default:
      throw new Error(`no candle loader for ${venue}`);
  }
};
