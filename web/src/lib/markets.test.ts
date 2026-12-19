/// <reference lib="deno.ns" />
import { assert, assertEquals } from 'jsr:@std/assert@1';
import { marketPrice } from './format.ts';
import { inBillions, isChartMarket, isMarket, isRatio, ratioLegs, symbolOf, venueLabel } from './markets.ts';

Deno.test('a ratio is two whole markets, venues and all', () => {
  const xpl = 'bybit-perp:XPLUSDT/binance-spot:BTCUSDT';
  assertEquals(ratioLegs(xpl), ['bybit-perp:XPLUSDT', 'binance-spot:BTCUSDT']);
  assertEquals(symbolOf(xpl), 'XPLUSDT/BTCUSDT');
  assertEquals(venueLabel(xpl), 'Bybit Perp / Binance');
  assert(isRatio(xpl) && isChartMarket(xpl) && !isMarket(xpl), 'a chart can show it; a watchlist row or an alert cannot');

  assertEquals(ratioLegs('binance-perp:BTCUSDT'), null, 'one market is not a ratio');
  assertEquals(ratioLegs('binance-perp:BTCUSDT/binance-perp:BTCUSDT'), null, 'nor is a market over itself');
  assertEquals(ratioLegs('XPLUSDT/BTCUSDT'), null, 'each side names its venue');
  assertEquals(ratioLegs('binance-perp:BTCUSDT/'), null);
  assertEquals(isChartMarket('nowhere'), false);
});

Deno.test('the market-cap indices count in billions, their shares and the VIX do not', () => {
  assert(['index:TOTAL', 'index:TOTAL2', 'index:TOTAL3', 'index:TOTALES', 'index:OTHERS'].every(inBillions));
  assert(!['index:BTC_D', 'index:OTHERS_D', 'index:VIX', 'binance-perp:TOTALUSDT'].some(inBillions));
});

Deno.test('a market-cap index reads its price in trillions and billions, others as before', () => {
  assertEquals([marketPrice('index:TOTAL', 1747.91), marketPrice('index:TOTAL3', 600.64), marketPrice('index:BTC_D', 55.37, 2)], ['1.75T', '600.64B', '55.37']);
  assertEquals(marketPrice('index:TOTAL', null), '—');
});
