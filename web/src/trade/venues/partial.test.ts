import { assertEquals } from 'jsr:@std/assert';
import { isPartial, partialSize } from './common.ts';

const two = (x: number) => Math.floor(x * 100 + 1e-9) / 100;

Deno.test('a partial exit is its share of the position, rounded down', () => {
  assertEquals(partialSize(1, 0.5, 0, two), 0.5);
  assertEquals(partialSize(-0.07, 0.25, 0, two), 0.01);
});

Deno.test('a partial exit takes no more than the other partial exits leave', () => {
  assertEquals(partialSize(1, 0.5, 0.75, two), 0.25);
  assertEquals(partialSize(1, 0.25, 1, two), 0);
});

Deno.test('an exit for less than the position is a partial one; the position tp/sl never is', () => {
  assertEquals(isPartial({ size: 0.5, positionTpsl: false }, -1), true);
  assertEquals(isPartial({ size: 1, positionTpsl: false }, -1), false);
  assertEquals(isPartial({ size: 0, positionTpsl: true }, 1), false);
});
