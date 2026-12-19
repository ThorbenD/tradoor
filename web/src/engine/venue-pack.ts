/**
 * The newer exchanges' chart sockets and candle loaders, gathered from their
 * modules (venues/, one file an exchange) into a file of their own, fetched the
 * first time a market on one of them is opened. The engine's worker carries its
 * lazy imports inline (see vite.config), so anywhere else this would be in every
 * visitor's first download. It is built as one self-contained file that imports
 * nothing back from the worker, which also keeps it clear of the Safari trouble
 * noted there, and it hands itself over on `globalThis` because the build keeps
 * no exports for a file built this way.
 */
import type { MarketRef } from '../lib/markets';
import type { Range, Row } from './history';
import type { Protocol } from './streams';
import type { Ask, Rows } from '../venues/kit';
import * as gate from '../venues/gate/candles';
import * as aster from '../venues/aster/candles';
import * as htx from '../venues/htx/candles';
import * as bitfinex from '../venues/bitfinex/candles';
import * as deribit from '../venues/deribit/candles';
import * as coinbase from '../venues/coinbase/candles';
import * as bitstamp from '../venues/bitstamp/candles';
import * as bingx from '../venues/bingx/candles';
import * as bitget from '../venues/bitget/candles';
import * as blofin from '../venues/blofin/candles';
import * as bitunix from '../venues/bitunix/candles';
import * as upbit from '../venues/upbit/candles';
import * as bithumb from '../venues/bithumb/candles';
import * as kucoin from '../venues/kucoin/candles';
import * as cryptocom from '../venues/cryptocom/candles';
import * as hashkey from '../venues/hashkey/candles';
import * as mexc from '../venues/mexc/candles';
import * as woofi from '../venues/woofi/candles';
import * as nado from '../venues/nado/candles';
import * as poloniex from '../venues/poloniex/candles';

export { bitunixOpen } from '../venues/bitunix/candles';

export const PROTOCOLS: Record<string, () => Protocol> = Object.assign({}, gate.CANDLES, aster.CANDLES, htx.CANDLES, bitfinex.CANDLES, deribit.CANDLES, coinbase.CANDLES, bitstamp.CANDLES, bingx.CANDLES, blofin.CANDLES, bitunix.CANDLES, upbit.CANDLES, bithumb.CANDLES, kucoin.CANDLES, cryptocom.CANDLES, hashkey.CANDLES, mexc.CANDLES, woofi.CANDLES, nado.CANDLES, poloniex.CANDLES);

const ROWS: Record<string, Rows> = { bitget: bitget.rows, gate: gate.rows, aster: aster.rows, htx: htx.rows, bitfinex: bitfinex.rows, deribit: deribit.rows, coinbase: coinbase.rows, bitstamp: bitstamp.rows, bingx: bingx.rows, blofin: blofin.rows, bitunix: bitunix.rows, upbit: upbit.rows, bithumb: bithumb.rows, kucoin: kucoin.rows, cryptocom: cryptocom.rows, hashkey: hashkey.rows, mexc: mexc.rows, woofi: woofi.rows, nado: nado.rows, poloniex: poloniex.rows };

/**
 * Each module is named member by member, never handed round whole, so the build
 * keeps only the parts used here: a module's `FLOW` stays out of this file.
 */

/** `[time, open, high, low, close, volume]` rows in the range, oldest first, in coins (`ms`: the bar's length). */
export async function rows(ref: MarketRef, native: string, interval: string, range: Range, limit: number, getJson: Ask, ms: number): Promise<Row[]> {
  // A long bar's pages run back past 1970 soon enough, and some of these refuse that.
  if ((range.end ?? Date.now()) <= 0) return [];
  const load = ROWS[ref.venue.split('-')[0]!];
  if (!load) throw new Error(`no candle loader for ${ref.venue}`);
  return load(ref.venue, native, interval, range, limit, getJson, ms);
}

export interface VenuePack {
  PROTOCOLS: typeof PROTOCOLS;
  rows: typeof rows;
}

(globalThis as { tradoorVenues?: VenuePack }).tradoorVenues = { PROTOCOLS, rows };
