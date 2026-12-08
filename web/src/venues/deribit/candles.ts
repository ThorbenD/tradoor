/**
 * Deribit: perpetuals. BTC and ETH sizes are dollars, the USDC ones coins; its
 * days start at 08:00 UTC, so a chart's day is folded from hours.
 *
 * Here: its chart sockets (`CANDLES`) and candle pages (`rows`).
 */
import { num, relay, DAY_MS, type Json, type Protocol, type Row, type Rows } from '../kit';
import { bar, relayed, inRange, folder } from '../kit-bars';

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
