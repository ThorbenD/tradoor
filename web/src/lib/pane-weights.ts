/**
 * What the engine is sent of the panes' heights: every pane in order, always the whole list, since it keeps a
 * pane's last weight. A weight nobody set is marked `~`: the engine's own default, which it may still stretch
 * to fit a script's table. A folded pane is as small as a pane goes, a maximized one alone.
 */
export function weightsSent(saved: string, stacking: readonly string[], maxed: string | null | undefined, shut: readonly string[]): string {
  const set = saved.split(',').filter(Boolean).map((p) => p.split(':') as [string, string]);
  const order = [...set.map(([g]) => g), ...stacking.filter((g) => !set.some(([s]) => s === g))];
  const weight = new Map(set);
  return order
    .map((g) => {
      if (maxed) return `${g}:${g === maxed ? 50 : 0}`;
      if (shut.includes(g)) return `${g}:0.1`;
      // A 0 left by a maximize is no height anyone chose.
      const own = Number(weight.get(g));
      return own ? `${g}:${own}` : `${g}:~${g === 'price' ? 3 : 1}`;
    })
    .join(',');
}
