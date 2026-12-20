/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import { MAX_JUMP_BARS, rangeCloses } from './range-bars.ts';

Deno.test('a trade inside the range closes nothing', () => {
  assertEquals(rangeCloses(105, 100, 110, 10), []);
  assertEquals(rangeCloses(105, 100, 95, 10), []);
});

Deno.test('a bar closes at its low plus the range, or its high less it', () => {
  assertEquals(rangeCloses(105, 100, 111, 10), [110]);
  assertEquals(rangeCloses(105, 100, 94, 10), [95]);
});

Deno.test('a jump of several ranges leaves a bar for each', () => {
  assertEquals(rangeCloses(100, 100, 135, 10), [110, 120, 130]);
  assertEquals(rangeCloses(100, 100, 70, 10), [90, 80]);
  assertEquals(rangeCloses(100, 100, 102, 1), [101]);
});

Deno.test('a wild print stops after a bounded number of bars', () => {
  assertEquals(rangeCloses(100, 100, 1e9, 1).length, MAX_JUMP_BARS);
});
