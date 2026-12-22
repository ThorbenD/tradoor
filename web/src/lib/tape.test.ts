/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import { readTape } from './tape.ts';

/** An hour's file as tape.rs writes it, before the gzip. */
function file(pd: number, qd: number, trades: [number, number, number, boolean][], start: number): Uint8Array {
  const out = [...'TDT1'].map((c) => c.charCodeAt(0));
  out.push(pd, qd);
  const u = (n: number): void => {
    while (n >= 0x80) {
      out.push((n % 0x80) | 0x80);
      n = Math.floor(n / 0x80);
    }
    out.push(n);
  };
  const i = (n: number): void => u(n < 0 ? -n * 2 - 1 : n * 2);
  let [at, price] = [start, 0];
  for (const [t, p, q, buy] of trades) {
    const steps = Math.round(p * 10 ** pd);
    i(t - at);
    i(steps - price);
    u(Math.round(q * 10 ** qd) * 2 + (buy ? 1 : 0));
    [at, price] = [t, steps];
  }
  return new Uint8Array(out);
}

Deno.test('an hour of the tape reads back trade by trade', () => {
  const start = 1_800_000_000_000 - (1_800_000_000_000 % 3_600_000);
  const trades: [number, number, number, boolean][] = [
    [start + 12, 84_000.1, 0.5, true],
    [start + 12, 83_999.7, 0.002, false],
    [start + 900, 84_003, 1.5, true],
    [start + 3_599_999, 84_001.2, 12, false],
  ];
  const read: [number, number, number, boolean][] = [];
  assertEquals(readTape(start, file(1, 3, trades, start), (t, p, q, b) => read.push([t, p, q, b])), true);
  assertEquals(read, trades);
});

Deno.test('a file that is not the tape, or is cut short, says so', () => {
  assertEquals(readTape(0, new TextEncoder().encode('<html>nope</html>'), () => {}), false);
  const whole = file(0, 0, [[5, 100_000, 1, true]], 0);
  assertEquals(readTape(0, whole.subarray(0, whole.length - 2), () => {}), false);
});
