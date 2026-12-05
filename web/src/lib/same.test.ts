/// <reference lib="deno.ns" />
/** Values compared as their JSON would read, without writing it out. */
import { assertEquals } from 'jsr:@std/assert@1';
import { same } from './same.ts';

Deno.test('the same values, however nested, are the same; any difference is not', () => {
  const legend = () => ({ index: 3, time: 1, ohlc: [1, 2, 0.5, 1.5], values: { rsi: [55.2, null] }, cursor: { y: 10, price: 100 } });
  assertEquals(same(legend(), legend()), true);
  assertEquals(same(legend(), { ...legend(), time: 2 }), false);
  assertEquals(same(legend(), { ...legend(), values: { rsi: [55.2, 1] } }), false);
  assertEquals(same(legend(), { ...legend(), extra: 1 }), false);
  assertEquals(same([1, 2], [1, 2, 3]), false);
  assertEquals(same([1], { 0: 1 }), false);
  assertEquals(same('1', 1), false);
  assertEquals(same(null, {}), false);
});

Deno.test('as JSON reads it: NaN is NaN, and a key holding undefined is no key', () => {
  assertEquals(same(Number.NaN, Number.NaN), true);
  assertEquals(same({ a: 1, b: undefined }, { a: 1 }), true);
  assertEquals(same({ a: 1 }, { a: 1, b: undefined }), true);
  assertEquals(same({ a: undefined }, { b: 1 }), false);
});
