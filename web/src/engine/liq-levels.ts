/**
 * The liquidation levels study's ladder: the server's estimate summed over
 * every exchange, ±30% of the price in rows of about a twenty-fifth of a
 * percent. The worker asks again each minute, as the server works it out.
 */

/** The server's windows, in the order of the study's `window` choice. */
export const LIQ_WINDOWS = ['12h', '1d', '3d', '7d', '14d', '30d'] as const;
/** The study's leverage choices as the server's bits: all, 5–10×, 20–25×, 50–100×. */
export const LIQ_LEV_BITS = [63, 3, 12, 48] as const;

/** The coin a market's map is of: `BTCUSDT` → `BTC`, `ETH-USD` → `ETH`, `1000PEPEUSDT` → `1000PEPE`. */
export function liqCoin(symbol: string): string {
  const bare = symbol.toUpperCase().split(/[-_/:]/)[0] ?? '';
  return bare.replace(/(USDT|USDC|FDUSD|BUSD|USD|PERP)$/, '') || bare;
}

/** What to ask the server for the chart's `liqmap` study on `symbol`, or '' when it shows none. */
export function liqQuery(studies: string, symbol: string): string {
  const study = studies.split(',').map((t) => t.trim().split(':')).find((t) => t[0] === 'liqmap');
  if (!study || !symbol) return '';
  const window = LIQ_WINDOWS[Number(study[1] ?? 1)] ?? '1d';
  const lev = LIQ_LEV_BITS[Number(study[4] ?? 0)] ?? 63;
  // The server's span and rows when left out are the chart's: ±30% in 1500 rows.
  return `/api/liq-map?merge=1&coin=${liqCoin(symbol)}&window=${window}&lev=${lev}`;
}
