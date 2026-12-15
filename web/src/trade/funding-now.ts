/**
 * A perpetual's funding as it stands, for the Trade panel: the rate the next
 * settlement pays (positive where longs pay shorts), an hour's worth, and when
 * that is. Hyperliquid and Lighter both settle every hour, on the hour.
 * Read from the exchange's own public endpoint, a minute apart at most.
 */
import type { Network, Venue } from './protocol';

const HL: Record<Network, string> = { mainnet: 'https://api.hyperliquid.xyz', testnet: 'https://api.hyperliquid-testnet.xyz' };
const LIGHTER: Record<Network, string> = { mainnet: 'https://mainnet.zklighter.elliot.ai', testnet: 'https://testnet.zklighter.elliot.ai' };
const HOUR = 3_600_000;

/** The next settlement: the top of the next hour. */
export const nextFunding = (now: number): number => Math.floor(now / HOUR) * HOUR + HOUR;

/** `hh:mm:ss` until then. */
export const countdown = (ms: number): string => {
  const s = Math.max(0, Math.floor(ms / 1000));
  return [Math.floor(s / 3600), Math.floor(s / 60) % 60, s % 60].map((n) => String(n).padStart(2, '0')).join(':');
};

const seen = new Map<string, { at: number; rate: number | null }>();

/** The hourly rate for a coin, or null where the exchange gives none. Kept a minute. */
export async function fundingRate(venue: Venue, network: Network, coin: string): Promise<number | null> {
  const key = `${venue}|${network}|${coin}`;
  const kept = seen.get(key);
  if (kept && Date.now() - kept.at < 60_000) return kept.rate;
  let rate: number | null = null;
  try {
    if (venue === 'hyperliquid') {
      const res = await fetch(`${HL[network]}/info`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'metaAndAssetCtxs' }) });
      const [meta, ctxs] = (await res.json()) as [{ universe: { name: string }[] }, { funding?: string }[]];
      const i = meta.universe.findIndex((u) => u.name === coin);
      rate = i >= 0 && ctxs[i]?.funding !== undefined ? Number(ctxs[i]!.funding) : null;
    } else if (venue === 'bitget') {
      // The demo keeps the real exchange's rates. Bitget's is per funding interval (1, 4 or 8 hours): an hour is its share.
      const q = `category=USDT-FUTURES&symbol=${coin}USDT`;
      const [t, i] = await Promise.all([fetch(`https://api.bitget.com/api/v3/market/tickers?${q}`), fetch(`https://api.bitget.com/api/v3/market/instruments?${q}`)].map((p) => p.then((r) => r.json() as Promise<{ data?: Record<string, string>[] }>)));
      const r = t?.data?.[0]?.fundingRate;
      rate = r !== undefined && r !== '' ? Number(r) / (Number(i?.data?.[0]?.fundInterval) || 8) : null;
    } else if (venue === 'gate') {
      // The testnet's rates are made up: the real exchange's, per funding interval (seconds), an hour's share.
      const c = (await (await fetch(`https://api.gateio.ws/api/v4/futures/usdt/contracts/${coin}_USDT`)).json()) as { funding_rate?: string; funding_interval?: number };
      rate = c.funding_rate !== undefined ? Number(c.funding_rate) / ((Number(c.funding_interval) || 28_800) / 3600) : null;
    } else {
      // Lighter lists its rate beside other exchanges', each as eight hours' worth: an hour is an eighth.
      const res = await fetch(`${LIGHTER[network]}/api/v1/funding-rates`);
      const d = (await res.json()) as { funding_rates?: { exchange: string; symbol: string; rate: number }[] };
      const r = d.funding_rates?.find((x) => x.exchange === 'lighter' && x.symbol === coin);
      rate = r ? r.rate / 8 : null;
    }
  } catch {
    rate = kept?.rate ?? null;
  }
  if (rate !== null && !Number.isFinite(rate)) rate = null;
  seen.set(key, { at: Date.now(), rate });
  return rate;
}
