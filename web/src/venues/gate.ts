/**
 * One exchange's public market data, as every module in this folder lays it out
 * (README.md): its chart sockets (`CANDLES`), candle pages (`rows`), and trade
 * and book sockets (`FLOW`).
 *
 * Gate: spot and USDT perpetuals. A perpetual's sizes are contracts (`quanto_multiplier` coins each), turned into coins by the reader.
 */
import { num, bar, book, relay, sec, inRange, byTime, list, toMs, type Json, type Protocol, type Rows, type LiquidationEmit, type ContractSize } from './kit';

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

/**
 * Gate: the best hundred levels a side, whole, ten times a second. A spot trade
 * is one to a frame and names the side that took it; a perpetual's come in a
 * list, a negative size being a sale, and the last hundred seconds' arrive on
 * subscribing. A ping carries the time, and one without it goes unanswered.
 */
function flowSocket(urls: string[], side: 'spot' | 'futures'): Protocol {
  const now = () => Math.floor(Date.now() / 1000);
  const quotes = (rows: unknown) => (Array.isArray(rows) ? rows.map((r) => [(r as Json).p, (r as Json).s]) : rows);
  return {
    urls,
    topic: (spec) => `${side}.${spec.kind === 'book' ? 'order_book' : 'trades'}|${spec.symbol}`,
    frames: (event, topics) =>
      topics.map((t) => {
        const [channel, symbol] = t.split('|');
        return { time: now(), channel, event, payload: channel!.endsWith('book') ? [symbol, '100', side === 'spot' ? '100ms' : '0'] : [symbol] };
      }),
    read(m, emit) {
      const r = m.result as Json;
      if (m.event === 'update' && m.channel === 'spot.trades') {
        emit(`spot.trades|${r.currency_pair}`, { kind: 'print', time: Math.floor(num(r.create_time_ms)), price: num(r.price), qty: num(r.amount), buy: r.side === 'buy' });
      } else if (m.event === 'update' && m.channel === 'futures.trades' && Array.isArray(m.result)) {
        for (const t of m.result as Json[]) emit(`futures.trades|${t.contract}`, { kind: 'print', time: num(t.create_time_ms), price: num(t.price), qty: Math.abs(num(t.size)), buy: num(t.size) > 0 });
      } else if (m.event === 'update' && m.channel === 'spot.order_book') {
        emit(`spot.order_book|${r.s}`, book(true, r.bids, r.asks));
      } else if (m.event === 'all' && m.channel === 'futures.order_book') {
        emit(`futures.order_book|${r.contract}`, book(true, quotes(r.bids), quotes(r.asks)));
      }
    },
    get heartbeat() {
      return { time: now(), channel: `${side}.ping` };
    },
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'gate-spot': () => flowSocket(['wss://api.gateio.ws/ws/v4/', ...relay('gate-spot')], 'spot'),
  'gate-perp': () => flowSocket(['wss://fx-ws.gateio.ws/v4/ws/usdt', ...relay('gate-perp')], 'futures'),
};

/** Liquidations, every one as it happens, by socket name (lib/liquidation-direct): sizes as the exchange sends them, made coins there. */
export const LIQUIDATIONS: Record<string, () => Protocol> = {
  // Topic: the contract, `SOL_USDT`. A negative size closed a long; sizes are contracts. Its ping carries the time.
  'gate-perp': () => ({
    urls: ['wss://fx-ws.gateio.ws/v4/ws/usdt'],
    quiet: true,
    get heartbeat() {
      return { time: Math.floor(Date.now() / 1000), channel: 'futures.ping' };
    },
    topic: (spec) => spec.symbol,
    frames: (event, topics) => [{ time: Math.floor(Date.now() / 1000), channel: 'futures.public_liquidates', event, payload: topics }],
    read(m, emit: LiquidationEmit) {
      if (m.channel !== 'futures.public_liquidates' || m.event !== 'update') return;
      for (const d of list(m.result)) {
        const size = num(d.size);
        emit(String(d.contract), { kind: 'liquidation', time: d.time_ms !== undefined ? num(d.time_ms) : toMs(num(d.time)), price: num(d.price), qty: Math.abs(size), long: size < 0 });
      }
    },
  }),
};

/** A perpetual's contract in coins (`quanto_multiplier`). */
export const contractSize: ContractSize = {
  url: (native) => `https://api.gateio.ws/api/v4/futures/usdt/contracts/${encodeURIComponent(native)}`,
  read: (body) => Number((body as { quanto_multiplier?: string }).quanto_multiplier),
};
