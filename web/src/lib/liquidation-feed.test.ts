/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import { FakeTime } from 'jsr:@std/testing@1/time';
import { followLiquidations, parseEvent } from './liquidation-feed.ts';

Deno.test('server-sent events are read block by block', () => {
  assertEquals(parseEvent('event: hit\ndata: {"venue":"okx-perp"}'), { event: 'hit', data: '{"venue":"okx-perp"}' });
  assertEquals(parseEvent('data: a\ndata: b'), { event: 'message', data: 'a\nb' });
  assertEquals(parseEvent(': keep-alive'), null);
});

Deno.test('followers of one ticker share one stream, kept a moment after the last goes for whoever comes next', async () => {
  const time = new FakeTime();
  const real = globalThis.fetch;
  let opened = 0;
  let aborted = 0;
  globalThis.fetch = ((_url: string, init?: RequestInit) => {
    opened++;
    init?.signal?.addEventListener('abort', () => aborted++);
    // A stream that never ends until aborted.
    return Promise.resolve(new Response(new ReadableStream({ start() {} }), { status: 200 }));
  }) as typeof fetch;
  try {
    const quiet = () => ({ hit: () => {}, venues: () => {}, unavailable: () => {} });
    const a = followLiquidations('SHAREUSDT', quiet());
    const b = followLiquidations('SHAREUSDT', quiet());
    const c = followLiquidations('OTHERUSDT', quiet());
    await time.runMicrotasks();
    assertEquals(opened, 2, 'one stream a ticker');
    a();
    assertEquals(aborted, 0, 'still followed');
    b();
    c();
    assertEquals(aborted, 0, 'lingering');
    // Another desktop's chart on the same ticker, a moment later: the same stream.
    const d = followLiquidations('SHAREUSDT', quiet());
    await time.tickAsync(20_000);
    assertEquals(opened, 2, 'none opened again');
    assertEquals(aborted, 1, 'the other ticker closed once no one came');
    d();
    await time.tickAsync(20_000);
    assertEquals(aborted, 2);
  } finally {
    globalThis.fetch = real;
    time.restore();
  }
});
