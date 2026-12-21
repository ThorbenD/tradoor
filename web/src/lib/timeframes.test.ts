/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import { allTimeframes, barStart, isChartTimeframe, isTimeframe, isTradeBars, stepTimeframe, TIMEFRAMES, tfCompare, tfGroup, tfLabel, tfName } from './timeframes.ts';
import { timeframeError } from './timeframe-input.ts';

Deno.test('the built-in timeframes are timeframes, shortest first', () => {
  for (const t of TIMEFRAMES) assertEquals(isChartTimeframe(t.value), true, t.value);
  const values = TIMEFRAMES.map((t) => t.value);
  assertEquals([...values].sort(tfCompare), values);
});

Deno.test("a reader's own is a count and a unit the history folds into", () => {
  for (const tf of ['1s', '2s', '45s', '90s', '7m', '10m', '45m', '90m', '719m', '1000m', '3h', '23h', '36h', '5d', '365d', '500d', '3w', '52w', '18M', '24M', '36M', '999999M']) assertEquals(isTimeframe(tf), true, tf);
  for (const tf of ['', 'm', 's', '0s', '60s', '120s', '0m', '07m', '60m', '120m', '720m', '1440m', '24h', '48h', '1000000M', '7x', '7 m', '-7m', '1.5h', 7, null]) assertEquals(isTimeframe(tf), false, String(tf));
});

Deno.test('a length the engine cannot fold says why', () => {
  assertEquals(timeframeError(7, 'm'), null);
  assertEquals(timeframeError(45, 's'), null);
  assertEquals(timeframeError(120, 's'), '2m: whole minutes go in minutes');
  assertEquals(timeframeError(0, 'm'), 'A whole number, 1 or more');
  assertEquals(timeframeError(2.5, 'h'), 'A whole number, 1 or more');
  assertEquals(timeframeError(48, 'h'), '2D: whole days go in days');
  assertEquals(timeframeError(36, 'h'), null);
  assertEquals(timeframeError(120, 'm'), '2h: whole hours go in hours');
  assertEquals(timeframeError(36, 'M'), null);
  assertEquals(timeframeError(1_000_000, 'M'), 'Up to 999,999');
  assertEquals(timeframeError(3, 'y'), 'Pick a unit');
});

Deno.test("a reader's own is labelled and named like the built-in ones", () => {
  assertEquals([tfLabel('7m'), tfLabel('3h'), tfLabel('5d'), tfLabel('3w'), tfLabel('18M'), tfLabel('1d')], ['7m', '3h', '5D', '3W', '18M', 'D']);
  assertEquals([tfName('7m'), tfName('1h'), tfName('18M')], ['7 minutes', '1 hour', '18 months']);
  assertEquals([tfGroup('45s'), tfGroup('45m'), tfGroup('3h'), tfGroup('5d'), tfGroup('3w'), tfGroup('18M')], [0, 1, 2, 3, 4, 5]);
});

Deno.test("the reader's own sit among the built-in ones by length", () => {
  const all = allTimeframes(['7d', '90m', '7m', 'junk', '1h', '45s']);
  assertEquals(all.slice(0, 6), ['1s', '5s', '15s', '30s', '45s', '1m']);
  assertEquals(all.slice(all.indexOf('1m'), all.indexOf('1m') + 3), ['1m', '5m', '7m']);
  assertEquals(all.slice(all.indexOf('1h'), all.indexOf('1h') + 3), ['1h', '90m', '2h']);
  assertEquals(all.slice(all.indexOf('3d'), all.indexOf('3d') + 3), ['3d', '7d', '1w'], '7D before W');
  assertEquals(all.includes('junk'), false);
  assertEquals(all.filter((t) => t === '1h').length, 1);
});

Deno.test('the arrow keys step through them all, and out of one taken away', () => {
  const list = allTimeframes(['7m']);
  assertEquals(stepTimeframe('5m', 1, list), '7m');
  assertEquals(stepTimeframe('7m', 1, list), '15m');
  assertEquals(stepTimeframe('1m', -1, list), '30s');
  assertEquals(stepTimeframe('1s', -1, list), '1s');
  assertEquals(stepTimeframe('45m', 1), '1h', 'from where it would stand');
  assertEquals(stepTimeframe('45m', -1), '30m');
});

Deno.test('the built-in ones keep their spelling', () => {
  assertEquals(TIMEFRAMES.map((t) => t.label).join(' '), '1s 5s 15s 30s 1m 5m 15m 30m 1h 2h 4h 6h 12h D 2D 3D W 2W M 3M 6M 12M 1T 10T 100T 1000T 1R 10R 100R 1000R');
  assertEquals(TIMEFRAMES.filter((t) => !t.live).map((t) => t.value), ['2d', '3d', '2w', '3M', '6M', '12M']);
  assertEquals([tfName('1d'), tfName('1w'), tfName('1M'), tfName('5m'), tfName('12M'), tfName('1s'), tfName('30s')], ['Daily', 'Weekly', 'Monthly', '5 minutes', '12 months', '1 second', '30 seconds']);
});

Deno.test('a moment falls in the bar that opens before it, a week from Monday, a month from its 1st', () => {
  const t = Date.UTC(2026, 11, 20, 11, 31, 3); // Sunday 20 December 2026
  assertEquals(barStart(t, '1m'), Date.UTC(2026, 11, 20, 11, 31));
  assertEquals(barStart(t, '15m'), Date.UTC(2026, 11, 20, 11, 30));
  assertEquals(barStart(t, '4h'), Date.UTC(2026, 11, 20, 8));
  assertEquals(barStart(t, '1d'), Date.UTC(2026, 11, 20));
  assertEquals(barStart(t, '1w'), Date.UTC(2026, 11, 14), 'the Monday before');
  assertEquals(barStart(Date.UTC(2026, 11, 14), '1w'), Date.UTC(2026, 11, 14), 'a Monday is its own week');
  assertEquals(barStart(t, '1M'), Date.UTC(2026, 11, 1));
  assertEquals(barStart(t, '3M'), Date.UTC(2026, 9, 1));
});

Deno.test('ticks and ranges are bars of trades, after every length of time', () => {
  for (const tf of ['1T', '250T', '999999T', '1R', '25R']) assertEquals([isTradeBars(tf), isChartTimeframe(tf), isTimeframe(tf)], [true, true, false], tf);
  for (const tf of ['0T', '07R', '1000000T', 'T', '1t', '1r']) assertEquals(isChartTimeframe(tf), false, tf);
  assertEquals([tfName('1T'), tfName('100T'), tfName('1R'), tfName('10R')], ['1 tick', '100 ticks', '1 range', '10 ranges']);
  assertEquals([tfGroup('250T'), tfGroup('25R')], [6, 7]);
  const all = allTimeframes(['250T', '25R']);
  assertEquals(all.slice(all.indexOf('12M')), ['12M', '1T', '10T', '100T', '250T', '1000T', '1R', '10R', '25R', '100R', '1000R']);
});
