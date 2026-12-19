import { assertEquals } from 'jsr:@std/assert';
import { basketPnl, closeOrder, roundDown, topWorth, type OpenLeg } from './basket-plan.ts';

const leg = (o: Partial<OpenLeg> = {}): OpenLeg => ({ account: 'a', coin: 'BTC', buy: true, size: 0.002, entry: 50000, ...o });

Deno.test('a size is cut down to the coin decimals, never up', () => {
  assertEquals(roundDown(0.0019999, 4), 0.0019);
  assertEquals(roundDown(0.003, 3), 0.003);
  assertEquals(roundDown(12.9, 0), 12);
});

Deno.test('a leg held on its side closes reduce-only, no more than is held', () => {
  assertEquals(closeOrder(leg(), 0.005), { buy: false, size: 0.002, reduceOnly: true });
  assertEquals(closeOrder(leg(), 0.001), { buy: false, size: 0.001, reduceOnly: true });
  assertEquals(closeOrder(leg({ buy: false }), -0.004), { buy: true, size: 0.002, reduceOnly: true });
});

Deno.test('a long that only made a short smaller closes by giving the short back', () => {
  assertEquals(closeOrder(leg(), -0.00728), { buy: false, size: 0.002, reduceOnly: false });
});

Deno.test('a leg closed by hand already has nothing to close', () => {
  assertEquals(closeOrder(leg(), 0), null);
});

Deno.test('a basket made money on its long and its short', () => {
  const legs = [leg(), leg({ coin: 'ETH', buy: false, size: 0.1, entry: 1500 })];
  const p = basketPnl(legs, (l) => (l.coin === 'BTC' ? 51000 : 1400));
  assertEquals([p.pnl, p.value, p.known], [2 + 10, 102 + 140, true]);
});

Deno.test('a leg with no price leaves the basket not known', () => {
  assertEquals(basketPnl([leg()], () => 0).known, false);
  assertEquals(basketPnl([], () => 1).known, false);
});

Deno.test('the most a basket is worth is set by the account with the least room', () => {
  // One account, 50/50 at 10x and 5x: each dollar takes 0.05 + 0.1 of margin.
  assertEquals(Math.round(topWorth([{ account: 'a', weight: 50, leverage: 10 }, { account: 'a', weight: 50, leverage: 5 }], () => 150)), 1000);
  // Two accounts: b has room for 2000 of its half, a for 400 of its half.
  const two = [{ account: 'a', weight: 1, leverage: 1 }, { account: 'b', weight: 1, leverage: 1 }];
  assertEquals(topWorth(two, (id) => (id === 'a' ? 200 : 1000)), 400);
  assertEquals(topWorth([], () => 100), 0);
});
