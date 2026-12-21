/**
 * The trades the server keeps a day of for a few busy markets
 * (bins/server/src/tape.rs), an hour a file: `TDT1`, the price and size
 * decimals, then per trade the milliseconds since the one before, the price
 * in steps since the one before (both zigzag varints), and the size in steps
 * doubled, plus one where the buyer took it.
 */
export const TAPE_HOUR = 3_600_000;
/** The closed hours kept, besides the one filling. */
export const TAPE_HOURS = 24;
/** Ticks or ranges held per chart at most. Past it the oldest go. */
export const MAX_BARS = 100_000;

/** Each trade of an hour's file, oldest first; false where the file is not one. */
export function readTape(start: number, raw: Uint8Array, each: (time: number, price: number, qty: number, buy: boolean) => void): boolean {
  if (raw.length < 6 || String.fromCharCode(raw[0]!, raw[1]!, raw[2]!, raw[3]!) !== 'TDT1') return false;
  const [ps, qs] = [10 ** raw[4]!, 10 ** raw[5]!];
  let at = 6;
  const u = (): number => {
    let [out, scale] = [0, 1];
    for (;;) {
      const b = raw[at++];
      if (b === undefined) throw new RangeError('cut short');
      out += (b & 0x7f) * scale;
      if (b < 0x80) return out;
      scale *= 128;
    }
  };
  const i = (): number => {
    const n = u();
    return n % 2 ? -(n + 1) / 2 : n / 2;
  };
  let [time, price] = [start, 0];
  try {
    while (at < raw.length) {
      time += i();
      price += i();
      const q = u();
      each(time, price / ps, Math.floor(q / 2) / qs, q % 2 === 1);
    }
  } catch {
    return false;
  }
  return true;
}
