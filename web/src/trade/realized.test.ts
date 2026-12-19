import { assertAlmostEquals, assertEquals } from 'jsr:@std/assert';
import type { Fill } from './protocol.ts';
import { fundingWhileOpen, realizedOf } from './realized.ts';

let tid = 0;
const fill = (time: number, buy: boolean, size: number, pnl = 0, fee = 0, coin = 'BTC'): Fill => ({ coin, price: 100, size, buy, time, dir: '', pnl, fee, oid: tid, tid: ++tid, crossed: true });

Deno.test('a position from flat: its partial closes and every fee since, with the funding', () => {
  const fills = [fill(1, false, 1, 50, 0.2), fill(2, true, 2, 0, 0.5), fill(3, true, 1, 0, 0.3), fill(4, false, 1, 12, 0.25)];
  const r = realizedOf(fills, 'BTC', 2, -0.95);
  assertEquals(r.whole, true);
  assertEquals(r.closes, 12);
  assertAlmostEquals(r.fees, 1.05);
  assertAlmostEquals(r.total, 12 - 1.05 - 0.95);
});

Deno.test("a flip: the fill's PnL was the last position's, and only the share that opened this one pays its fee", () => {
  const fills = [fill(1, true, 1), fill(2, false, 3, 20, 0.6), fill(3, true, 0.5, -4, 0.1)];
  const r = realizedOf(fills, 'BTC', -1.5, 0);
  assertEquals(r.closes, -4);
  assertAlmostEquals(r.fees, 0.1 + 0.6 * (2 / 3));
  assertEquals(r.whole, true);
});

Deno.test('fills older than those given: what was read is counted, and it says the opening was not found', () => {
  const r = realizedOf([fill(5, false, 1, 3, 0.1)], 'BTC', 2, 0.5);
  assertEquals(r.whole, false);
  assertAlmostEquals(r.total, 3 - 0.1 + 0.5);
});

Deno.test("a short, other coins' fills, and a rebate", () => {
  const fills = [fill(1, false, 2, 0, -0.05), fill(2, true, 1, 7, 0.1), fill(3, true, 9, 99, 9, 'ETH')];
  const r = realizedOf(fills, 'BTC', -1, 0);
  assertEquals(r.closes, 7);
  assertAlmostEquals(r.fees, 0.05);
});

Deno.test("A closed trade's funding: its coin's payments from opening to closing, both ends kept, others left out", () => {
  const pay = (coin: string, time: number, amount: number) => ({ coin, time, amount, rate: NaN, size: 0 });
  const pays = [pay('BTC', 999, -5), pay('BTC', 1000, -1), pay('BTC', 1500, 0.25), pay('ETH', 1500, -9), pay('BTC', 2000, -0.5), pay('BTC', 2001, -7)];
  assertAlmostEquals(fundingWhileOpen(pays, { coin: 'BTC', opened: 1000, closed: 2000 }), -1.25);
  assertEquals(fundingWhileOpen([], { coin: 'BTC', opened: 0, closed: 1 }), 0);
});
