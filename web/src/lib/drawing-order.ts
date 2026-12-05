/**
 * Which drawing is painted over which. A drawing's style may carry an `order`;
 * it is painted after those with a lower one, and among equals in the order
 * they were made, so the later one is on top.
 */
type Shaped = { id: number; style: Record<string, string | number | boolean> };

export type OrderMove = 'front' | 'forward' | 'backward' | 'back';

export const orderOf = (d: Shaped): number => (typeof d.style.order === 'number' && Number.isFinite(d.style.order) ? d.style.order : 0);

/** The drawings in the order they are painted, the last on top. */
export function painted<T extends Shaped>(list: T[]): T[] {
  return list.map((d, i) => [d, i] as const).sort((a, b) => orderOf(a[0]) - orderOf(b[0]) || a[1] - b[1]).map(([d]) => d);
}

/**
 * The orders that change when a drawing is moved: one value when it fits
 * between its new neighbours, else every drawing numbered afresh. Empty when
 * it is already there.
 */
export function reorder(list: Shaped[], id: number, move: OrderMove): Map<number, number> {
  const now = painted(list);
  const from = now.findIndex((d) => d.id === id);
  const out = new Map<number, number>();
  if (from < 0) return out;
  const to = move === 'front' ? now.length - 1 : move === 'back' ? 0 : Math.max(0, Math.min(now.length - 1, from + (move === 'forward' ? 1 : -1)));
  if (to === from) return out;
  const next = now.filter((d) => d.id !== id);
  const moved = now[from]!;
  next.splice(to, 0, moved);
  const below = next[to - 1];
  const above = next[to + 1];
  // Between two of different orders, or at either end: one value says it.
  const lo = below ? orderOf(below) : undefined;
  const hi = above ? orderOf(above) : undefined;
  if (lo === undefined || hi === undefined || lo < hi) {
    out.set(id, lo === undefined ? hi! - 1 : hi === undefined ? lo + 1 : (lo + hi) / 2);
    return out;
  }
  next.forEach((d, i) => orderOf(d) !== i && out.set(d.id, i));
  return out;
}
