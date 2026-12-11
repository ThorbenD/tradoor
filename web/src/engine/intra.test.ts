/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import { FakeTime } from 'jsr:@std/testing@1/time';
import { InsideFeed } from './intra.ts';
import { emptyCols, type Cols } from './history.ts';

const minutes = (start: number, end: number): Cols => {
  const times: number[] = [];
  for (let t = start; t < end; t += 60_000) times.push(t);
  const cols = emptyCols();
  for (const key of Object.keys(cols) as (keyof Cols)[]) cols[key] = Float64Array.from(times, (t) => (key === 'time' ? t : 1));
  return cols;
};

Deno.test('the candles asked for are loaded once each and given in time order', async () => {
  const asked: number[] = [];
  let due = 0;
  const feed = new InsideFeed({ load: (start, end) => (asked.push(start), Promise.resolve(minutes(start, end))), due: () => due++ });
  assertEquals(feed.series(), null);
  feed.want([7_200_000, 3_600_000], 3_600_000);
  feed.want([3_600_000], 3_600_000);
  await new Promise((r) => setTimeout(r, 0));
  assertEquals(asked.toSorted((a, b) => a - b), [3_600_000, 7_200_000]);
  const s = feed.series()!;
  assertEquals([s.timeframe, s.cols.time.length, s.cols.time[0], s.cols.time[60]], ['intra', 120, 3_600_000, 7_200_000]);
  assertEquals(due > 0, true);
});

Deno.test('a window longer than a request is read in parts', async () => {
  const parts: [number, number][] = [];
  const feed = new InsideFeed({ load: (start, end) => (parts.push([start, end]), Promise.resolve(minutes(start, Math.min(end, start + 1000 * 60_000)))), due: () => {} });
  feed.want([0], 86_400_000);
  await new Promise((r) => setTimeout(r, 0));
  assertEquals(parts, [[0, 86_400_000], [60_000_000, 86_400_000]]);
  assertEquals(feed.series()!.cols.time.length, 1440);
});

Deno.test('a load that failed is tried again after a while', async () => {
  using time = new FakeTime();
  let tries = 0;
  let due = 0;
  const feed = new InsideFeed({ load: (start, end) => (++tries === 1 ? Promise.reject(new Error('out of reach')) : Promise.resolve(minutes(start, end))), due: () => due++ });
  feed.want([0], 3_600_000);
  await time.tickAsync(1);
  feed.want([0], 3_600_000);
  assertEquals(tries, 1, 'not at once');
  await time.tickAsync(16_000);
  assertEquals(due > 0, true, 'a run is asked for');
  feed.want([0], 3_600_000);
  await time.tickAsync(1);
  assertEquals([tries, feed.series()!.cols.time.length], [2, 60]);
});

Deno.test('candles that cannot be had are given up on after a few tries', async () => {
  using time = new FakeTime();
  let tries = 0;
  let due = 0;
  const feed = new InsideFeed({ load: () => (tries++, Promise.resolve(emptyCols())), due: () => due++ });
  for (let i = 0; i < 40; i++) {
    feed.want([0], 3_600_000);
    await time.tickAsync(60_000);
  }
  assertEquals([tries, due <= 3], [3, true]);
});
