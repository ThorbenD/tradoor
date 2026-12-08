/**
 * A perpetual's funding history, for a backtest to pay as a position is held:
 * when each settlement was and its rate, positive where longs pay. Read from
 * the exchange that runs the market, which keeps it: Binance, Bybit and
 * Hyperliquid for as far back as a chart goes, OKX for its last three months,
 * Bitget a page at a time, BloFin as OKX, BingX through the tradoor server, which it answers where it
 * answers no page. Another exchange's is not read, and the report says so.
 * Read by the page, for the strategy tester; through the tradoor server where
 * the network blocks the exchange, as the chart's candles are.
 */
import { parseMarket } from './markets';
import { nativeOf } from './native';
import type { Funding } from '../venues/kit';
import * as binance from '../venues/binance/funding';
import * as bybit from '../venues/bybit/funding';
import * as okx from '../venues/okx/funding';
import * as blofin from '../venues/blofin/funding';
import * as hyperliquid from '../venues/hyperliquid/funding';
import * as bitget from '../venues/bitget/funding';
import * as bitunix from '../venues/bitunix/funding';
import * as bingx from '../venues/bingx/funding';

/** The exchange's answer, or the tradoor server's relay of it where the network will not reach the exchange. */
async function getJson(url: string, direct = true): Promise<unknown> {
  const relayed = () => fetch(`/api/relay/rest?url=${encodeURIComponent(url)}`);
  let res: Response;
  try {
    res = direct ? await fetch(url) : await relayed();
  } catch {
    res = await relayed();
  }
  if (!res.ok) throw new Error(`${new URL(url).host} answered ${res.status}`);
  return res.json();
}

export interface FundingRates {
  time: Float64Array;
  rate: Float64Array;
}

/** Each exchange's funding history, from its module (venues/). */
const FUNDING: Record<string, Funding> = { binance: binance.funding, bybit: bybit.funding, okx: okx.funding, blofin: blofin.funding, hyperliquid: hyperliquid.funding, bitget: bitget.funding, bitunix: bitunix.funding, bingx: bingx.funding };

/** Read through the server: these answer no page. */
const RELAYED = new Set(['bingx-perp', 'bitunix-perp']);

const num = (v: unknown): number => (typeof v === 'number' ? v : Number(v));

/** Whether funding is read for the market: a perpetual on one of the exchanges above. */
export function fundingKnown(market: string): boolean {
  const venue = parseMarket(market)?.venue;
  return !!venue && venue.endsWith('-perp') && venue.split('-')[0]! in FUNDING;
}

/** Settlements from `from` to `to`, oldest first; null where the market's exchange is not read. */
export async function fundingRates(market: string, from: number, to: number): Promise<FundingRates | null> {
  const ref = parseMarket(market);
  if (!ref || !fundingKnown(market)) return null;
  const rows: [number, number][] = [];
  const add = (t: unknown, r: unknown) => {
    // To the second: an exchange stamps a settlement a few milliseconds past the hour it is
    // taken at, and a position filled at that hour's open came after it.
    const time = Math.round(num(t) / 1000) * 1000;
    const rate = num(r);
    if (Number.isFinite(time) && Number.isFinite(rate) && time >= from && time <= to) rows.push([time, rate]);
  };
  const relayed = RELAYED.has(ref.venue);
  await FUNDING[ref.venue.split('-')[0]!]!(await nativeOf(market), from, to, add, (url) => getJson(url, !relayed));
  rows.sort((a, b) => a[0] - b[0]);
  // One a moment: pages that meet may both hold it.
  const kept = rows.filter((r, i) => i === 0 || r[0] !== rows[i - 1]![0]);
  return { time: Float64Array.from(kept, (r) => r[0]), rate: Float64Array.from(kept, (r) => r[1]) };
}
