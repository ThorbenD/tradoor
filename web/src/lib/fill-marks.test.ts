import { assertEquals } from 'jsr:@std/assert';
import { collapseFills } from './fill-marks.ts';

const fill = (time: number, price: number, side: 'b' | 's', size = 1, label: string | null = null) => ({
  kind: side === 'b' ? 'markup' : 'markdown',
  points: [{ time, price }],
  label,
  style: { atBar: true, fill: side, size, account: 'a' } as Record<string, string | number | boolean>,
});
const HOUR = 3_600_000;

Deno.test('fills on one bar and side are one mark, at their average, drawn as one fill', () => {
  const out = collapseFills([fill(0, 100, 's', 1), fill(60_000, 103, 's', 2), fill(120_000, 99, 'b')], HOUR);
  assertEquals(out.length, 2);
  assertEquals(out[0]!.label, 'S');
  assertEquals(out[0]!.points[0]!.price, 102);
  assertEquals(out[0]!.style.badge, undefined);
  assertEquals(out[1]!.label, null);
});

Deno.test('fills on other bars stay apart, and other shapes pass through', () => {
  const line = { kind: 'horizontal', points: [{ time: 0, price: 1 }], label: 'x', style: {} };
  const out = collapseFills([fill(0, 100, 's'), line, fill(HOUR, 101, 's')], HOUR);
  assertEquals(out.length, 3);
  assertEquals(out[1], line);
});

Deno.test('a price box keeps its decimals', () => {
  const out = collapseFills([fill(0, 100.25, 'b', 1, '100.25'), fill(1, 100.75, 'b', 1, '100.75')], HOUR);
  assertEquals(out[0]!.label, '100.50');
});

Deno.test('one mark for several fills keeps every trade id, the whole size and the count, for its click', () => {
  const a = fill(0, 100, 'b', 1);
  const b = fill(60_000, 102, 'b', 3);
  a.style.tid = '11';
  b.style.tid = '12';
  const out = collapseFills([a, b], HOUR);
  assertEquals(out[0]!.style.tid, '11,12');
  assertEquals(out[0]!.style.size, 4);
  assertEquals(out[0]!.style.n, 2);
});
