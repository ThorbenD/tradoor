import { assertEquals } from 'jsr:@std/assert';
import { planHedge } from './hedge.ts';

Deno.test('a short is hedged with a long of the other coin, its share of the value', () => {
  const p = planHedge({ size: -0.01064, value: -494.8 }, 0.3, 1434.7)!;
  assertEquals(p.buy, true);
  assertEquals(Math.round(p.usd * 100) / 100, 148.44);
  assertEquals(Math.round(p.size * 1e4) / 1e4, 0.1035);
  assertEquals(p.effect, 'new');
});

Deno.test('a long is hedged with a short', () => {
  const p = planHedge({ size: 0.5, value: 1000 }, 1, 100)!;
  assertEquals([p.buy, p.usd, p.size], [false, 1000, 10]);
});

Deno.test('under the exchange minimum, or with no price, nothing', () => {
  assertEquals(planHedge({ size: -0.001, value: -46 }, 0.2, 1434), null);
  assertEquals(planHedge({ size: -1, value: -1000 }, 0.5, 0), null);
  assertEquals(planHedge({ size: 0, value: 0 }, 1, 100), null);
});

Deno.test('the share stays within 0 to 100%', () => {
  assertEquals(planHedge({ size: -1, value: -1000 }, 3, 100)!.usd, 1000);
});

Deno.test('what it does to a position already held in that coin', () => {
  const short = { size: -1, value: -1000 };
  // A long ETH hedge on top of a long ETH: adds; against an ETH short: smaller, or turned round.
  assertEquals(planHedge(short, 0.5, 100, 2)!.effect, 'adds');
  assertEquals(planHedge(short, 0.5, 100, -10)!.effect, 'reduces');
  assertEquals(planHedge(short, 0.5, 100, -2)!.effect, 'flips');
});
