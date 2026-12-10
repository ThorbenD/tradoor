/**
 * The history fill's share of each exchange, as this browser's address: the
 * page's own rules of crates/limits. The exchanges count every call from this
 * address — the reader's charts, book and tape as well — so the fill takes a
 * quarter of what each allows and leaves the rest to them; a 429 stops it at
 * that exchange for a minute, doubling while it keeps refusing, a ban (418)
 * ten minutes at least; and where an answer says what the address has used
 * (Binance's `X-MBX-USED-WEIGHT-1M`, Bybit's limit headers) past three
 * quarters, it waits for the window to turn. Nothing is asked while it waits.
 */

/** What each exchange allows one address a minute, in its own unit: the figures crates/limits uses. */
const ALLOW: Record<string, number> = {
  'api.binance.com': 6000,
  'data-api.binance.vision': 6000,
  'fapi.binance.com': 2400,
  'dapi.binance.com': 2400,
  'fapi.asterdex.com': 2400,
  'sapi.asterdex.com': 2400,
  'api.bybit.com': 3600,
  'www.okx.com': 600,
  'api.bitget.com': 1200,
  'api.hyperliquid.xyz': 1200,
  'api.kraken.com': 60,
  'api.gateio.ws': 1200,
  'api.hbdm.com': 1200,
  'api.huobi.pro': 1200,
  'api.exchange.coinbase.com': 600,
  'www.bitstamp.net': 1000,
  'openapi.blofin.com': 500,
  'api.upbit.com': 600,
  'api.bithumb.com': 600,
  'api.crypto.com': 600,
  'api-glb.hashkey.com': 300,
  'api.orderly.org': 300,
  'mainnet.zklighter.elliot.ai': 240,
};
const DEFAULT_ALLOW = 300;
/** The fill's share of each allowance. */
export const SHARE = 0.25;

/** What a candle request weighs: Binance's and Aster's by page size, Hyperliquid's by bars, the rest one. */
export function weightOf(url: string): number {
  const u = new URL(url);
  const limit = Number(u.searchParams.get('limit') ?? 500);
  if (/^(f|d)api\.binance\.com$|asterdex\.com$/.test(u.host)) return limit < 100 ? 1 : limit < 500 ? 2 : limit <= 1000 ? 5 : 10;
  if (/binance\.(com|vision)$/.test(u.host)) return 2;
  if (u.host === 'api.hyperliquid.xyz') return 103;
  return 1;
}

interface Slot {
  tokens: number;
  at: number;
  pausedUntil: number;
  strikes: number;
}

export class FillLimits {
  private readonly slots = new Map<string, Slot>();

  constructor(private readonly share = SHARE) {}

  private slot(host: string, now: number): Slot {
    const budget = (ALLOW[host] ?? DEFAULT_ALLOW) * this.share;
    // Two seconds of the share at once: some exchanges count in windows that short (OKX, 20 calls in 2 s).
    const capacity = budget / 30;
    let s = this.slots.get(host);
    if (!s) this.slots.set(host, (s = { tokens: capacity, at: now, pausedUntil: 0, strikes: 0 }));
    s.tokens = Math.min(capacity, s.tokens + ((now - s.at) * budget) / 60_000);
    s.at = now;
    return s;
  }

  /** How long to wait before a request of `weight` may go, the room taken now. */
  reserve(host: string, weight: number, now = Date.now()): number {
    const s = this.slot(host, now);
    const budget = (ALLOW[host] ?? DEFAULT_ALLOW) * this.share;
    const paused = Math.max(0, s.pausedUntil - now);
    const short = Math.max(0, weight - s.tokens);
    s.tokens -= weight;
    return paused + Math.ceil((short * 60_000) / budget);
  }

  /** Until when `host` is left alone; 0 when it is not. */
  pausedUntil(host: string, now = Date.now()): number {
    const at = this.slots.get(host)?.pausedUntil ?? 0;
    return at > now ? at : 0;
  }

  /** What an answer said. `header` reads the answer's headers. */
  heard(host: string, status: number, header: (name: string) => string | null, now = Date.now()): void {
    const s = this.slot(host, now);
    const said = Number(header('retry-after')) * 1000 || 0;
    if (status === 429 || status === 418) {
      s.strikes += 1;
      const ban = status === 418;
      const least = ban ? 600_000 : 60_000;
      const ms = Math.max(said, Math.min(ban ? 86_400_000 : 3_600_000, Math.max(said, least) * 2 ** Math.min(10, s.strikes - 1)));
      s.pausedUntil = Math.max(s.pausedUntil, now + ms);
      s.tokens = Math.min(s.tokens, 0);
      return;
    }
    if (status >= 200 && status < 300 && now >= s.pausedUntil) s.strikes = 0;
    const used = usedOf(host, header, now);
    if (used && used.used >= used.limit * 0.75 && used.reset > now) s.pausedUntil = Math.max(s.pausedUntil, used.reset);
  }
}

/** What the exchange says this address has used of its window, where it lets a page read it. */
export function usedOf(host: string, header: (name: string) => string | null, now: number): { used: number; limit: number; reset: number } | null {
  const num = (name: string) => {
    const v = header(name);
    return v === null || v.trim() === '' ? null : Number(v);
  };
  if (/binance\.com$|asterdex\.com$/.test(host)) {
    const used = num('x-mbx-used-weight-1m');
    return used === null ? null : { used, limit: ALLOW[host] ?? 2400, reset: (Math.floor(now / 60_000) + 1) * 60_000 };
  }
  if (host === 'api.bybit.com') {
    const limit = num('x-bapi-limit');
    const left = num('x-bapi-limit-status');
    if (limit === null || left === null) return null;
    return { used: limit - left, limit, reset: num('x-bapi-limit-reset-timestamp') ?? now + 5_000 };
  }
  return null;
}
