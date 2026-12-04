/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import type { StudyMeta } from '../engine/protocol.ts';
import { lengthOf, moreSources, newRow, presets, readRuleText, rowFilled, sourceLabel, studySources, withLength, writeRow, writeRule } from './rule-text.ts';

const meta = (id: string, label: string, keys: [string, string][]): StudyMeta => ({ id, label, group: 'price', hidden: false, stats: [], lines: keys.map(([key, l]) => ({ id: `${id}:${key}`, label: l, color: '#fff', width: 1 })) });

Deno.test('rows write the rule text the rules module reads', () => {
  assertEquals(writeRow(newRow('rsi:14/rsi', 'crossing_down', { value: '30' })), 'rsi:14/rsi crossing_down 30');
  assertEquals(writeRow(newRow('ema:21/ema', 'crossing_up', { against: 'line', line: 'ema:50/ema' })), 'ema:21/ema crossing_up ema:50/ema');
  assertEquals(writeRow(newRow('volume', 'greater', { against: 'average', times: '2', bars: '20' })), 'volume greater 2x20');
  assertEquals(writeRow(newRow('close', 'exiting', { lo: '30', hi: '70' })), 'close exiting 30..70');
  assertEquals(writeRow(newRow('close', 'moving_up', { value: '5', bars: '12' })), 'close moving_up:12 5');
  assertEquals(writeRow(newRow('close', 'rising', { bars: '3' })), 'close rising 3');
  assertEquals(writeRow(newRow('rsi:14/rsi', 'bull_div')), 'rsi:14/rsi bull_div 5:5:60');
  assertEquals(writeRow(newRow('close', 'greater', { value: ' 75,000 ' })), 'close greater 75000');
  assertEquals(writeRule([newRow('close', 'less', { value: '1' }), newRow('close', 'greater', { value: '2' })], true), 'close less 1 | close greater 2');
});

Deno.test('a rule this form wrote reads back into the same rows', () => {
  for (const text of ['rsi:14/rsi crossing_down 30 & volume greater 2x20', 'ema:21/ema crossing_up ema:50/ema', 'close exiting 30..70 | close moving_up:12 5', 'macd:12:26:9/histogram rising 3', 'rsi:14/rsi hidden_bear_div 5:3:60', 'close entering bb:20:2/lower..bb:20:2/upper']) {
    const read = readRuleText(text)!;
    assertEquals(writeRule(read.rows, read.any), text);
  }
  assertEquals(readRuleText('close above 3'), null);
  assertEquals(readRuleText('close'), null);
});

Deno.test("a chart's studies offer their lines, and not the ones a rule cannot read", () => {
  const studies = [meta('rsi:14', 'RSI 14', [['rsi', 'RSI 14']]), meta('bb:20:2', 'BB 20 2', [['upper', 'Upper'], ['basis', 'Basis'], ['lower', 'Lower']]), meta('oi:255:0:0', 'Aggregated OI', [['close', 'OI']])];
  assertEquals(studySources(studies).map((s) => [s.value, s.label]), [
    ['rsi:14/rsi', 'RSI 14'],
    ['bb:20:2/upper', 'BB 20 2 · Upper'],
    ['bb:20:2/basis', 'BB 20 2 · Basis'],
    ['bb:20:2/lower', 'BB 20 2 · Lower'],
  ]);
});

Deno.test('presets cross every pair of averages shorter over longer', () => {
  const list = presets([meta('ema:200', 'EMA 200', [['ema', 'EMA 200']]), meta('ema:21', 'EMA 21', [['ema', 'EMA 21']])]);
  const golden = list.find((p) => p.label === 'EMA 21 crosses above EMA 200')!;
  assertEquals(writeRule(golden.rows, false), 'ema:21/ema crossing_up ema:200/ema');
  assertEquals(list.at(-4)!.label.startsWith('Volume spike'), true);
});

Deno.test('a row is filled when the fields its condition reads are', () => {
  assertEquals(rowFilled(newRow('close', 'crossing')), false, 'no value yet');
  assertEquals(rowFilled(newRow('close', 'crossing', { value: '30' })), true);
  assertEquals(rowFilled(newRow('close', 'crossing', { against: 'line', line: 'ema:50/ema' })), true, 'the empty value is not read');
  assertEquals(rowFilled(newRow('close', 'moving_up', { value: '5', bars: ' ' })), false);
  assertEquals(rowFilled(newRow('rsi:14/rsi', 'bull_div')), true, 'a divergence starts filled');
});

Deno.test('the usual indicators are offered though the chart draws none, at a length typed', () => {
  const chart = studySources([meta('rsi:14', 'RSI 14', [['rsi', 'RSI 14']])]);
  const more = moreSources(chart);
  assertEquals(more.some((s) => s.value === 'rsi:14/rsi'), false, 'the chart already gives it');
  assertEquals(more.find((s) => s.value === 'vwap/vwap')?.label, 'VWAP');
  assertEquals(more.find((s) => s.value === 'macd:12:26:9/signal')?.label, 'MACD 12 26 9 · Signal');
  assertEquals(sourceLabel('ema:34/ema'), 'EMA 34');
  assertEquals(sourceLabel('formula:abc/x'), 'formula:abc/x');
  assertEquals([lengthOf('ema:21/ema'), lengthOf('bb:20:2/upper'), lengthOf('vwap/vwap'), lengthOf('close')], ['21', '20', null, null]);
  assertEquals([withLength('ema:21/ema', '34'), withLength('bb:20:2/upper', '30')], ['ema:34/ema', 'bb:30:2/upper']);
});

Deno.test('the usual presets come with an empty chart, and once where the chart gives the same', () => {
  const empty = presets([]).map((p) => p.label);
  for (const want of ['Price crosses above VWAP', 'EMA 9 crosses above EMA 21', 'Golden cross (SMA 50 above SMA 200)', 'MACD crosses above Signal', 'Stoch RSI: %K crosses above %D']) assertEquals(empty.includes(want), true, want);
  const withRsi = presets([meta('rsi:14', 'RSI 14', [['rsi', 'RSI 14']])]);
  assertEquals(withRsi.filter((p) => writeRule(p.rows, false) === 'rsi:14/rsi crossing_down 30').length, 1);
  assertEquals(withRsi.at(-4)!.label.startsWith('Volume spike'), true);
  assertEquals(withRsi.filter((p) => p.mine).length, 6, "the chart's RSI gives its own six, marked as the reader's");
  assertEquals(withRsi.some((p) => !p.mine && p.label === 'Close back inside Bollinger (20, 2)'), true);
});

Deno.test("the chart's VWAP offers presets on its own lines, its bands and last period's levels", () => {
  const vwap = meta('vwap:1:1:2:0', 'VWAP Week ±1 ±2', [['vwap', 'VWAP'], ['upper1', 'Upper 1'], ['lower1', 'Lower 1'], ['upper2', 'Upper 2'], ['lower2', 'Lower 2'], ['prevVah', 'pVAH'], ['prevVwap', 'pVWAP'], ['prevVal', 'pVAL']]);
  const list = presets([vwap]);
  const rule = (label: string) => writeRule(list.find((p) => p.label === `VWAP Week ±1 ±2: ${label}`)!.rows, false);
  assertEquals(rule('Price crosses above VWAP'), 'close crossing_up vwap:1:1:2:0/vwap');
  assertEquals(rule('Price above upper band 2'), 'close crossing_up vwap:1:1:2:0/upper2');
  assertEquals(rule('Price back inside band 1'), 'close entering vwap:1:1:2:0/lower1..vwap:1:1:2:0/upper1');
  assertEquals(rule('Price crosses below the previous VAL'), 'close crossing_down vwap:1:1:2:0/prevVal');
  assertEquals(list.some((p) => p.label.endsWith('band 3')), false, 'no third band on this chart');
  // The usual session VWAP is offered too, it being another line.
  assertEquals(list.some((p) => p.label === 'Price crosses above VWAP'), true);
});
