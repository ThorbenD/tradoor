/**
 * One exchange's public market data, as every module in this folder lays it out
 * (README.md): its chart sockets (`CANDLES`), candle pages (`rows`), and trade
 * and book sockets (`FLOW`).
 *
 * Deribit: perpetuals. BTC and ETH sizes are dollars, the USDC ones coins; its days start at 08:00 UTC, so a chart's day is folded from hours.
 */
import { num, bar, book, relay, relayed, inRange, folder, DAY_MS, list, type Json, type Protocol, type Row, type Rows, type LiquidationEmit } from './kit';

const DERIBIT_NAMES: Record<string, string> = { '1m': '1', '5m': '5', '15m': '15', '30m': '30', '1h': '60', '2h': '120' };

const deribitChart = (instrument: string, from: number, to: number, resolution: string): string => `https://www.deribit.com/api/v2/public/get_tradingview_chart_data?instrument_name=${instrument}&start_timestamp=${from}&end_timestamp=${to}&resolution=${resolution}`;

interface DeribitChart {
  result?: { ticks?: number[]; open: number[]; high: number[]; low: number[]; close: number[]; volume: number[] };
  error?: { message?: string };
}

const deribitRows = ({ result: r }: DeribitChart): Row[] => (r?.ticks ?? []).map((t, i) => [t, r!.open[i]!, r!.high[i]!, r!.low[i]!, r!.close[i]!, r!.volume[i]!]);

/** Deribit: JSON-RPC with channels by name, and any answered call as a heartbeat. */
function candleSocket(urls: string[]): Protocol {
  const days = folder(async (symbol) => {
    const now = Date.now();
    return deribitRows((await relayed(deribitChart(symbol, Math.floor(now / DAY_MS) * DAY_MS, now, '60'))) as DeribitChart);
  });
  const HOURS = /^chart\.trades\.(.+)\.60$/;
  return {
    urls,
    quiet: true,
    topic: (spec) => (spec.kind !== 'kline' ? '' : spec.interval === '1d' ? `day|${spec.symbol}` : `chart.trades.${spec.symbol}.${DERIBIT_NAMES[spec.interval] ?? spec.interval}`),
    frames: (op, topics) => [
      {
        jsonrpc: '2.0',
        id: 1,
        method: `public/${op}`,
        params: {
          channels: topics.map((t) => {
            const symbol = t.startsWith('day|') ? t.slice(4) : null;
            if (symbol) op === 'subscribe' ? days.want(symbol) : days.drop(symbol);
            return symbol ? `chart.trades.${symbol}.60` : t;
          }),
        },
      },
    ],
    read(m, emit) {
      days.heard(emit);
      if (m.method !== 'subscription') return;
      const { channel, data } = m.params as { channel: string; data: Json };
      if (!channel.startsWith('chart.')) return;
      const row: Row = [num(data.tick), num(data.open), num(data.high), num(data.low), num(data.close), num(data.volume)];
      const hour = HOURS.exec(channel);
      if (hour) days.hour(hour[1]!, row, emit);
      emit(channel, bar(row[0]!, row[1], row[2], row[3], row[4], row[5]!));
    },
    heartbeat: { jsonrpc: '2.0', id: 0, method: 'public/test' },
  };
}

/** Chart sockets, by name. */
export const CANDLES: Record<string, () => Protocol> = {
  'deribit-perp': () => candleSocket(['wss://www.deribit.com/ws/api/v2', ...relay('deribit-perp')]),
};

/** Candle rows, oldest first, in coins (see kit's `Rows`). */
export const rows: Rows = async (venue, native, interval, range, limit, getJson, ms) => {
  const end = range.end ?? Date.now();
  switch (venue) {
    case 'deribit-perp': {
      const from = Math.max(range.start ?? 0, end - limit * ms);
      const body = (await getJson(deribitChart(native, from, end, DERIBIT_NAMES[interval] ?? interval))) as DeribitChart;
      if (!body.result) throw new Error(body.error?.message || 'Deribit refused the candle request');
      return inRange(deribitRows(body), range);
    }
    default:
      throw new Error(`no candle loader for ${venue}`);
  }
};

/**
 * Deribit: the whole book and then its changes, each naming the one before. On
 * `BTC-PERPETUAL` and `ETH-PERPETUAL` sizes are dollars; on the USDC ones, named
 * with an underscore, they are coins. They leave here as coins.
 */
function flowSocket(urls: string[]): Protocol {
  const coins = (name: unknown, price: number, amount: number) => (String(name).includes('_') ? amount : amount / price);
  return {
    urls,
    topic: (spec) => (spec.kind === 'book' ? `book.${spec.symbol}.100ms` : `trades.${spec.symbol}.100ms`),
    frames: (op, channels) => [{ jsonrpc: '2.0', id: 1, method: `public/${op}`, params: { channels } }],
    read(m, emit) {
      if (m.method !== 'subscription') return;
      const { channel, data } = m.params as { channel: string; data: Json & Json[] };
      if (channel.startsWith('trades.')) {
        for (const t of data) {
          const price = num(t.price);
          emit(channel, { kind: 'print', time: num(t.timestamp), price, qty: coins(t.instrument_name, price, num(t.amount)), buy: t.direction === 'buy' });
        }
      } else if (channel.startsWith('book.')) {
        const side = (rows: unknown) => (rows as [string, number, number][]).map(([, price, amount]) => [price, coins(data.instrument_name, price, amount)]);
        emit(channel, book(data.type === 'snapshot', side(data.bids), side(data.asks), { last: num(data.change_id), prev: data.prev_change_id === undefined ? undefined : num(data.prev_change_id) }));
      }
    },
    heartbeat: { jsonrpc: '2.0', id: 0, method: 'public/test' },
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'deribit-perp': () => flowSocket(['wss://www.deribit.com/ws/api/v2', ...relay('deribit-perp')]),
};

/** Liquidations, every one as it happens, by socket name (lib/liquidation-direct): sizes as the exchange sends them, made coins there. */
export const LIQUIDATIONS: Record<string, () => Protocol> = {
  // Its trades mark a liquidation, `T` the taker's, `M` the maker's. Dollars on BTC-PERPETUAL and ETH-PERPETUAL, coins on the USDC ones.
  'deribit-perp': () => ({
    urls: ['wss://www.deribit.com/ws/api/v2'],
    quiet: true,
    heartbeat: { jsonrpc: '2.0', id: 0, method: 'public/test' },
    topic: (spec) => spec.symbol,
    frames: (op, topics) => [{ jsonrpc: '2.0', id: 1, method: `public/${op}`, params: { channels: topics.map((t) => `trades.${t}.100ms`) } }],
    read(m, emit: LiquidationEmit) {
      if (m.method !== 'subscription') return;
      const p = m.params as Json;
      for (const t of list(p.data)) {
        if (typeof t.liquidation !== 'string') continue;
        const name = String(t.instrument_name);
        const price = num(t.price);
        const sold = t.direction === 'sell';
        emit(name, { kind: 'liquidation', time: num(t.timestamp), price, qty: name.includes('_') ? num(t.amount) : num(t.amount) / price, long: t.liquidation.includes('T') ? sold : !sold });
      }
    },
  }),
};
