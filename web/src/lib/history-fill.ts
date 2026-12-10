/**
 * The page's side of the history fill (engine/fill-worker): started a little
 * after a chart is first shown, told which market the chart in hand shows,
 * whether the page is on screen, and the settings; what it is doing, heard
 * and passed to the chart. A chunk of its own, loaded by the chart.
 */
import { createEffect, createRoot } from 'solid-js';
import { parseMarket } from './markets';
import { marketInterval } from '../engine/intervals';
import { STORABLE } from '../engine/candle-store';
import { historySettings } from './history-settings';
import type { FillMessage, FillStatus } from '../engine/fill-worker';
import { venueLabel } from './markets';
import { formatClock, formatDateTime } from './timezone';
import { tl, tlf } from './i18n';

export interface FillNote {
  market: string;
  text: string;
  tip: string;
  warn?: true;
}

/** What the fill is doing, as the chart's legend says it; null for nothing worth a word. */
export function noteOf(f: FillStatus): FillNote | null {
  const { market } = f;
  const venue = venueLabel(market);
  const tip = tlf('Older candles come from {0} into this browser, a month at a time, within a quarter of what it allows this network. Settings, General.', venue);
  const day = (t: number) => formatDateTime(t).slice(0, 7);
  if (f.state === 'filling') return { market, text: f.from ? tlf('history: fetching, back to {0}', day(f.from)) : 'history: fetching…', tip };
  if (f.state === 'waiting') return { market, text: tlf('history: {0} asked to wait · going on at {1}', venue, formatClock(f.until ?? Date.now()).slice(0, 5)), tip };
  if (f.state === 'done' && f.from) return { market, text: tlf(f.listed ? 'history kept from the listing, {0}' : 'history kept from {0}', day(f.from)), tip };
  if (f.state === 'full') return { market, text: 'history: the space set aside is full', tip: tl('Settings, General: more space, or delete what is kept.'), warn: true };
  if (f.state === 'unreachable') return { market, text: tlf('history: this network does not reach {0}', venue), tip, warn: true };
  return null;
}

let worker: Worker | null = null;
let hear: ((note: FillNote | null) => void) | null = null;
const post = (m: FillMessage) => worker?.postMessage(m);

/** The length the chart reads `timeframe` at, as the chart worker asks the exchange for it; null for none kept. */
export function fillInterval(market: string, timeframe: string): string | null {
  const ref = parseMarket(market);
  if (!ref) return null;
  const base = STORABLE.has(timeframe) ? timeframe : /^\d+d$/.test(timeframe) ? '1d' : /^\d+h$/.test(timeframe) ? '1h' : /^\d+m$/.test(timeframe) ? '1m' : null;
  const at = base && marketInterval(market, ref.venue, base);
  return at && STORABLE.has(at) ? at : null;
}

function start(): void {
  worker = new Worker(new URL('../engine/fill-worker.ts', import.meta.url), { type: 'module', name: 'tradoor-history' });
  worker.onmessage = (e: MessageEvent<FillStatus>) => hear?.(noteOf(e.data));
  const visible = () => post({ t: 'visible', on: document.visibilityState === 'visible' });
  document.addEventListener('visibilitychange', visible);
  visible();
  createRoot(() =>
    createEffect(() => {
      const s = historySettings();
      post({ t: 'settings', on: s.on, cap: s.mb * 1e6 });
    }),
  );
}

let timer: ReturnType<typeof setTimeout> | undefined;
let pending: FillMessage | null = null;

/** Fill `market` at the length `timeframe` reads, telling `to` what is done. */
export function follow(market: string, timeframe: string, to: (note: FillNote | null) => void): void {
  hear = to;
  const interval = fillInterval(market, timeframe);
  const m: FillMessage = interval ? { t: 'want', market, interval } : { t: 'drop' };
  if (worker) return post(m);
  pending = m;
  // The chart's own first calls go before any of the fill's.
  timer ??= setTimeout(() => {
    start();
    if (pending) post(pending);
  }, 8_000);
}

/** The kept history was deleted (Settings): looked at again. */
export const forgotten = (): void => post({ t: 'forgot' });
