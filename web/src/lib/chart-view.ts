/**
 * A chart's zoom and right offset as the workspace keeps them, `spacing,right`:
 * pixels a bar, so candles keep their width however wide the chart, and bars of
 * room right of the newest (below zero: scrolled back into history).
 */
export function parseView(raw: string | null | undefined): [number, number] | null {
  const [a, b, extra] = (raw ?? '').split(',');
  if (extra !== undefined || !a || !b) return null;
  const spacing = Number(a);
  const right = Number(b);
  return spacing > 0 && spacing < 10_000 && Number.isFinite(right) && Math.abs(right) < 1e7 ? [spacing, right] : null;
}

/** Where the reader's default view is kept, per browser: a zoom in pixels suits one screen. */
export const VIEW_DEFAULT_KEY = 'chart.viewDefault';
