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

/** What a chart draws, each read at a zoom of its own: profiles and footprint cells want wider columns than candles. */
export type ViewKind = 'candles' | 'tpo' | 'footprint';
export const VIEW_KINDS: readonly ViewKind[] = ['candles', 'tpo', 'footprint'];

/** The panel field each kind's view is saved in. */
export const VIEW_FIELD = { candles: 'view', tpo: 'viewTpo', footprint: 'viewFootprint' } as const satisfies Record<ViewKind, string>;

/** Where the reader's default view for a kind is kept, per browser: a zoom in pixels suits one screen. */
export function viewDefaultKey(kind: ViewKind): string {
  return kind === 'candles' ? 'chart.viewDefault' : `chart.viewDefault.${kind}`;
}
