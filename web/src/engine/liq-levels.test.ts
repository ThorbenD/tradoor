import { assertEquals } from 'jsr:@std/assert';
import { liqCoin, liqQuery } from './liq-levels.ts';

Deno.test('the study names its window and leverage', () => {
  assertEquals(liqQuery('ema:50,liqmap:5:25:0:2', 'BTCUSDT'), '/api/liq-map?merge=1&coin=BTC&window=30d&lev=12');
  assertEquals(liqQuery('liqmap', '1000PEPEUSDT'), '/api/liq-map?merge=1&coin=1000PEPE&window=1d&lev=63');
  assertEquals(liqQuery('ema:50,vpvr:24:70:30:0', 'BTCUSDT'), '');
  assertEquals(liqQuery('liqmap:1:25:0:0', ''), '');
});

Deno.test('the coin behind a market', () => {
  assertEquals(liqCoin('BTCUSDT'), 'BTC');
  assertEquals(liqCoin('ETH-USD'), 'ETH');
  assertEquals(liqCoin('SOL-PERP'), 'SOL');
});
