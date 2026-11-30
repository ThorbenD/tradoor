/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import type { StudyMeta } from '../engine/protocol.ts';
import { newRow, presets, readRuleText, rowFilled, studySources, writeRow, writeRule } from './rule-text.ts';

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
  assertEquals(list.at(-3)!.label.startsWith('Volume spike'), true);
});

Deno.test('a row is filled when the fields its condition reads are', () => {
  assertEquals(rowFilled(newRow('close', 'crossing')), false, 'no value yet');
  assertEquals(rowFilled(newRow('close', 'crossing', { value: '30' })), true);
  assertEquals(rowFilled(newRow('close', 'crossing', { against: 'line', line: 'ema:50/ema' })), true, 'the empty value is not read');
  assertEquals(rowFilled(newRow('close', 'moving_up', { value: '5', bars: ' ' })), false);
  assertEquals(rowFilled(newRow('rsi:14/rsi', 'bull_div')), true, 'a divergence starts filled');
});
