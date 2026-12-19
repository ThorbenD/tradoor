/// <reference lib="deno.ns" />
/**
 * A series held from before — by a chart once shown, a call, a row looked
 * at — and asked for again. The exchange is faked; nothing here touches a
 * network.
 *
 * Run with `deno task test`; tsc skips this file (see tsconfig exclude).
 */
import { assertEquals } from 'jsr:@std/assert@1';
import { concatCols, emptyCols, getJson, openSeries, sameCols, Series } from './history.ts';
import { parseMarket } from '../lib/markets.ts';
import { isBlocked, reached } from './reach.ts';

const MINUTE = 60_000;

/**
 * Binance's perpetual klines of a minute up to `until`, the forming one included,
 * as its REST answers; and as the server's relay does. `direct` answers a request
 * straight from the page with a status in place of the bars, as a banned address gets.
 */
function fakeBinance(until: () => number, direct?: { status: number; asked: number }, relayed = { asked: 0 }): () => void {
  const real = globalThis.fetch;
  globalThis.fetch = ((input: string | URL | Request) => {
    let href = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
    if (href.startsWith('/api/relay/rest?')) {
      relayed.asked += 1;
      href = new URLSearchParams(href.slice(href.indexOf('?'))).get('url')!;
    } else if (direct) {
      direct.asked += 1;
      return Promise.resolve(new Response('{"code":-1003}', { status: direct.status }));
    }
    const url = new URL(href);
    const limit = Number(url.searchParams.get('limit'));
    const end = Math.min(Number(url.searchParams.get('endTime') ?? until()), until());
    const start = Number(url.searchParams.get('startTime') ?? end - (limit - 1) * MINUTE);
    const rows: unknown[][] = [];
    for (let t = Math.ceil(start / MINUTE) * MINUTE; t <= end && rows.length < limit; t += MINUTE) rows.push([t, '1', '2', '0.5', '1.5', '10']);
    // The newest `limit` of them, as Binance answers an end time.
    return Promise.resolve(new Response(JSON.stringify(url.searchParams.has('startTime') ? rows : rows.slice(-limit)), { status: 200 }));
  }) as typeof fetch;
  return () => void (globalThis.fetch = real);
}

Deno.test('a series asked for again takes in the bars that closed since it was loaded', async () => {
  const now = Date.now();
  // Loaded when the exchange had nothing past five minutes ago.
  let until = now - 5 * MINUTE;
  const restore = fakeBinance(() => until);
  try {
    const series = new Series('binance-perp:BTCUSDT|1m', parseMarket('binance-perp:BTCUSDT')!, '1m', 'exchange', []);
    await series.ensure(20);
    const held = series.cols.time[series.cols.time.length - 1]!;
    assertEquals(held < now - 5 * MINUTE, true, 'the first load ends five minutes back');
    // Now, asked for again by the next chart to show it.
    until = now;
    await series.ensure(20);
    const newest = series.cols.time[series.cols.time.length - 1]!;
    // The last closed minute: the one before the minute forming now.
    assertEquals(newest, Math.floor(now / MINUTE) * MINUTE - MINUTE, 'the bars closed since are in');
  } finally {
    restore();
  }
});

Deno.test('bars brought again unchanged are known as the same, and one changed figure is not', () => {
  const cols = (close: number[]) => ({ time: Float64Array.from(close.map((_, i) => i * 60_000)), open: Float64Array.from(close), high: Float64Array.from(close), low: Float64Array.from(close), close: Float64Array.from(close), volume: Float64Array.from(close.map(() => 1)), buy: Float64Array.from(close.map(() => -1)) });
  assertEquals(sameCols(cols([1, 2, 3]), cols([1, 2, 3])), true);
  assertEquals(sameCols(cols([1, 2, 3]), cols([1, 2, 4])), false, 'the last close');
  assertEquals(sameCols(cols([1, 2, 3]), cols([1, 2])), false, 'a bar more');
  assertEquals(sameCols(cols([9, 2, 3]), cols([1, 2, 3])), false, 'an older bar put right');
  assertEquals(sameCols(emptyCols(), concatCols([emptyCols()])), true);
});

Deno.test('a 429 from an exchange but Binance is waited out and asked again straight, not sent through the server', async () => {
  const asked: string[] = [];
  const real = globalThis.fetch;
  globalThis.fetch = ((input: string | URL | Request) => {
    const href = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
    asked.push(href.startsWith('/api/relay') ? 'relay' : 'direct');
    return Promise.resolve(asked.length === 1 ? new Response('{"code":"50011"}', { status: 429 }) : new Response('{"data":[]}', { status: 200 }));
  }) as typeof fetch;
  try {
    assertEquals(await getJson('https://www.okx.com/api/v5/market/history-candles?instId=ETH-USDT-SWAP'), { data: [] });
    assertEquals(asked, ['direct', 'direct']);
    assertEquals(isBlocked('www.okx.com'), false, 'the network reaches OKX: later calls go straight too');
  } finally {
    globalThis.fetch = real;
  }
});

Deno.test('an address banned or counted out by the exchange gets its bars through the server', async () => {
  for (const status of [418, 429]) {
    const now = Date.now();
    const direct = { status, asked: 0 };
    const relayed = { asked: 0 };
    const restore = fakeBinance(() => now, direct, relayed);
    try {
      const series = new Series(`binance-perp:BTCUSDT|1m|${status}`, parseMarket('binance-perp:BTCUSDT')!, '1m', 'exchange', []);
      await series.ensure(20);
      assertEquals(series.cols.time[series.cols.time.length - 1], Math.floor(now / MINUTE) * MINUTE - MINUTE, `the bars came in past a ${status}`);
      assertEquals(direct.asked, 1, 'asked straight once');
      assertEquals(relayed.asked > 0, true, 'then through the relay');
      assertEquals(isBlocked('fapi.binance.com'), true, 'and the host goes through the relay for a while');
    } finally {
      reached('fapi.binance.com');
      restore();
    }
  }
});

Deno.test('a series the exchange first answered with no bars is asked again, not kept empty', async () => {
  const real = globalThis.fetch;
  let empty = true;
  globalThis.fetch = ((input: string | URL | Request) => {
    const href = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
    // No stored files, no server: the exchange alone.
    if (href.startsWith('/')) return Promise.resolve(new Response('', { status: 404 }));
    const now = Math.floor(Date.now() / MINUTE) * MINUTE;
    const rows = empty ? [] : Array.from({ length: 30 }, (_, i) => [now - (29 - i) * MINUTE, '1', '2', '0.5', '1.5', '10']);
    return Promise.resolve(new Response(JSON.stringify(rows), { status: 200 }));
  }) as typeof fetch;
  try {
    const first = await openSeries('binance-perp:ETHUSDT', '1m', '1m');
    await first.ensure(20);
    assertEquals([first.cols.time.length, first.exhausted], [0, true], 'nothing came');
    empty = false;
    const again = await openSeries('binance-perp:ETHUSDT', '1m', '1m');
    await again.ensure(20);
    assertEquals(again.cols.time.length >= 20, true, 'the chart refreshed has its bars');
  } finally {
    globalThis.fetch = real;
  }
});
