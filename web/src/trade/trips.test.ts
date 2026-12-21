import { assert, assertAlmostEquals, assertEquals } from 'jsr:@std/assert';
import { tripsOf } from './trips.ts';
import type { Fill } from './protocol.ts';

let tid = 0;
const fill = (time: number, buy: boolean, size: number, price: number, fee = 0): Fill => ({ coin: 'BTC', price, size, buy, time, dir: '', pnl: 0, fee, oid: 0, tid: ++tid, crossed: true });
const M = 'hyperliquid-perp:BTCUSD';

Deno.test('a long opened and closed is one round trip, a win', () => {
  const t = tripsOf([fill(1, true, 1, 100, 0.1), fill(2, false, 1, 110, 0.1)], 0, 'k', M, 10);
  assertEquals(t.length, 1);
  assertEquals(t[0]!.side, 'long');
  assertEquals([t[0]!.entry, t[0]!.exit, t[0]!.qty, t[0]!.openedAt, t[0]!.closedAt], [100, 110, 1, 1, 2]);
  assertAlmostEquals(t[0]!.fees, 0.2);
  assertEquals(t[0]!.source, 'k:1');
});

Deno.test('adding to it and closing in parts averages both sides', () => {
  const t = tripsOf([fill(1, true, 1, 100), fill(2, true, 1, 110), fill(3, false, 1, 120), fill(4, false, 1, 130)], 0, 'k', M, 1);
  assertEquals(t.length, 1);
  assertEquals([t[0]!.entry, t[0]!.exit, t[0]!.qty], [105, 125, 2]);
});

Deno.test('one fill past flat closes the long and opens a short with the rest', () => {
  const t = tripsOf([fill(1, true, 1, 100), fill(2, false, 3, 90, 3)], -2, 'k', M, 1);
  assertEquals(t.length, 2);
  assertEquals([t[0]!.side, t[0]!.exit, t[0]!.closedAt], ['long', 90, 2]);
  assertAlmostEquals(t[0]!.fees, 1, 1e-9, 'its share of the fee');
  assertEquals([t[1]!.side, t[1]!.entry, t[1]!.qty, t[1]!.closedAt], ['short', 90, 2, undefined]);
  assertAlmostEquals(t[1]!.fees, 2, 1e-9);
});

Deno.test('a trade begun before the history reaches is left out, not guessed', () => {
  // Held 1 before these fills: the sell closes a trade whose entry is not here.
  const t = tripsOf([fill(1, false, 1, 105), fill(2, true, 2, 100)], 2, 'k', M, 1);
  assertEquals(t.length, 1);
  assertEquals([t[0]!.side, t[0]!.entry, t[0]!.qty, t[0]!.exit], ['long', 100, 2, undefined]);
});

Deno.test('a position still held is an open trade', () => {
  const t = tripsOf([fill(5, false, 0.5, 200)], -0.5, 'k', M, 5);
  assertEquals(t.length, 1);
  assert(t[0]!.exit === undefined && t[0]!.closedAt === undefined);
  assertEquals([t[0]!.side, t[0]!.leverage], ['short', 5]);
});

Deno.test("a trip's fills: the entry, adds, and each part out a take or a cut by the average entry", () => {
  const MIN = 60_000;
  const t = tripsOf([fill(0, true, 1, 100), fill(1_000, true, 1, 100), fill(5 * MIN, true, 2, 90), fill(9 * MIN, false, 1, 80), fill(12 * MIN, false, 3, 110)], 0, 'k', M, 1);
  assertEquals(t[0]!.fills, [
    { kind: 'entry', price: 100, qty: 2, at: 0 },
    { kind: 'add', price: 90, qty: 2, at: 5 * MIN },
    { kind: 'cut', price: 80, qty: 1, at: 9 * MIN },
    { kind: 'take', price: 110, qty: 3, at: 12 * MIN },
  ]);
  assertEquals([t[0]!.entry, t[0]!.qty], [95, 4], 'the average entry, every coin bought');
});

Deno.test("a TWAP's fills in one minute are one row", () => {
  const t = tripsOf([fill(0, false, 1, 100), fill(10_000, false, 1, 102), fill(20_000, false, 2, 101)], -4, 'k', M, 1);
  assertEquals(t[0]!.fills, [{ kind: 'entry', price: 101, qty: 4, at: 0 }]);
});
