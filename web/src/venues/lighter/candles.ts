/**
 * Lighter: perpetuals, each market a number.
 *
 * Here: its chart sockets (`CANDLES`) and candle pages (`rows`).
 */
import { INTERVALS } from '../../engine/intervals';
import { testnetName, type Venue } from '../../lib/markets';
import { type Protocol, type Rows } from '../kit';
import { inRange } from '../kit-bars';

/** Candle rows, oldest first, in coins (see kit's `Rows`). */
export const rows: Rows = async (venue, native, interval, range, limit, getJson, ms) => {
  const name = INTERVALS[venue as Venue]?.[interval] ?? interval;
  const end = range.end ?? Date.now();
  switch (venue) {    case 'lighter-perp': {
      const from = range.start ?? end - limit * ms;
      const test = testnetName(native);
      const url = `https://${test ? 'testnet' : 'mainnet'}.zklighter.elliot.ai/api/v1/candles?market_id=${test ?? native}&resolution=${name}&start_timestamp=${from}&end_timestamp=${end}&count_back=${limit}`;
      const body = (await getJson(url)) as { code?: number; message?: string; c?: { t: number; o: number; h: number; l: number; c: number; v: number }[] };
      if (body.code !== 200) throw new Error(body.message || 'Lighter refused the candle request');
      return inRange((body.c ?? []).map((k) => [k.t, k.o, k.h, k.l, k.c, k.v]), range);
    }
    default:
      throw new Error(`no candle loader for ${venue}`);
  }
};

/** Chart sockets, by name: its bars are polled (see streams-more's `Poller`), and nothing else is asked of it here. */
export const CANDLES: Record<string, () => Protocol> = {
  lighter: () => ({ urls: [], topic: () => '', frames: () => [], read() {} }),
};
