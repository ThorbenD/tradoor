/**
 * The chart's reader of the candles this browser keeps (candle-store): a file
 * of its own, loaded by the chart worker the first time a chart pages back
 * through an exchange — every visitor's worker would carry it otherwise.
 */
import { held, months, monthAfter, monthOf, touch } from './candle-store';
import type { Cols } from './history';

const inflate = async (bytes: Uint8Array): Promise<Uint8Array> => new Uint8Array(await new Response(new Blob([bytes as Uint8Array<ArrayBuffer>]).stream().pipeThrough(new DecompressionStream('gzip'))).arrayBuffer());

/** See history.ts `readKept`: `decode` is the chart's own partition decoder. */
export async function read(key: string, before: number, want: number, decode: (bytes: Uint8Array) => Cols) {
  const h = await held(key);
  // Kept, and reaching up to the chart's oldest bar: nothing left between them.
  if (!h || before > h.to || before <= h.from) return null;
  void touch(key);
  const last = monthOf(before - 1);
  const parts: Cols[] = [];
  let rows = 0;
  let first = last;
  for (let m = last; m >= h.from && rows < want; m = monthAfter(m, -1)) {
    const [record] = await months(key, m, m);
    if (!record) break;
    const cols = decode(await inflate(record.data));
    parts.unshift(cols);
    rows += cols.time.length;
    first = m;
  }
  return parts.length === 0 ? null : { parts, all: h.listed && first <= h.from };
}

// Bundled as a file of its own (worker.ts), which keeps no exports: the engine finds it here.
(self as unknown as { tradoorKept: typeof read }).tradoorKept = read;
