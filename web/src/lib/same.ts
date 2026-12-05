/**
 * Whether two plain values — numbers, strings, arrays, objects of them — hold
 * the same, as their JSON would read: NaN equals NaN, and a key holding
 * undefined is as good as no key. It stops at the first difference and builds
 * no string, where comparing JSON.stringify of each wrote both out whole.
 */
export function same(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a === 'number' && typeof b === 'number') return a !== a && b !== b;
  if (typeof a !== 'object' || typeof b !== 'object' || a === null || b === null) return false;
  if (Array.isArray(a)) {
    if (!Array.isArray(b) || a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) if (!same(a[i], b[i])) return false;
    return true;
  }
  if (Array.isArray(b)) return false;
  const [x, y] = [a as Record<string, unknown>, b as Record<string, unknown>];
  let held = 0;
  for (const k in x) {
    if (x[k] === undefined) continue;
    if (!same(x[k], y[k])) return false;
    held += 1;
  }
  for (const k in y) if (y[k] !== undefined) held -= 1;
  return held === 0;
}
