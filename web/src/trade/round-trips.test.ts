import { assertAlmostEquals, assertEquals } from 'jsr:@std/assert';
import { moveOf, roundTrips } from './round-trips.ts';
import type { Fill } from './protocol.ts';

let tid = 0;
const fill = (time: number, buy: boolean, size: number, price: number, pnl = 0, coin = 'BTC'): Fill => ({ coin, price, size, buy, time, dir: '', pnl, fee: 0.1, oid: tid, tid: ++tid, crossed: true });

Deno.test('an open and a close are one trade, its entry and exit their prices', () => {
  const t = roundTrips([fill(1, true, 0.01, 100), fill(5, false, 0.01, 110, 0.1)], () => 0);
  assertEquals(t.length, 1);
  assertEquals([t[0].long, t[0].size, t[0].entry, t[0].exit, t[0].opened, t[0].closed], [true, 0.01, 100, 110, 1, 5]);
  assertAlmostEquals(t[0].pnl, 0.1);
  assertAlmostEquals(t[0].fee, 0.2);
});

Deno.test('a trade built up and taken off in parts is still one trade', () => {
  const t = roundTrips([fill(1, false, 1, 10), fill(2, false, 1, 12), fill(3, true, 1, 9, 2), fill(4, true, 1, 8, 3)], () => 0);
  assertEquals(t.length, 1);
  assertEquals([t[0].long, t[0].size, t[0].entry, t[0].exit], [false, 2, 11, 8.5]);
});

Deno.test('a position still open is no trade yet', () => {
  assertEquals(roundTrips([fill(1, true, 1, 10)], () => 1), []);
});

Deno.test('a trade opened before the oldest fill takes its entry from the closed PnL', () => {
  // Held short 0.5 before; bought back at 90 for +5: entry 100.
  const t = roundTrips([fill(7, true, 0.5, 90, 5)], () => 0);
  assertEquals(t.length, 1);
  assertEquals([t[0].long, t[0].entry, t[0].exit], [false, 100, 90]);
});

Deno.test('a fill that turns a long round closes it and opens a short', () => {
  const t = roundTrips([fill(1, true, 1, 100), fill(2, false, 3, 110, 10), fill(3, true, 2, 105, 10)], () => 0);
  assertEquals(t.map((x) => [x.long, x.size, x.entry, x.exit]), [
    [false, 2, 110, 105],
    [true, 1, 100, 110],
  ]);
});

Deno.test('coins apart, newest closed first', () => {
  const t = roundTrips([fill(1, true, 1, 10), fill(2, false, 1, 11, 1), fill(3, true, 1, 20, 0, 'ETH'), fill(4, false, 1, 21, 1, 'ETH')], () => 0);
  assertEquals(t.map((x) => x.coin), ['ETH', 'BTC']);
});

Deno.test('a move is the trade own way', () => {
  assertAlmostEquals(moveOf({ long: true, entry: 100, exit: 101 }), 0.01);
  assertAlmostEquals(moveOf({ long: false, entry: 100, exit: 101 }), -0.01);
});
