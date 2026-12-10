/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import { frameDepth, replayFrame, withLive } from './frame-cols.ts';

const cols = (time: number[], v: number[] = time.map(() => 1), buy: number[] = time.map(() => -1)) => ({
  time: Float64Array.from(time),
  open: Float64Array.from(v),
  high: Float64Array.from(v),
  low: Float64Array.from(v),
  close: Float64Array.from(v),
  volume: Float64Array.from(v),
  buy: Float64Array.from(buy),
});
const rows = (c: ReturnType<typeof replayFrame>) => [...c.time].map((t, i) => [t, c.open[i], c.high[i], c.low[i], c.close[i], c.volume[i], c.buy[i]]);

Deno.test('a timeframe is held as far as the chart reaches, and a warm-up before that', () => {
  assertEquals(frameDepth(0, 10 * 3_600_000, 3_600_000), 1010);
  assertEquals(frameDepth(0, 100_000 * 60_000, 60_000), 5000);
  assertEquals(frameDepth(Number.NaN, 5, 60_000), 1000);
});

Deno.test('a replay sees the bars before its cursor, and the running one made of the chart’s', () => {
  const frame = cols([0, 100, 200, 300], [1, 2, 3, 4]);
  const chart = { ...cols([150, 200, 250], [5, 6, 9], [1, 2, 3]), high: Float64Array.from([5, 20, 9]), low: Float64Array.from([5, 2, 9]) };
  assertEquals(rows(replayFrame(frame, chart, 200)), [[0, 1, 1, 1, 1, 1, -1], [100, 2, 2, 2, 2, 2, -1], [200, 6, 20, 2, 9, 15, 5]]);
  const unsure = { ...chart, buy: Float64Array.from([1, -1, 3]) };
  assertEquals(replayFrame(frame, unsure, 200).buy.at(-1), -1);
});

Deno.test('a replay whose chart does not reach back to the running bar gives none', () => {
  const frame = cols([0, 100, 200]);
  assertEquals([...replayFrame(frame, cols([250, 275]), 200).time], [0, 100]);
  assertEquals([...replayFrame(frame, cols([150, 175]), 200).time], [0, 100], 'nor one with no bar in it yet');
});

Deno.test('streamed bars follow the history: closed ones, and the one running now', () => {
  const live = new Map([
    [100, { openTime: 100, open: 7, high: 7, low: 7, close: 7, volume: 7, closed: true }],
    [200, { openTime: 200, open: 8, high: 8, low: 8, close: 8, volume: 8, buy: 3, closed: true }],
    [300, { openTime: 300, open: 9, high: 9, low: 9, close: 9, volume: 9, closed: false }],
  ]);
  assertEquals(rows(withLive(cols([0, 100]), live, 300)), [[0, 1, 1, 1, 1, 1, -1], [100, 1, 1, 1, 1, 1, -1], [200, 8, 8, 8, 8, 8, 3], [300, 9, 9, 9, 9, 9, -1]]);
  // One that ran past its end without the exchange saying it closed may be missing trades: not given.
  assertEquals([...withLive(cols([0, 100]), live, 400).time], [0, 100, 200]);
});
