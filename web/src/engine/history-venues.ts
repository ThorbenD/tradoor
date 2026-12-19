/**
 * Candle loaders of the exchanges beyond Binance and Bybit, loaded with the
 * first market on one of them. Each returns `[time, open, high, low, close,
 * volume]` rows inside the range, oldest first.
 */
import type { MarketRef } from '../lib/markets';
import type { Rows } from '../venues/kit';
import * as okx from '../venues/okx/candles';
import * as hyperliquid from '../venues/hyperliquid/candles';
import * as kraken from '../venues/kraken/candles';
import * as lighter from '../venues/lighter/candles';
import { intervalMs, type Range, type Row } from './exchange-rest';

/** Each exchange's candle pages, from its module (venues/). Bitget's, which gather pages of two kinds, are in the newer exchanges' file. */
const ROWS: Record<string, Rows> = { okx: okx.rows, hyperliquid: hyperliquid.rows, kraken: kraken.rows, lighter: lighter.rows };

/** `[time, open, high, low, close, volume]` rows in the range, oldest first. */
export async function venueRows(ref: MarketRef, native: string, interval: string, range: Range, limit: number, getJson: (url: string) => Promise<unknown>): Promise<Row[]> {
  const ms = intervalMs(interval);
  const own = ROWS[ref.venue.split('-')[0]!];
  if (own) return own(ref.venue, native, interval, range, limit, getJson, ms);
  switch (ref.venue) {
    case 'index': {
      // Worked out by the tradoor server, and asked of it: never relayed. The
      // latest bars are asked for without an end, so every chart asks alike
      // and the server's kept answer serves them all.
      let url = `/api/index/candles?symbol=${ref.symbol}&interval=${interval}&limit=${limit}`;
      if (range.start !== undefined) url += `&start=${range.start}`;
      if (range.end !== undefined) url += `&end=${range.end}`;
      const res = await fetch(url);
      const body = (await res.json()) as Row[] | { error?: string };
      if (!Array.isArray(body)) throw new Error(body.error || `the index answered ${res.status}`);
      return body;
    }
    default: {
      // The newer exchanges' loaders are in a file of their own.
      const { loadVenues } = await import('./venue-load');
      return (await loadVenues()).rows(ref, native, interval, range, limit, getJson, ms);
    }
  }
}

