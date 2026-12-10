/// <reference lib="deno.ns" />
import { assert, assertEquals } from 'jsr:@std/assert@1';
import { FillLimits, usedOf, weightOf } from './fill-limits.ts';

const T = 1_800_000_000_000;
const none = () => null;

Deno.test('a candle page weighs what the exchange counts', () => {
  assertEquals(weightOf('https://fapi.binance.com/fapi/v1/klines?symbol=TRBUSDT&interval=1m&limit=1500'), 10);
  assertEquals(weightOf('https://api.binance.com/api/v3/klines?symbol=TRBUSDT&interval=1m&limit=1000'), 2);
  assertEquals(weightOf('https://www.okx.com/api/v5/market/history-candles?instId=TRB-USDT-SWAP&limit=100'), 1);
});

Deno.test("a minute's fill never passes a quarter of the exchange's allowance", () => {
  // Binance futures: 2,400 weight a minute, 600 for the fill.
  const limits = new FillLimits();
  let at = T;
  let pages = 0;
  while (at < T + 60_000) {
    at += limits.reserve('fapi.binance.com', 10, at);
    if (at < T + 60_000) pages += 1;
  }
  assert(pages * 10 <= 600 + 103, `${pages} pages`);
  assert(pages * 10 >= 550, `${pages} pages`);
});

Deno.test('a 429 stops the fill at that exchange, longer each time; a ban for longer still', () => {
  const limits = new FillLimits();
  limits.heard('fapi.binance.com', 429, none, T);
  assertEquals(limits.pausedUntil('fapi.binance.com', T), T + 60_000);
  assert(limits.reserve('fapi.binance.com', 1, T) >= 60_000, 'nothing goes while it waits');
  limits.heard('fapi.binance.com', 429, none, T + 60_000);
  assertEquals(limits.pausedUntil('fapi.binance.com', T + 60_000), T + 180_000);
  limits.heard('www.okx.com', 418, (n) => (n === 'retry-after' ? '7200' : null), T);
  assertEquals(limits.pausedUntil('www.okx.com', T), T + 7_200_000);
  assertEquals(limits.pausedUntil('api.bybit.com', T), 0, 'another exchange goes on');
});

Deno.test("the exchange's own count past three quarters waits for its window", () => {
  const limits = new FillLimits();
  const weight = (used: string) => (n: string) => (n === 'x-mbx-used-weight-1m' ? used : null);
  limits.heard('fapi.binance.com', 200, weight('1700'), T + 1_000);
  assertEquals(limits.pausedUntil('fapi.binance.com', T + 1_000), 0);
  limits.heard('fapi.binance.com', 200, weight('1900'), T + 1_000);
  assertEquals(limits.pausedUntil('fapi.binance.com', T + 1_000), (Math.floor(T / 60_000) + 1) * 60_000);
  assertEquals(usedOf('api.bybit.com', (n) => ({ 'x-bapi-limit': '600', 'x-bapi-limit-status': '450', 'x-bapi-limit-reset-timestamp': String(T + 4_000) })[n] ?? null, T), { used: 150, limit: 600, reset: T + 4_000 });
});
