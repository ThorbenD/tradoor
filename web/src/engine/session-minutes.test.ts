/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import { FakeTime } from 'jsr:@std/testing@1/time';
import { minutesWanted, MinuteFeed } from './session-minutes.ts';
import { emptyCols, type CandleSeries, type Cols } from './history.ts';

const DAY = 86_400_000;
const cols = (times: number[]): Cols => {
  const c = emptyCols();
  for (const key of Object.keys(c) as (keyof Cols)[]) c[key] = Float64Array.from(times, (t) => (key === 'time' ? t : 1));
  return c;
};

/** A feed over a series of the minutes from `first`, and what it was asked and gave. */
function feed(first: number, count: number, at: number | null = null, ready = () => true) {
  const asked: [string, number][] = [];
  const given: number[] = [];
  let refreshed = 0;
  let listener = () => {};
  const series = {
    cols: cols(Array.from({ length: count }, (_, i) => first + i * 60_000)),
    subscribe: (l: () => void) => ((listener = l), () => (listener = () => {})),
    refreshTail: () => (refreshed++, Promise.resolve()),
  } as unknown as CandleSeries;
  const f = new MinuteFeed(
    (timeframe, bars) => (asked.push([timeframe, bars]), Promise.resolve({ series, release: () => {} })),
    () => at,
    (c) => given.push(c.time.length),
    ready,
  );
  return { f, asked, given, refreshed: () => refreshed, moved: () => listener() };
}

Deno.test('asks back to the start of the oldest day shown, and the one before for its levels', () => {
  const noon = Date.UTC(2026, 11, 11, 12);
  assertEquals(minutesWanted(noon, 1), (DAY + DAY / 2) / 60_000);
  assertEquals(minutesWanted(noon, 10), (10 * DAY + DAY / 2) / 60_000);
});

Deno.test('the minutes are given as they stand, and again as one closes', async () => {
  using time = new FakeTime(Date.UTC(2026, 11, 11, 12));
  const x = feed(Date.UTC(2026, 11, 10), 100);
  x.f.push(2);
  await time.tickAsync(1);
  assertEquals([x.asked.map((a) => a[0]), x.given.at(-1)], [['1m'], 100]);
  const before = x.given.length;
  x.moved();
  assertEquals(x.given.length, before + 1);
  // The next minute, and a moment for the exchange to close it.
  await time.tickAsync(65_000);
  assertEquals(x.refreshed() >= 1, true, 'the newest minute is asked for');
  x.f.stop();
});

Deno.test('a replay is cut at its cursor', async () => {
  using time = new FakeTime(Date.UTC(2026, 11, 11, 12));
  const first = Date.UTC(2026, 11, 10);
  const x = feed(first, 100, first + 10 * 60_000);
  x.f.push(1);
  await time.tickAsync(1);
  assertEquals(x.given.at(-1), 10, 'only minutes that had closed by then');
  x.f.stop();
});

Deno.test('stopped, it gives nothing more', async () => {
  using time = new FakeTime(Date.UTC(2026, 11, 11, 12));
  const x = feed(Date.UTC(2026, 11, 10), 5);
  x.f.push(1);
  x.f.stop();
  await time.tickAsync(120_000);
  assertEquals([x.given.length, x.refreshed()], [0, 0]);
});

Deno.test('a replay far behind asks for no minutes and gives none', async () => {
  using time = new FakeTime(Date.UTC(2026, 11, 11, 12));
  const x = feed(Date.UTC(2025, 11, 10), 100, Date.UTC(2025, 11, 10, 1));
  x.f.push(10);
  await time.tickAsync(1);
  assertEquals([x.asked.length, x.given.at(-1)], [0, 0]);
  x.f.stop();
});

Deno.test('nothing is given before the chart shows the market they are of', async () => {
  using time = new FakeTime(Date.UTC(2026, 11, 11, 12));
  let shown = false;
  const x = feed(Date.UTC(2026, 11, 10), 100, null, () => shown);
  x.f.push(1);
  await time.tickAsync(1);
  assertEquals(x.given.length, 0);
  shown = true;
  x.f.push();
  assertEquals(x.given.at(-1), 100);
  x.f.stop();
});
