import { assertEquals } from 'jsr:@std/assert';
import { painted, reorder } from './drawing-order.ts';

type D = { id: number; style: Record<string, string | number | boolean> };
const d = (id: number, order?: number): D => ({ id, style: order === undefined ? {} : { order } });
const apply = (list: D[], changes: Map<number, number>) =>
  painted(list.map((x) => (changes.has(x.id) ? { ...x, style: { ...x.style, order: changes.get(x.id)! } } : x))).map((x) => x.id);

Deno.test('drawings are painted by their order, then as made', () => {
  assertEquals(painted([d(1), d(2, -1), d(3), d(4, 2)]).map((x) => x.id), [2, 1, 3, 4]);
});

Deno.test('to the front or the back takes one value', () => {
  const list = [d(1), d(2), d(3)];
  assertEquals(reorder(list, 1, 'front'), new Map([[1, 1]]));
  assertEquals(apply(list, reorder(list, 1, 'front')), [2, 3, 1]);
  assertEquals(apply(list, reorder(list, 3, 'back')), [3, 1, 2]);
  assertEquals(reorder(list, 3, 'front').size, 0, 'already there');
});

Deno.test('a step among equals numbers them afresh, a step between two orders one value', () => {
  const list = [d(1), d(2), d(3), d(4)];
  assertEquals(apply(list, reorder(list, 1, 'forward')), [2, 1, 3, 4]);
  assertEquals(apply(list, reorder(list, 4, 'backward')), [1, 2, 4, 3]);
  const spaced = [d(1, 0), d(2, 1), d(3, 2)];
  assertEquals(reorder(spaced, 1, 'forward'), new Map([[1, 1.5]]));
  assertEquals(apply(spaced, reorder(spaced, 1, 'forward')), [2, 1, 3]);
});
