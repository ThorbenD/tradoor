/**
 * Training: paper trading on Binance's USDT perpetuals at their live prices, the account kept by the server (bins/server/src/training.rs) —
 * one position a coin, isolated margin, Binance's fees, liquidation and
 * funding. What the page adds: the account's worth at the price it sees, the
 * positions drawn on the chart, and the statistics, read with the journal's.
 */
import type { DrawingPoint } from '../engine/protocol';
import { json } from '../lib/api';
import type { Style } from '../lib/drawing-style';
import type { Trade } from '../journal/model';

/** The coins a button away; every other Binance USDT perpetual is a search away. */
export const TRAINING_MARKETS = ['binance-perp:BTCUSDT', 'binance-perp:ETHUSDT', 'binance-perp:SOLUSDT'] as const;
/** A market training trades: one of Binance's USDT perpetuals. */
export const isTrainingMarket = (market: string): boolean => /^binance-perp:[A-Z0-9]{1,20}USDT$/.test(market);
export const symbolOfMarket = (market: string): string => market.split(':')[1] ?? market;
export const marketOfSymbol = (symbol: string): string => `binance-perp:${symbol}`;
/** `BTC` for `BTCUSDT`. */
export const coinOf = (symbol: string): string => symbol.replace(/USDT$/, '');

export type Side = 'long' | 'short';

export interface Quote {
  last: number;
  mark: number;
  /** The rate the next settlement takes, and when that is. */
  funding: number;
  nextFunding: number;
  at: number;
}

export interface Position {
  symbol: string;
  side: Side;
  qty: number;
  entry: number;
  leverage: number;
  margin: number;
  tp: number | null;
  sl: number | null;
  liquidation: number;
  openedAt: number;
  /** What its partial closes made so far, and the fees and funding it has paid (negative: taken). */
  realized: number;
  fees: number;
  funding: number;
}

export interface Order {
  id: number;
  symbol: string;
  side: 'buy' | 'sell';
  price: number;
  qty: number;
  tp: number | null;
  sl: number | null;
  createdAt: number;
}

export interface State {
  run: number;
  wallet: number;
  startedAt: number;
  start: number;
  leverage: Record<string, number>;
  maxLeverage: number;
  maker: number;
  taker: number;
  mmr: Record<string, number>;
  positions: Position[];
  orders: Order[];
  quotes: Record<string, Quote>;
}

/** A position from its first fill to flat. */
export interface ClosedTrade {
  id: number;
  symbol: string;
  side: Side;
  qty: number;
  entry: number;
  exit: number;
  leverage: number;
  margin: number;
  pnl: number;
  fees: number;
  funding: number;
  /** What it made: the closes, less fees, with funding. */
  net: number;
  reason: 'tp' | 'sl' | 'close' | 'liquidation' | 'reversed';
  tp: number | null;
  sl: number | null;
  openedAt: number;
  closedAt: number;
}

export interface Run {
  run: number;
  trades: number;
  net: number;
  from: number | null;
  to: number | null;
}

export interface History {
  run: number;
  current: number;
  trades: ClosedTrade[];
  runs: Run[];
}

export interface NewOrder {
  symbol: string;
  side: 'buy' | 'sell';
  type: 'market' | 'limit';
  qty: number;
  price?: number;
  tp?: number;
  sl?: number;
}

export const trainingApi = {
  state: () => json<State>('/api/training'),
  order: (o: NewOrder) => json<{ order?: number; filled?: { price: number; qty: number }; closed?: boolean }>('/api/training/orders', { method: 'POST', body: o }),
  cancel: (id: number) => json<{ id: number }>(`/api/training/orders/${id}`, { method: 'DELETE' }),
  close: (symbol: string, qty?: number) => json<{ price: number; qty: number; closed: boolean }>(`/api/training/positions/${symbol}/close`, { method: 'POST', body: qty === undefined ? {} : { qty } }),
  reverse: (symbol: string) => json<{ price: number; qty: number; side: Side | null }>(`/api/training/positions/${symbol}/reverse`, { method: 'POST' }),
  exits: (symbol: string, exits: { tp?: number | null; sl?: number | null }) => json<{ tp: number | null; sl: number | null }>(`/api/training/positions/${symbol}`, { method: 'PATCH', body: exits }),
  leverage: (symbol: string, leverage: number) => json<{ leverage: number }>(`/api/training/leverage/${symbol}`, { method: 'PUT', body: { leverage } }),
  reset: () => json<{ run: number }>('/api/training/reset', { method: 'POST' }),
  history: (run?: number) => json<History>(`/api/training/trades${run === undefined ? '' : `?run=${run}`}`),
};

export const REASON_LABEL: Record<ClosedTrade['reason'], string> = {
  tp: 'Take profit',
  sl: 'Stop loss',
  close: 'Closed',
  liquidation: 'Liquidated',
  reversed: 'Reversed',
};

const way = (side: Side): number => (side === 'long' ? 1 : -1);

/** What a position makes at `price`, still open. */
export const unrealized = (p: Position, price: number): number => (price - p.entry) * way(p.side) * p.qty;

/** That over its margin: Binance's return on equity. */
export const roe = (p: Position, price: number): number => (p.margin > 0 ? unrealized(p, price) / p.margin : 0);

/**
 * A closed training trade as the journal's statistics read one: its fees set
 * so the journal's own reckoning — exit less entry, less fees — comes to what
 * it netted, adds at other prices, partial closes and funding all in; its
 * margin as the risk, so an R is its return on margin; how it ended as the
 * strategy, to group by.
 */
export function asJournal(t: ClosedTrade): Trade {
  const gross = (t.exit - t.entry) * way(t.side) * t.qty;
  return {
    id: t.id,
    drawingId: null,
    tracked: false,
    leverage: 1,
    market: marketOfSymbol(t.symbol),
    side: t.side,
    timeframe: '1m',
    startAt: t.openedAt,
    entry: t.entry,
    stop: t.entry,
    target: t.exit,
    risk: t.margin,
    qty: t.qty,
    status: 'closed',
    openedAt: t.openedAt,
    closedAt: t.closedAt,
    exit: t.exit,
    fees: gross - t.net,
    auto: false,
    strategy: REASON_LABEL[t.reason],
    notes: '',
    createdAt: t.closedAt,
    updatedAt: t.closedAt,
    legs: [],
    fills: [],
  };
}

// ---------------------------------------------------------------- on the chart

export interface Shape {
  kind: string;
  points: DrawingPoint[];
  label: string | null;
  style: Style;
}

const MINUTE = 60_000;
/** The candle, one minute long unless `step` says otherwise, a moment falls in. */
export const candleOf = (ms: number, step = MINUTE): number => Math.floor(ms / step) * step;
const BULL = '#089981';
const BEAR = '#f23645';

/** A glyph on its own, centred on a price: a circle drawn with no ring and no fill, only its label. */
const glyph = (time: number, price: number, text: string, color: string, size: number): Shape => ({
  kind: 'circle',
  points: [{ time, price }],
  label: text,
  style: { color: '#00000000', width: 0, fillOn: false, textColor: color, textSize: size },
});

/**
 * The run's closed trades on the chart, clear and out of the candles' way, as
 * a strategy tester marks its trades: each an arrow at its entry — up for a
 * long, down for a short — a thin dashed line to where it got out, and a dot
 * there, the line and dot green for a gain and red for a loss; what it made,
 * and the rest, come up over either candle (see `marked`). The open position,
 * its exits and the resting orders are the order system's lines.
 */
export function shapes(trades: readonly ClosedTrade[], symbol: string, step = MINUTE): Shape[] {
  const out: Shape[] = [];
  for (const t of trades.filter((x) => x.symbol === symbol).slice(0, 60)) {
    const tone = t.net >= 0 ? BULL : BEAR;
    const entered = candleOf(t.openedAt, step);
    const closed = candleOf(t.closedAt, step);
    out.push({ kind: 'trendline', points: [{ time: entered, price: t.entry }, { time: closed, price: t.exit }], label: null, style: { color: `${tone}cc`, width: 1, dash: 'dashed' } });
    out.push(glyph(entered, t.entry, t.side === 'long' ? '▲' : '▼', t.side === 'long' ? BULL : BEAR, 14));
    out.push(glyph(closed, t.exit, '●', tone, 10));
  }
  return out;
}

/** The trades marked on or beside `candle` — entered or closed there — for the details over it. */
export function marked(trades: readonly ClosedTrade[], symbol: string, candle: number, step = MINUTE): ClosedTrade[] {
  const near = (ms: number) => Math.abs(candleOf(ms, step) - candle) <= step;
  return trades.filter((t) => t.symbol === symbol && (near(t.openedAt) || near(t.closedAt))).slice(0, 3);
}

/** `1,234.5` with the coin's decimals; `—` for nothing. */
export function price(v: number | null | undefined, decimals = 2): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return '—';
  return v.toLocaleString('en-US', { minimumFractionDigits: decimals, maximumFractionDigits: decimals });
}

/** `$1,234.56`, a sign only when below nothing: an amount held, not a gain. */
export function usd(v: number): string {
  if (!Number.isFinite(v)) return '—';
  return `${v < 0 ? '−' : ''}$${Math.abs(v).toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;
}

/** `+12.34%`. */
export function percent(v: number): string {
  if (!Number.isFinite(v)) return '—';
  return `${v > 0 ? '+' : v < 0 ? '−' : ''}${Math.abs(v * 100).toFixed(2)}%`;
}

/** A coin amount, as few figures as tell it. */
export const coins = (v: number): string => String(Number(v.toPrecision(6)));
