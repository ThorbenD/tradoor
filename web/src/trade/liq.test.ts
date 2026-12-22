/// <reference lib="deno.ns" />
import { assert, assertAlmostEquals, assertEquals } from 'jsr:@std/assert@1';
import { covers, distance, exitPnl, guardAt, guardPrice, markOf, orderLiq, stopsOf } from './liq.ts';
import type { OpenOrder } from './protocol.ts';

const stop = (o: Partial<OpenOrder>): OpenOrder => ({ coin: 'BTC', oid: 1, cloid: null, buy: false, price: 0, size: 1, origSize: 1, kind: 'Stop Market', trigger: 40000, triggerCondition: '', reduceOnly: true, positionTpsl: false, tif: null, time: 0, ...o });

Deno.test('the guard sits the buffer before liquidation, on the position side', () => {
  assertAlmostEquals(guardPrice(true, 40000, 0.01), 40400, 1e-6);
  assertAlmostEquals(guardPrice(false, 50000, 0.01), 49500, 1e-6);
});

Deno.test('the guard sits the buffer short of liquidation, never nearer the mark than halfway', () => {
  assertEquals(guardAt(true, 40000, 42000, 0.01), { at: 40400, tight: false });
  // 50x on a coin with 1% maintenance: liquidation about 1% away, the buffer's place at the entry or past it.
  assertEquals(guardAt(false, 0.10161624, 0.10062, 0.01), { at: 0.10112, tight: true });
  assertEquals(guardAt(true, 0.39553, 0.39957, 0.01), { at: 0.39755, tight: true }, 'not a tick under the entry');
  assertEquals(guardAt(true, 100, 100, 0.01), null, 'no room between');
});

Deno.test('the distance to liquidation is a share of the mark', () => {
  assertAlmostEquals(distance(42000, 40000), 2000 / 42000, 1e-12);
  assertAlmostEquals(distance(48000, 50000), 2000 / 48000, 1e-12);
});

Deno.test('the mark from what the position is up or down', () => {
  assertEquals(markOf({ entry: 100, pnl: 5, size: 1 }), 105);
  assertEquals(markOf({ entry: 100, pnl: 5, size: -1 }), 95);
});

Deno.test('only reduce-only stops on the closing side count', () => {
  const list = [stop({ oid: 1 }), stop({ oid: 2, buy: true }), stop({ oid: 3, reduceOnly: false }), stop({ oid: 4, trigger: null }), stop({ oid: 5, coin: 'ETH' })];
  assertEquals(stopsOf(list, 'BTC', true).map((o) => o.oid), [1]);
  assertEquals(stopsOf(list, 'BTC', false).map((o) => o.oid), [2]);
});

Deno.test('a stop between the guard and the mark already protects', () => {
  assert(covers({ trigger: 41000 }, true, 40400), 'a long stopped above the guard');
  assert(!covers({ trigger: 40100 }, true, 40400), 'a long stopped past the guard, nearer liquidation');
  assert(covers({ trigger: 49000 }, false, 49500), 'a short stopped under the guard');
});

Deno.test('an order not yet sent is liquidated when its margin is gone, or the free margin for cross', () => {
  const o = { entry: 100, size: 1, leverage: 10, maxLeverage: 40, cross: false, free: 50 };
  // Isolated: 10 of margin, 1.25 kept for maintenance; as a position's own estimate (client liqOf).
  assertAlmostEquals(orderLiq({ ...o, long: true })!, 91.25);
  assertAlmostEquals(orderLiq({ ...o, long: false })!, 108.75);
  // Cross: the 50 free stands behind it.
  assertAlmostEquals(orderLiq({ ...o, long: true, cross: true })!, 51.25);
  assertAlmostEquals(orderLiq({ ...o, long: false, cross: true })!, 148.75);
  // A long the free margin covers down to 0 has none; nothing to say without a size or leverage.
  assertEquals(orderLiq({ ...o, long: true, cross: true, free: 500 }), null);
  assertEquals(orderLiq({ ...o, long: true, size: 0 }), null);
});

Deno.test('a TP or SL says what the position makes or loses there, after the fee', () => {
  // A short of 2 from 100 on 20 of margin, closed at 90: +20, less 0.1% of 180 closed.
  const at90 = exitPnl({ entry: 100, size: -2, margin: 20, price: 90, fee: 0.001 });
  assertAlmostEquals(at90.pnl, 19.82);
  assertAlmostEquals(at90.roe!, 0.991);
  // At 105 it loses 10 and the fee; without margin, no share.
  assertAlmostEquals(exitPnl({ entry: 100, size: -2, margin: 0, price: 105, fee: 0 }).pnl, -10);
  assertEquals(exitPnl({ entry: 100, size: -2, margin: 0, price: 105, fee: 0 }).roe, null);
});
