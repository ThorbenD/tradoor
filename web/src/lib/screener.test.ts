/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import { linePoints, pagePath, pagesFor, readPage } from './screener.ts';

Deno.test('a page is asked for the same way however the view was set', () => {
  const v = { sort: 'c60', asc: false, abs: true, off: ['okx-perp', 'bybit-perp'], q: ' eth-' };
  assertEquals(pagePath(v, 2), '/api/screener?sort=c60&abs=1&off=bybit-perp,okx-perp&q=ETH&from=100&n=50');
  assertEquals(pagePath({ sort: 'vol', asc: false, abs: false, off: [], q: '' }, 0), '/api/screener?sort=vol&from=0&n=50');
  assertEquals(pagePath({ sort: 'x&y=1', asc: false, abs: false, off: ['a&b', 'okx-perp'], q: '' }, 0), '/api/screener?sort=vol&off=okx-perp&from=0&n=50', 'a saved layout cannot slip anything in');
});

Deno.test('the pages a window of rows falls on', () => {
  assertEquals(pagesFor(0, 30, 1000), [0]);
  assertEquals(pagesFor(40, 60, 1000), [0, 1]);
  assertEquals(pagesFor(990, 1030, 1000), [19], 'nothing past the end');
  assertEquals(pagesFor(0, 30, 0), []);
});

Deno.test('rows read from the wire', () => {
  const p = readPage({ at: 5, total: 1, rows: [['binance-perp:BTCUSDT', 46000, 0.1, null, -1.2, 9e9, 5e9, 0.3, 0.01, 'A_']] });
  assertEquals(p.rows[0], { market: 'binance-perp:BTCUSDT', last: 46000, c5: 0.1, c60: null, c24: -1.2, vol: 9e9, oi: 5e9, oic: 0.3, fund: 0.01, line: 'A_' });
});

Deno.test('the line skips its gaps and says which way it went', () => {
  assertEquals(linePoints('A._', 10, 10), { points: '0.0,9.0 10.0,1.0', up: true });
  assertEquals(linePoints('_A', 10, 10)?.up, false);
  assertEquals(linePoints('..A', 10, 10), null, 'one point is no line');
});
