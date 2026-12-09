import { assertEquals } from 'jsr:@std/assert';
import type { LiqMap } from './api.ts';
import { byExchange, cumulative, liqCoin, niceTicks, priceRow, priceTicks, rowsFor } from './liq-map.ts';

const map = (): LiqMap => ({
  coin: 'BTC',
  window: '1d',
  at: 100 * 3_600_000,
  from: 76 * 3_600_000,
  price: 100.5,
  low: 98,
  step: 1,
  leverage: [5, 10],
  venues: [
    { id: 'binance-usdt', label: 'Binance USDT Perp', since: 76 * 3_600_000 },
    { id: 'hyperliquid-usd', label: 'Hyperliquid USD Perp', since: 90 * 3_600_000 },
    { id: 'binance-usd', label: 'Binance USD Perp', since: null },
  ],
  long: [
    [1, 2, 0, 0, 0],
    [4, 0, 0, 0, 0],
    [10, 0, 0, 0, 0],
  ],
  short: [
    [0, 0, 0, 3, 1],
    [0, 0, 0, 0, 5],
    [0, 0, 0, 1, 0],
  ],
});

Deno.test('a map is summed by exchange, its contracts together', () => {
  const stacks = byExchange(map());
  assertEquals(stacks.map((s) => s.exchange), ['binance', 'hyperliquid']);
  assertEquals(stacks[0]!.long, [11, 2, 0, 0, 0]);
  assertEquals(stacks[0]!.short, [0, 0, 0, 4, 1]);
  assertEquals(stacks[0]!.since, null, 'recorded the whole window');
  assertEquals(stacks[1]!.since, 90 * 3_600_000, 'recorded from inside it');
  assertEquals(byExchange(map(), ['binance']).map((s) => s.exchange), ['hyperliquid']);
});

Deno.test('the running totals grow away from the price', () => {
  const m = map();
  const at = priceRow(m, 5);
  assertEquals(at, 2);
  const c = cumulative(byExchange(m), 5, at);
  assertEquals(c.long, [17, 2, 0, null, null]);
  assertEquals(c.short, [null, null, 0, 4, 10]);
});

Deno.test('axes are marked at round numbers', () => {
  assertEquals(niceTicks(830, 4), [0, 250, 500, 750, 1000]);
  assertEquals(niceTicks(0), [0]);
  assertEquals(priceTicks(57_400, 62_300, 5), [58_000, 59_000, 60_000, 61_000, 62_000]);
  assertEquals(priceTicks(57_400, 62_300, 10), [57_500, 58_000, 58_500, 59_000, 59_500, 60_000, 60_500, 61_000, 61_500, 62_000]);
  assertEquals(rowsFor(800), 200);
  assertEquals(rowsFor(50), 40);
  assertEquals(rowsFor(5000), 400);
});

Deno.test('the coin behind a market', () => {
  assertEquals(liqCoin('BTCUSDT'), 'BTC');
  assertEquals(liqCoin('ETH-USD'), 'ETH');
  assertEquals(liqCoin('1000PEPEUSDT'), '1000PEPE');
  assertEquals(liqCoin('BTC'), 'BTC');
  assertEquals(liqCoin('SOL-PERP'), 'SOL');
});
