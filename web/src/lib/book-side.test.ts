/// <reference lib="deno.ns" />
/** One side of a book in sorted arrays: the same answers a Map gave, the best and a price range found without a walk. */
import { assertEquals } from 'jsr:@std/assert@1';
import { Side } from './book-side.ts';

Deno.test('levels set, changed and taken away, as a Map keeps them', () => {
  const s = new Side(true);
  s.set(100, 1).set(99, 2).set(101, 3);
  s.set(99, 5);
  assertEquals(s.size, 3);
  assertEquals(s.get(99), 5);
  assertEquals(s.get(98), undefined);
  assertEquals(s.delete(101), true);
  assertEquals(s.delete(101), false);
  assertEquals(s.has(101), false);
  s.set(Number.NaN, 1);
  assertEquals([...s], [[100, 1], [99, 5]]);
});

Deno.test('the best is the highest bid and the lowest ask, the worst the other end', () => {
  const bids = new Side(true);
  const asks = new Side(false);
  assertEquals([bids.best(), asks.best()], [Number.NEGATIVE_INFINITY, Number.POSITIVE_INFINITY]);
  for (const p of [97, 99, 98]) bids.set(p, 1);
  for (const p of [102, 100, 101]) asks.set(p, 1);
  assertEquals([bids.best(), bids.worst(), bids.nth(1)], [99, 97, 98]);
  assertEquals([asks.best(), asks.worst(), asks.nth(1)], [100, 102, 101]);
  assertEquals(asks.keys(), [100, 101, 102]);
});

Deno.test('a snapshot loads sorted, empty levels left out, a price sent twice taken as the later', () => {
  const s = new Side(false);
  s.load([[103, 1], [101, 2], [102, 0], [101, 4], [Number.NaN, 1]]);
  assertEquals([...s], [[101, 4], [103, 1]]);
});

Deno.test('a side grows past its first room and keeps only its best when told', () => {
  const s = new Side(true);
  for (let i = 0; i < 1000; i++) s.set(i, i);
  assertEquals([s.size, s.best(), s.get(500)], [1000, 999, 500]);
  s.keepBest(10);
  assertEquals([s.size, s.best(), s.worst()], [10, 999, 990]);
});

Deno.test('a price range is read in place, both ends included', () => {
  const read = (s: Side, low: number, high: number) => {
    const out: number[] = [];
    s.within(low, high, (p) => out.push(p));
    return out;
  };
  const bids = new Side(true);
  const asks = new Side(false);
  for (let p = 90; p <= 100; p++) bids.set(p, 1);
  for (let p = 101; p <= 110; p++) asks.set(p, 1);
  assertEquals(read(bids, 95, 97), [95, 96, 97]);
  assertEquals(read(asks, 104.5, 106), [106, 105]);
  assertEquals(read(asks, 0, 1), []);
});

Deno.test('the keys are a copy: the side may change while they are gone through', () => {
  const s = new Side(true);
  for (const p of [1, 2, 3, 4]) s.set(p, 1);
  for (const p of s.keys()) if (p % 2 === 0) s.delete(p);
  assertEquals(s.keys(), [3, 1]);
});
