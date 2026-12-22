/**
 * The order book heatmap: what rested in the book at each price, sampled every
 * few seconds while the chart shows it, drawn under the candles. Only real size
 * lights up, in a few clear bands; thin liquidity stays the chart's background.
 * Recorded in this browser from the moment it is switched on: the exchanges
 * keep no history of their books. Sampling the book is the page's; the rest
 * is worked out in Rust, in the heatmap's worker (crates/heatmap-wasm), whose
 * numbers here must match it.
 */
import type { Venue } from './markets';

/** A sample of the book this often: the finest column of the heatmap. */
export const SAMPLE_MS = 3_000;
/** Columns kept at each width: three hours at the finest width. */
export const COLUMNS = (3 * 3_600_000) / SAMPLE_MS;
/** Available tape widths, widest first. */
export const WIDTHS = [3_600_000, 900_000, 300_000, 60_000, 15_000, SAMPLE_MS] as const;

/** Match the candle, or use the widest columns that fit evenly inside it. */
export const columnWidth = (barMs: number): number => WIDTHS.find((w) => barMs >= w && barMs % w === 0) ?? SAMPLE_MS;

/** Price rows a column holds, centred on the price when it was taken. */
export const ROWS = 1024;
/** The row the price is in: under it bids alone, over it asks alone (the book never crosses), in it both. */
export const MID = ROWS / 2;

export type HeatPriceRange = 'standard' | 'wide';
const WIDE_FACTOR = 4;

/** Match the archive's price grid so its original rows fit into the wider rows. */
export function heatArchive(market: string, steps: ReadonlyMap<string, number>) {
  const exact = steps.get(market);
  if (exact !== undefined) return { market, step: exact, target: exact };
  if (!market.startsWith('wide/')) return undefined;
  const standard = market.slice('wide/'.length);
  const step = steps.get(standard);
  return step === undefined ? undefined : { market: standard, step, target: step * WIDE_FACTOR };
}

/**
 * A row's height is about 0.008% of the price, rounded for the market and
 * never finer than its tick. Wide covers about four times the price span.
 */
export function heatStep(price: number, tick = 0, range: HeatPriceRange = 'standard'): number {
  if (!(price > 0)) return 0;
  const want = Math.max(price * 0.00008 * (range === 'wide' ? WIDE_FACTOR : 1), tick);
  const pow = 10 ** Math.floor(Math.log10(want));
  const step = [1, 2, 2.5, 5, 10].map((m) => m * pow).find((s) => s >= want * 0.999) ?? 10 * pow;
  return tick > 0 ? Math.max(tick, Math.round(step / tick) * tick) : step;
}

export interface Column {
  /** The global row the first of `sizes` is: rows are `floor(price / step)`. */
  base: number;
  /** Size resting in each row, in coins, both sides of the book. */
  sizes: Float32Array;
  /** How much of row MID is bids: the rest of it is asks. */
  bid: number;
  /** Aggregated, the prices covered by every live book. Outside, coverage is partial. */
  reach?: [number, number];
}

type Levels = Iterable<[number, number]>;

/** A recording's key names every book that must contribute to a sample. */
export function completeBooks<T extends { synced: boolean; bids: { size: number }; asks: { size: number } }>(
  flows: readonly { state: { book: string }; book: T }[],
): T[] | undefined {
  if (flows.every(({ state, book }) => state.book === 'live' && book.synced && book.bids.size && book.asks.size)) {
    return flows.map(({ book }) => book);
  }
}

/** Decimal steps can put an exact tick boundary a rounding error below its row. */
function priceRow(price: number, step: number): number {
  const row = price / step;
  return Math.floor(row + row * Number.EPSILON);
}

/**
 * Books' levels summed into rows of `step`, the price `mid` in the middle row:
 * one book, or several — the same coin on other exchanges, aggregated. Sizes
 * are in coins, as each book is read (lib/orderflow turns contracts into coins).
 *
 * Exchanges send books of different depth. Sum only reported levels, and mark
 * where every book covers the same prices. Beyond that interval the sum can
 * understate the actual liquidity because some books are shallower.
 */
export function sample(books: readonly { bids: Levels; asks: Levels }[], step: number, mid: number): Column {
  const base = priceRow(mid, step) - MID;
  const sizes = new Float32Array(ROWS);
  let [lo, hi] = [-Infinity, Infinity];
  let bid = 0;
  for (const book of books) {
    let [low, high] = [Infinity, -Infinity];
    for (const side of [book.bids, book.asks]) {
      const bids = side === book.bids;
      for (const [price, size] of side) {
        if (!(size > 0)) continue;
        if (bids && price < low) low = price;
        if (!bids && price > high) high = price;
        const r = priceRow(price, step) - base;
        if (r >= 0 && r < ROWS) {
          sizes[r]! += size;
          if (r === MID && bids) bid += size;
        }
      }
    }
    lo = Math.max(lo, low);
    hi = Math.min(hi, high);
  }
  return books.length > 1 && lo < hi ? { base, sizes, bid, reach: [lo, hi] } : { base, sizes, bid };
}

export type HeatKind = 'spot' | 'perp';
export type HeatLayer = HeatKind | 'combined';
export const HEAT_KINDS = ['spot', 'perp'] as const;

export const heatKind = (market: string): HeatKind => market.split(':', 1)[0]?.endsWith('-spot') ? 'spot' : 'perp';

/** In split mode, include the same exchange's other kind when it lists the coin. */
export function autoVenues(own: Venue, listed: readonly { venue: Venue }[]): Set<Venue> {
  const [exchange, kind] = own.split('-');
  const twin = `${exchange}-${kind === 'spot' ? 'perp' : 'spot'}`;
  const other = listed.find(({ venue }) => venue === twin);
  return new Set(other ? [own, other.venue] : [own]);
}

/** Only this exact set of books can fill its history. The server records single markets. */
export function fillSources(market: string): { server: boolean; stored: [string] } {
  return { server: !market.includes('+'), stored: [market] };
}

export interface HeatScale {
  colormap: string;
  priceRange: HeatPriceRange;
  /** The intensity range, in the unit shown: 0 for the one worked out from the book. */
  min: number;
  max: number;
}

export interface HeatSource extends HeatScale {
  visible: boolean;
}

/** Settings as stored on the chart: `key=value;…`, every key optional. */
export interface HeatSettings extends HeatScale {
  /** Version of the default colours used by the saved settings. */
  look: number;
  mode: 'split' | 'combined';
  sources: Record<HeatKind, HeatSource>;
  /** Bends the colours between the two: under 1 brings out the middle sizes. */
  gamma: number;
  opacity: number;
  /** HD a cell a row; SD four rows a cell, for higher timeframes. */
  resolution: 'hd' | 'sd';
  /** How much the worked-out range lights: `high` more, `low` only the biggest walls. */
  sensitivity: 'high' | 'med' | 'low';
  /** Show the live book beside the heatmap. */
  show: 'heat' | 'both';
  /** The book's two sides: summed in the colormap, apart in bids' and asks' colours, or one alone. */
  sides: 'together' | 'apart' | 'bids' | 'asks';
  /** Each cell's size written in it, where it is big enough. */
  cellValues: boolean;
  /** Sizes short: 1.2K. */
  compact: boolean;
  /** Sizes in the quote currency rather than the coin. */
  quote: boolean;
  /** The magnifier on the cells under the pointer, and how many a side. */
  lens: boolean;
  lensGrid: 3 | 5;
  /** The range slider and settings on the chart. */
  toolbar: boolean;
  /** The latest column carried on to the right: off, to the edge, or so many bars. */
  extend: 'off' | 'viewport' | 'bars';
  extendBars: number;
  /** The book now's colours, asks and bids: empty follows the candles. */
  askColor: string;
  bidColor: string;
  /** Other venues to include; `auto` adds the same exchange's twin in split mode. */
  exchanges: string;
}

export const HEAT_DEFAULTS: HeatSettings = {
  look: 2,
  mode: 'split',
  sources: {
    spot: { visible: true, colormap: 'abyss', priceRange: 'standard', min: 0, max: 0 },
    perp: { visible: true, colormap: 'abyss', priceRange: 'standard', min: 0, max: 0 },
  },
  colormap: 'abyss',
  priceRange: 'standard',
  min: 0,
  max: 0,
  gamma: 1,
  opacity: 1,
  resolution: 'hd',
  sensitivity: 'med',
  show: 'heat',
  sides: 'together',
  cellValues: true,
  compact: true,
  quote: true,
  lens: true,
  lensGrid: 3,
  toolbar: false,
  extend: 'off',
  extendBars: 10,
  askColor: '',
  bidColor: '',
  exchanges: 'auto',
};

export const heatScale = (s: HeatSettings, layer: HeatLayer): HeatScale => layer === 'combined' ? s : s.sources[layer];

/** A colour as stored: hex or rgb(a), nothing that would break the `key=value;` list. */
const COLOUR = /^(#[0-9a-f]{3,8}|rgba?\([0-9., ]{5,40}\))$/i;

const num = (v: string, lo: number, hi: number): number | null => {
  const n = Number(v);
  return v !== '' && Number.isFinite(n) && n >= lo && n <= hi ? n : null;
};

/** A typed intensity bound. Clearing a bound returns it to automatic. */
export function parseHeatBound(text: string): number | null {
  const raw = text.trim();
  if (!raw) return 0;
  const match = /^([\d.,\s]+?)\s*([kmb])?$/i.exec(raw);
  if (!match) return null;
  const [, amount = '', suffix] = match;
  const grouped = /^(\d{1,3})([.,\s])\d{3}(?:\2\d{3})*(?:([.,])\d+)?$/.exec(amount);
  const decimal = grouped?.[3];
  const sep = grouped?.[2];
  let value = amount;
  if (sep && sep !== decimal && (decimal || (!suffix && grouped[1] !== '0') || sep.trim() === '')) {
    value = amount.split(sep).join('');
  }
  if (!/^(?:\d+(?:[.,]\d+)?|[.,]\d+)$/.test(value)) return null;
  const exponent = { k: 3, m: 6, b: 9 }[suffix?.toLowerCase() ?? ''] ?? 0;
  return num(`${value.replace(',', '.')}e${exponent}`, 0, 1e15);
}

export function readHeat(raw: string | undefined): HeatSettings {
  const s: HeatSettings = {
    ...HEAT_DEFAULTS,
    sources: { spot: { ...HEAT_DEFAULTS.sources.spot }, perp: { ...HEAT_DEFAULTS.sources.perp } },
  };
  if (raw === undefined) return s;
  // Old configurations may omit these settings.
  s.mode = 'combined';
  s.show = 'both';
  const one = <T extends string>(v: string, of: readonly T[]): T | null => (of.includes(v as T) ? (v as T) : null);
  const parts = raw.split(';');
  for (const part of parts) {
    const [k = '', v = ''] = part.split('=');
    const [kind, field] = k.split('.');
    if (kind === 'spot' || kind === 'perp') {
      const source = s.sources[kind];
      if (field === 'colormap' && Object.hasOwn(COLORMAPS, v)) source.colormap = v;
      else if (field === 'min' || field === 'max') source[field] = num(v, 0, 1e15) ?? 0;
      else if (field === 'visible') source.visible = v !== '0';
      else if (field === 'priceRange') source.priceRange = v === 'wide' ? 'wide' : 'standard';
    } else if (k === 'mode') s.mode = one(v, ['split', 'combined'] as const) ?? s.mode;
    else if (k === 'colormap' && Object.hasOwn(COLORMAPS, v)) s.colormap = v;
    else if (k === 'priceRange') s.priceRange = v === 'wide' ? 'wide' : 'standard';
    else if (k === 'min' || k === 'max') s[k] = num(v, 0, 1e15) ?? 0;
    else if (k === 'gamma') s.gamma = num(v, 0.2, 5) ?? 1;
    else if (k === 'opacity') s.opacity = num(v, 0.1, 1) ?? 1;
    else if (k === 'resolution') s.resolution = one(v, ['hd', 'sd'] as const) ?? s.resolution;
    else if (k === 'sensitivity') s.sensitivity = one(v, ['high', 'med', 'low'] as const) ?? s.sensitivity;
    else if (k === 'show') s.show = v === 'profile' ? 'both' : one(v, ['heat', 'both'] as const) ?? s.show;
    else if (k === 'sides') s.sides = one(v, ['together', 'apart', 'bids', 'asks'] as const) ?? s.sides;
    else if (k === 'extend') s.extend = one(v, ['off', 'viewport', 'bars'] as const) ?? s.extend;
    else if (k === 'extendBars') s.extendBars = Math.round(num(v, 1, 500) ?? s.extendBars);
    else if (k === 'lensGrid') s.lensGrid = v === '5' ? 5 : 3;
    else if (k === 'askColor' || k === 'bidColor') s[k] = COLOUR.test(v) ? v : '';
    // Every exchange may be chosen: no more than there are venues, each once.
    else if (k === 'exchanges') s.exchanges = v === 'auto' ? v : [...new Set(v.split(',').filter((e) => /^[a-z]+-(spot|perp)$/.test(e)))].slice(0, 64).join(',');
    else if (k === 'cellValues' || k === 'compact' || k === 'quote' || k === 'lens' || k === 'toolbar') s[k] = v !== '0';
    // Before the intensity range: sizes in dollars or coins.
    else if (k === 'usd') s.quote = v !== '0';
  }
  if (!s.exchanges && !parts.some((part) => part.startsWith('mode='))) s.exchanges = 'auto';
  if (!parts.includes('look=2')) {
    if (s.colormap === 'ember') s.colormap = 'abyss';
    if (s.sources.spot.colormap === 'fire') s.sources.spot.colormap = 'abyss';
    if (s.sources.perp.colormap === 'ice') s.sources.perp.colormap = 'abyss';
  }
  return s;
}

export const writeHeat = ({ sources, ...settings }: HeatSettings): string =>
  [...Object.entries(settings), ...HEAT_KINDS.flatMap((kind) => Object.entries(sources[kind]).map(([k, v]) => [`${kind}.${k}`, v]))]
    .map(([k, v]) => `${k}=${typeof v === 'boolean' ? (v ? 1 : 0) : v}`)
    .join(';');

/** Each colormap dark to bright, as stops: a dark start keeps the candles the brightest thing on the chart. */
export const COLORMAPS: Record<string, { name: string; stops: number[] }> = {
  abyss: { name: 'Abyss', stops: [0x0a1030, 0x122a6e, 0x1d5fc4, 0x22a8ec, 0x7fe3ff, 0xffffff] },
  fire: { name: 'Fire', stops: [0x261011, 0x681510, 0xa62314, 0xdf4518, 0xff932d, 0xffedb5] },
  ember: { name: 'Ember', stops: [0x3a1420, 0x7a2a22, 0xc2502a, 0xf08a2c, 0xffc94a, 0xfff2b0] },
  thermal: { name: 'Thermal', stops: [0x1a0b2e, 0x4b1670, 0x9c2a6e, 0xe0533a, 0xf9a826, 0xfffbd0] },
  magma: { name: 'Magma', stops: [0x120c26, 0x3b1260, 0x80256f, 0xc63e5c, 0xf8805a, 0xfcfdbf] },
  gold: { name: 'Gold', stops: [0x1c1708, 0x4a3a10, 0x8c6a14, 0xcf9e1f, 0xf5d050, 0xfff6c8] },
  ice: { name: 'Ice', stops: [0x10233f, 0x16486e, 0x1f7aa0, 0x34b1c9, 0x7fdfe6, 0xe6fbff] },
  ocean: { name: 'Ocean', stops: [0x0b1c2c, 0x0f3d4c, 0x116a64, 0x2a9d78, 0x7fd18c, 0xe8f9c8] },
  moss: { name: 'Moss', stops: [0x13261c, 0x1f4a2c, 0x2f7a3c, 0x55ad4a, 0xa6d85a, 0xf0fbb0] },
  mono: { name: 'Mono', stops: [0x222428, 0x3c4048, 0x5e646e, 0x8c929c, 0xc2c7ce, 0xffffff] },
};

/**
 * A colormap's 256 colours, `[r, g, b, a]` each. On dark charts the faint end
 * gives liquidity a dark floor. On light charts it fades into the background.
 */
export function colormap(name: string, light = false): [number, number, number, number][] {
  return ramp(COLORMAPS[Object.hasOwn(COLORMAPS, name) ? name : 'abyss']!.stops, light);
}

/** A side's ramp from its colour (`#rrggbb`): dark and faint, to the colour, to near white for the walls. */
export function sideStops(hex: string): number[] {
  const v = Number.parseInt(hex.replace('#', '').slice(0, 6), 16) || 0;
  const at = (f: number, white: number) =>
    [16, 8, 0].reduce((w, sh) => {
      const c = (v >> sh) & 255;
      return w | (Math.round(Math.min(255, c * f + (255 - c * f) * white)) << sh);
    }, 0);
  return [at(0.22, 0), at(0.5, 0), at(0.8, 0), at(1, 0), at(1, 0.35), at(1, 0.75)];
}

/** Stops spread over 256 colours, `[r, g, b, a]` each. */
export function ramp(stops: readonly number[], light = false): [number, number, number, number][] {
  const ch = (c: number, s: number) => (c >> s) & 255;
  return Array.from({ length: 256 }, (_, i) => {
    const t = i / 255;
    const at = t * (stops.length - 1);
    const j = Math.min(stops.length - 2, Math.floor(at));
    const f = at - j;
    const [a, b] = [stops[j]!, stops[j + 1]!];
    const mix = (s: number) => Math.round(ch(a, s) + (ch(b, s) - ch(a, s)) * f);
    return [mix(16), mix(8), mix(0), Math.round(255 * (light ? 0.15 + 0.85 * t * t : 0.85 + 0.15 * t))];
  });
}

/** A colormap as ImageData words: bytes r, g, b, a in a little-endian word, backwards. */
export const lutWords = (name: string, light = false): Uint32Array => words(colormap(name, light));

/** Colours as ImageData words: bytes r, g, b, a in a little-endian word, backwards. */
export const words = (colours: [number, number, number, number][]): Uint32Array => Uint32Array.from(colours, ([r, g, b, a]) => ((a << 24) | (b << 16) | (g << 8) | r) >>> 0);

/** Whether a colour (`#rrggbb`) is a light one: a chart on it wants the heatmap's light colours. */
export function isLight(hex: string): boolean {
  const v = Number.parseInt(hex.replace('#', '').slice(0, 6), 16);
  if (!Number.isFinite(v)) return false;
  const [r, g, b] = [(v >> 16) & 255, (v >> 8) & 255, v & 255];
  return 0.2126 * r + 0.7152 * g + 0.0722 * b > 140;
}

export const css = ([r, g, b, a]: [number, number, number, number]): string => `rgba(${r},${g},${b},${(a / 255).toFixed(2)})`;

/** `12.3M`, `850K`, `4.2`: a size short enough for a cell. */
export function short(v: number): string {
  const a = Math.abs(v);
  if (a >= 1e9) return `${(v / 1e9).toFixed(a >= 1e10 ? 0 : 1)}B`;
  if (a >= 1e6) return `${(v / 1e6).toFixed(a >= 1e7 ? 0 : 1)}M`;
  if (a >= 1e3) return `${(v / 1e3).toFixed(a >= 1e4 ? 0 : 1)}K`;
  return a >= 10 ? v.toFixed(0) : a >= 1 ? v.toFixed(1) : v.toPrecision(2);
}
