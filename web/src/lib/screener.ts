/**
 * The screener's rows as the server sends them (bins/server/src/screener.rs),
 * the query asking for a page of them, and the pages a scrolled window needs.
 */

/** The exchanges the screener reads, as bins/server/src/screener.rs does. */
export const SCREENER_VENUES = ['binance-perp', 'bybit-perp', 'okx-perp', 'bitget-perp', 'hyperliquid-perp'] as const;

/** Rows a request asks for: the page the panel loads at a time. */
export const PAGE = 50;

export interface ScreenerRow {
  market: string;
  last: number;
  c5: number | null;
  c60: number | null;
  c24: number | null;
  vol: number;
  oi: number | null;
  oic: number | null;
  /** Percent per eight hours. */
  fund: number | null;
  /** A day of half-hours, as the server writes them; see `linePoints`. */
  line: string;
}

export interface ScreenerPage {
  at: number;
  total: number;
  rows: ScreenerRow[];
  /** The classes among all the rows, whatever the filter: the choices worth offering. */
  classes: string[];
}

type Wire = [string, number, number | null, number | null, number | null, number, number | null, number | null, number | null, string];

export function readPage(body: { at: number; total: number; rows: Wire[]; classes?: string[] }): ScreenerPage {
  return {
    at: body.at,
    total: body.total,
    classes: body.classes ?? [],
    rows: body.rows.map(([market, last, c5, c60, c24, vol, oi, oic, fund, line]) => ({ market, last, c5, c60, c24, vol, oi, oic, fund, line })),
  };
}

export interface ScreenerQuery {
  sort: string;
  asc: boolean;
  abs: boolean;
  off: readonly string[];
  q: string;
  /** `crypto`, a class, or none for all. */
  cat?: string;
}

/** The path for page `page`; the same view asks the same path, so caches share it. */
export function pagePath(v: ScreenerQuery, page: number): string {
  // A saved layout's values are checked here, where they are used.
  const parts = [`sort=${/^[a-z0-9]{1,4}$/.test(v.sort) ? v.sort : 'vol'}`];
  if (v.asc) parts.push('asc=1');
  if (v.abs) parts.push('abs=1');
  const off = v.off.filter((o) => (SCREENER_VENUES as readonly unknown[]).includes(o));
  if (off.length) parts.push(`off=${[...off].sort().join(',')}`);
  const q = v.q.replace(/[^a-z0-9]/gi, '').toUpperCase().slice(0, 20);
  if (q) parts.push(`q=${q}`);
  if (v.cat && /^[a-z]{1,12}$/.test(v.cat)) parts.push(`cat=${v.cat}`);
  parts.push(`from=${page * PAGE}`, `n=${PAGE}`);
  return `/api/screener?${parts.join('&')}`;
}

/** The pages rows `first` to `last` fall on, of `total`. */
export function pagesFor(first: number, last: number, total: number): number[] {
  const end = Math.min(last, total - 1);
  if (end < 0) return [];
  const out: number[] = [];
  for (let p = Math.floor(Math.max(0, first) / PAGE); p <= Math.floor(end / PAGE); p++) out.push(p);
  return out;
}

const LEVELS = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_';
/** Half-hours a line needs before it is drawn: fewer is a tick at the right edge that says nothing. */
export const LINE_MIN = 6;

/** The line as points in a `w` by `h` box, gaps skipped; and whether it ends above where it starts.
 *  None until it holds `LINE_MIN` points (three hours, after the server starts recording a market). */
export function linePoints(line: string, w: number, h: number): { points: string; up: boolean } | null {
  const pts: [number, number][] = [];
  const step = line.length > 1 ? w / (line.length - 1) : 0;
  for (let i = 0; i < line.length; i++) {
    const level = LEVELS.indexOf(line[i]!);
    if (level < 0) continue;
    pts.push([i * step, h - 1 - (level / 63) * (h - 2)]);
  }
  if (pts.length < LINE_MIN) return null;
  return { points: pts.map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join(' '), up: pts[pts.length - 1]![1] <= pts[0]![1] };
}
