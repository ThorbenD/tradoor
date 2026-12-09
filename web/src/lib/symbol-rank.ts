/**
 * The order of the symbol picker's list: what a query matches, how much each
 * coin trades on every exchange, and the day's movers. Kept apart from the
 * picker so it can be tested without a page.
 */
import type { Product } from './api';

export type Kind = 'all' | 'perp' | 'spot';
/** What a market follows: coins, or what the server's catalogue marks (`class`). */
export type Category = 'all' | 'crypto' | NonNullable<Product['class']>;
/** The picker's groups in order: everything, the coins, then the rest. */
export const CATEGORIES: { id: Category; label: string }[] = [
  { id: 'all', label: 'All' },
  { id: 'crypto', label: 'Crypto' },
  { id: 'stock', label: 'Stocks' },
  { id: 'etf', label: 'ETFs' },
  { id: 'index', label: 'Indices' },
  { id: 'forex', label: 'Forex' },
  { id: 'commodity', label: 'Commodities' },
];
export const inCategory = (p: Product, c: Category): boolean => c === 'all' || (c === 'crypto' ? !p.class : p.class === c);

/** The groups a catalogue has markets in, worked out once a catalogue: a group with none is no tab. */
const grouped = new WeakMap<readonly Product[], typeof CATEGORIES>();
export function categoriesOf(products: readonly Product[]): typeof CATEGORIES {
  let held = grouped.get(products);
  if (!held) {
    const has = new Set(products.map((p) => p.class ?? 'crypto'));
    grouped.set(products, (held = CATEGORIES.filter((c) => c.id === 'all' || has.has(c.id))));
  }
  return held;
}
/** The list's order: the coins most traded, or the day's biggest moves up or down. */
export type Sort = 'popular' | 'gainers' | 'losers';
/** A mover that trades less than this a day is noise, not news. */
const MOVER_MIN_USD = 1_000_000;

export const DOLLARS = new Set(['USDT', 'USDC', 'USD', 'FDUSD', 'BUSD']);
/** Coins pegged to a currency: USDC/USDT trades billions and is no chart to browse — it is found when typed. */
const STABLE = new Set([...DOLLARS, 'TUSD', 'DAI', 'USDE', 'USDS', 'USD1', 'PYUSD', 'RLUSD', 'USDP', 'BFUSD', 'XUSD', 'EUR', 'EURI', 'EURC']);

/**
 * What an index perpetual is also called: trade.xyz's SP500 is the S&P 500,
 * its XYZ100 the Nasdaq-100. Found after a market spelled so: SPX is first the
 * coin SPX6900.
 */
const ALIASES: Record<string, string> = { SPX: 'SP500', US500: 'SP500', SPX500: 'SP500', NASDAQ: 'XYZ100', NDX: 'XYZ100', NAS100: 'XYZ100', US100: 'XYZ100', NQ: 'XYZ100', ES: 'SP500', JKSE: 'IHSG', COMPOSITE: 'IHSG' };

/** Common symbol prefixes that name no exchange of ours: `CRYPTOCAP:TOTAL2`, `TVC:VIX`. */
const PREFIXES = new Set(['CRYPTO', 'INDEX', 'CRYPTOCAP', 'TVC', 'CBOE', 'SP', 'NASDAQ', 'IDX']);

/** A coin under every name it trades as: Binance's 1000SHIB is Bybit's SHIB1000. Each name worked out once: the search asks for every market's on each keystroke. */
const coins = new Map<string, string>();
const coinOf = (base: string): string => {
  let coin = coins.get(base);
  if (coin === undefined) coins.set(base, (coin = base.replace(/^1(?:000)+(?=[A-Z])/, '').replace(/(?<=[A-Z])1(?:000)+$/, '')));
  return coin;
};

/** Each catalogue's popularity, worked out once: every open of the search asks again. */
const popular = new WeakMap<readonly Product[], Map<string, number>>();

/** Each coin's dollar turnover a day, every exchange and kind together — how much it is traded, not where. */
export function popularity(products: readonly Product[]): Map<string, number> {
  const held = popular.get(products);
  if (held) return held;
  const out = new Map<string, number>();
  popular.set(products, out);
  for (const p of products) {
    if (!DOLLARS.has(p.quote) || !p.quoteVolume24h) continue;
    const coin = coinOf(p.base);
    out.set(coin, (out.get(coin) ?? 0) + p.quoteVolume24h);
  }
  return out;
}

/** What one line of the list stands for: a coin, or a pair of currencies (EUR/USD and EUR/GBP are two). */
const lineOf = (p: Product): string => (p.class === 'forex' ? (p.base.length === 6 ? p.base : p.base + (DOLLARS.has(p.quote) ? 'USD' : p.quote)) : coinOf(p.base));
/** A stablecoin, unless a currency pair is meant: EUR/USD is no stablecoin. */
const stable = (p: Product): boolean => p.class !== 'forex' && STABLE.has(coinOf(p.base));

/** One market a coin: its most traded dollar market, where it has one. */
function perCoin(list: Product[]): Product[] {
  const best = new Map<string, Product>();
  const weight = (p: Product) => (DOLLARS.has(p.quote) ? 1e15 : 0) + (p.quoteVolume24h ?? 0);
  for (const p of list) {
    const coin = lineOf(p);
    const held = best.get(coin);
    if (!held || weight(p) > weight(held)) best.set(coin, p);
  }
  return [...best.values()];
}

/**
 * Exact symbol, then base, then prefixes, then substrings; ties by how much the
 * coin trades everywhere, then by the market's own turnover — so "SO" is SOL
 * before SONIC, and BTC's most traded market leads its others. With nothing
 * typed, each coin shows once, the most traded first; or the day's movers.
 * Every match is returned: the picker draws them a page at a time.
 * Words like "bybit" or "perp" in the query filter instead of matching, and
 * the common `EXCHANGE:SYMBOL` spelling works too: `BYBIT:XPLUSDT.P` is Bybit's perpetual.
 */
export function rank(
  products: readonly Product[],
  query: string,
  kindFilter: Kind,
  exchangeFilter: string | null,
  sort: Sort = 'popular',
  pop: Map<string, number> = new Map(),
  /** The exchanges a word of the query can name: `bybit btc`. */
  exchanges: readonly string[] = [],
  category: Category = 'all',
): Product[] {
  let exchange: string | null = exchangeFilter;
  let kind = kindFilter;
  const terms: string[] = [];
  for (let word of query.toUpperCase().split(/[\s/:-]+/).filter(Boolean)) {
    if (word.endsWith('.P')) {
      kind = 'perp';
      word = word.slice(0, -2);
    }
    if (exchanges.includes(word.toLowerCase())) exchange = word.toLowerCase();
    else if (word === 'PERP' || word === 'SPOT') kind = word.toLowerCase() as Kind;
    // Those prefixes name no exchange of ours — unless it is the whole query.
    else if (!PREFIXES.has(word) || query.trim().toUpperCase() === word) terms.push(word.replace(/\./g, '_').replace(/[^A-Z0-9_]/g, ''));
  }
  const needle = terms.join('');
  const alias = ALIASES[needle];
  const scored: [number, number, Product][] = [];
  for (const p of products) {
    if (kind !== 'all' && p.kind !== kind) continue;
    if (exchange && !p.venue.startsWith(exchange)) continue;
    if (!inCategory(p, category)) continue;
    let score = 1;
    if (needle) {
      if (p.symbol === needle) score = 100;
      else if (p.base === needle) score = 90;
      else if (alias && p.base === alias) score = 80;
      else if (p.symbol.startsWith(needle)) score = 70;
      else if (p.base.startsWith(needle)) score = 60;
      else if (p.symbol.includes(needle)) score = 30;
      else continue;
    }
    // Turnover is counted in the quote: a BTC/IDR market's runs to trillions
    // of rupiah, so among equals a dollar-quoted market comes first.
    scored.push([score + (DOLLARS.has(p.quote) ? 0.5 : 0), p.quoteVolume24h ?? 0, p]);
  }
  if (sort !== 'popular') {
    const movers = perCoin(scored.map((s) => s[2]).filter((p) => DOLLARS.has(p.quote) && !stable(p) && (p.quoteVolume24h ?? 0) >= MOVER_MIN_USD && p.changePct !== null));
    const way = sort === 'gainers' ? -1 : 1;
    return movers.sort((a, b) => way * (a.changePct! - b.changePct!));
  }
  // Each coin's turnover looked up once, not in every comparison: the name's
  // two regexes in the sort made each keystroke over 25,000 markets ~100 ms.
  const coinPop = (p: Product) => pop.get(coinOf(p.base)) ?? 0;
  if (!needle) {
    // Coins show once each, the busiest market; the other groups are short
    // enough to list every exchange's, a name's markets together.
    const listed = scored.map((s) => s[2]).filter((p) => !stable(p));
    return (category === 'all' || category === 'crypto' ? perCoin(listed) : listed)
      .map((p) => [coinPop(p), p.quoteVolume24h ?? 0, p] as const)
      .sort((a, b) => b[0] - a[0] || b[1] - a[1])
      .map((s) => s[2]);
  }
  const keyed = scored.map(([score, turnover, p]) => [score, coinPop(p), turnover, p] as const);
  keyed.sort((a, b) => b[0] - a[0] || b[1] - a[1] || b[2] - a[2]);
  return keyed.map((s) => s[3]);
}
