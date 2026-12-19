/// <reference lib="deno.ns" />
import { assertAlmostEquals, assertEquals } from 'jsr:@std/assert@1';
import { pnl } from '../journal/model.ts';
import { asJournal, marked, roe, shapes, unrealized, type ClosedTrade, type Position } from './model.ts';

const position = (over: Partial<Position> = {}): Position => ({
  symbol: 'BTCUSDT',
  side: 'long',
  qty: 1,
  entry: 100,
  leverage: 10,
  margin: 10,
  tp: null,
  sl: null,
  liquidation: 90.4,
  openedAt: 0,
  realized: 0,
  fees: 0,
  funding: 0,
  ...over,
});

Deno.test('an open position makes what the price says, and that over its margin', () => {
  assertEquals(unrealized(position(), 110), 10);
  assertEquals(unrealized(position({ side: 'short' }), 110), -10);
  assertEquals(roe(position(), 105), 0.5);
});

const closed = (over: Partial<ClosedTrade> = {}): ClosedTrade => ({
  id: 1,
  symbol: 'BTCUSDT',
  side: 'long',
  qty: 2,
  entry: 100,
  exit: 110,
  leverage: 10,
  margin: 20,
  pnl: 20,
  fees: 0.3,
  funding: -0.1,
  net: 19.6,
  reason: 'tp',
  tp: 110,
  sl: 95,
  openedAt: 1_000,
  closedAt: 61_000,
  ...over,
});

Deno.test("a closed trade reads in the journal's statistics as what it netted", () => {
  assertAlmostEquals(pnl(asJournal(closed()))!, 19.6, 1e-9);
  assertAlmostEquals(pnl(asJournal(closed({ side: 'short', exit: 90, net: 18 })))!, 18, 1e-9);
  assertEquals(asJournal(closed()).strategy, 'Take profit');
});

Deno.test('the chart marks each closed trade with an arrow in, a dashed line out and a dot', () => {
  const out = shapes([closed({ openedAt: 125_000, closedAt: 245_000 }), closed({ symbol: 'ETHUSDT' })], 'BTCUSDT');
  assertEquals(out.map((x) => x.kind), ['trendline', 'circle', 'circle']);
  assertEquals(out[0]!.points, [{ time: 120_000, price: 100 }, { time: 240_000, price: 110 }], 'from the entry candle to the exit candle');
  assertEquals([out[0]!.style.color, out[0]!.style.dash], ['#089981cc', 'dashed'], 'green for a gain');
  assertEquals([out[1]!.label, out[1]!.points[0]], ['▲', { time: 120_000, price: 100 }]);
  assertEquals([out[2]!.label, out[2]!.style.textColor], ['●', '#089981']);
  const lost = shapes([closed({ side: 'short', exit: 104, net: -8.4 })], 'BTCUSDT');
  assertEquals([lost[0]!.style.color, lost[1]!.label, lost[2]!.style.textColor], ['#f23645cc', '▼', '#f23645']);
});

Deno.test('the details come up on the candles a trade was entered and closed on', () => {
  const t = closed({ openedAt: 125_000, closedAt: 605_000 });
  assertEquals(marked([t], 'BTCUSDT', 120_000).length, 1);
  assertEquals(marked([t], 'BTCUSDT', 180_000).length, 1, 'beside it, as its mark runs');
  assertEquals(marked([t], 'BTCUSDT', 360_000).length, 0);
  assertEquals(marked([t], 'BTCUSDT', 600_000).length, 1);
  assertEquals(marked([t], 'ETHUSDT', 120_000).length, 0);
});

Deno.test('on a longer timeframe, the marks sit on its candles', () => {
  const t = closed({ openedAt: 125_000, closedAt: 605_000 });
  const out = shapes([t], 'BTCUSDT', 300_000);
  assertEquals(out[0]!.points.map((p) => p.time), [0, 600_000], 'five-minute candles');
  assertEquals(marked([t], 'BTCUSDT', 0, 300_000).length, 1);
  assertEquals(marked([t], 'BTCUSDT', 1_200_000, 300_000).length, 0);
});
