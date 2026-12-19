/**
 * Writing to the candles kept in this browser (candle-store): a closed month
 * encoded and counted, room made under the cap, and the settings the page set,
 * for the history fill (fill-worker) and for the charts' own fetches (kept.ts).
 * Apart from candle-store, which the page reads for its lengths alone.
 */
import { allHeld, forget, held, keep, mark, monthAfter, SETTINGS, type Held } from './candle-store';
import { encodeTdc, gzip } from './tdc-write';

/** Whether to keep history at all, and the bytes kept at most: as the fill was last told, else the defaults. */
export async function keepSettings(): Promise<{ on: boolean; cap: number }> {
  const s = (await held(SETTINGS)) as unknown as { on: boolean; cap: number } | null;
  return { on: s?.on !== false, cap: s?.cap ?? 500e6 };
}

export const storeSettings = (on: boolean, cap: number): Promise<void> => mark({ key: SETTINGS, on, cap } as unknown as Held);

/** Room for `need` more bytes under `cap`: the markets read longest ago let go, never `key`. */
export async function makeRoom(key: string, need: number, cap: number): Promise<boolean> {
  const all = (await allHeld()).sort((a, b) => a.usedAt - b.usedAt);
  let total = all.reduce((sum, h) => sum + h.bytes, 0) + need;
  for (const h of all) {
    if (total <= cap) break;
    if (h.key === key) continue;
    await forget(h.market);
    total -= (await allHeld()).length === all.length ? 0 : h.bytes;
  }
  return total <= cap;
}

/** A month's bars (`[time, open, high, low, close, volume, buy]`) written and counted. `ok` false when the browser would not keep them. */
export async function storeMonth(h: Held, month: number, rows: number[][]): Promise<{ held: Held; ok: boolean }> {
  const col = (k: number, missing = Number.NaN) => Float64Array.from(rows, (r) => r[k] ?? missing);
  const bytes = encodeTdc(h.interval, { time: col(0), open: col(1), high: col(2), low: col(3), close: col(4), volume: col(5), buy: col(6, -1) });
  if (!bytes) return { held: h, ok: true };
  const data = await gzip(bytes);
  const next: Held = { ...h, from: Math.min(h.from, month), to: Math.max(h.to, monthAfter(month)), bytes: h.bytes + data.length };
  return { held: next, ok: await keep({ key: h.key, month, data }, next) };
}
