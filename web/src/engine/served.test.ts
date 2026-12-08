/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import { foldSteps, readServed, servedCoin, stepFor, stepsOf } from './served.ts';

const M = 60_000;
const H = 60 * M;
const NaN_ = Number.NaN;

/** Folded into bars at `time`: six columns, as a script is given them. */
function fold(kind: Parameters<typeof foldSteps>[0], got: Record<string, (number | null)[] | number | null>, time: number[]): number[][] {
  const t = Float64Array.from(time);
  const out = new Float64Array(6 * t.length).fill(NaN_);
  foldSteps(kind, stepsOf(kind, got), t, out, 0);
  return [0, 1, 2, 3, 4, 5].map((f) => [...out.slice(f * t.length, (f + 1) * t.length)]);
}

Deno.test('names a script gives what the server records', () => {
  assertEquals(readServed('funding'), { kind: 'funding', coin: null });
  assertEquals(readServed('liquidations-usd:ETH'), { kind: 'liquidations-usd', coin: 'ETH' });
  assertEquals(readServed('oi:1000PEPE'), { kind: 'oi', coin: '1000PEPE' });
  assertEquals(readServed('bybit-perp'), null);
  assertEquals(readServed('funding:eth'), null);
  assertEquals([readServed('longshort'), readServed('longshort-okx:XAU')], [{ kind: 'longshort', coin: null }, { kind: 'longshort-okx', coin: 'XAU' }]);
  assertEquals([servedCoin('BTC', 'BTC-USD'), servedCoin(undefined, '1000PEPEUSDT')], ['BTC', '1000PEPE']);
});

Deno.test('funding folds into candles with the bar’s average, carried over a quiet bar', () => {
  const got = { time: [0, M, 2 * M], open: [1, 2, 3], high: [1, 4, 3], low: [1, 2, 0], close: [1, 3, 2], mean: [1, 3, 2] };
  const [o, h, l, c, v] = fold('funding', got, [0, 2 * M, 4 * M]);
  assertEquals([o[0], h[0], l[0], c[0], v[0]], [1, 4, 1, 3, 2]);
  assertEquals([o[1], c[1], v[1]], [3, 2, 2]);
  assertEquals([o[2], c[2], v[2]], [2, 2, 2], 'nothing in the third: the last reading carries');
  const [, , , far] = fold('funding', got, [0, 3 * H]);
  assertEquals(far[1], NaN_, 'not past two hours');
});

Deno.test('liquidations add up, shorts as the buyers, 0 once kept and NaN before', () => {
  const got = { since: 2 * M, time: [2 * M, 3 * M], long: [1, 2], short: [4, 0], longUsd: [100, 200], shortUsd: [400, 0] };
  const [, , , close, volume, buy] = fold('liquidations', got, [0, M, 2 * M, 4 * M]);
  assertEquals(volume, [NaN_, NaN_, 7, 0]);
  assertEquals(buy, [NaN_, NaN_, 4, 0]);
  assertEquals(close, volume, 'a close, so a script reads its delta');
  assertEquals(fold('liquidations-usd', got, [2 * M])[4], [700]);
});

Deno.test('the long/short ratio averages the exchanges it has, one alone when named', () => {
  const got = { time: [0, 5 * M], binance: [60, 75], bybit: [80, null], okx: [70, 75] };
  const [o, , , c, v] = fold('longshort', got, [0, 5 * M]);
  assertEquals([v[0], c[0], v[1], c[1]], [70, 70 / 30, 75, 3]);
  assertEquals(o[1], 3);
  const [, , , one] = fold('longshort-bybit', got, [0, 5 * M]);
  assertEquals(one[0], 4);
  assertEquals(Number.isNaN(one[1]), false, 'a missing reading carries the last');
});

Deno.test('steps: days for daily bars, never under five minutes for long/short', () => {
  assertEquals([stepFor(M), stepFor(M, 'longshort'), stepFor(4 * H), stepFor(24 * H), stepFor(7 * 24 * H)], [M, 5 * M, H, 24 * H, 24 * H]);
});
