/** Read off a formula run's text, apart from the module so a test can read it too. */

/** The markets a run asked for and was not given (`want`), and the ones given that it read (`read`). */
export function othersOf(meta: string, wanted: Set<string>, read: Set<string>): void {
  for (const m of meta.matchAll(/^(want|read)\t(.+)$/gm)) (m[1] === 'want' ? wanted : read).add(m[2]!);
}

/** The timeframes a run reads (`frame`), and those whose bar due is not given yet (`late`). */
export function framesOf(meta: string, frames: Set<string>, late: Set<string>): void {
  for (const m of meta.matchAll(/^(frame|late)\t(.+)$/gm)) (m[1] === 'frame' ? frames : late).add(m[2]!);
}

/** The chart bars, by open time, a run asked to look inside (`inside`). */
export function insideOf(meta: string, times: Set<number>): void {
  for (const m of meta.matchAll(/^inside\t(\d+)$/gm)) times.add(Number(m[1]));
}

/** Its name in the legend: the title it gives itself in place of its name and settings, its author's mark kept. */
export function labelOf(meta: string, label: string): string {
  const title = /^title\t(.+)$/m.exec(meta)?.[1];
  return title ? title + (/ · @\S+$/.exec(label)?.[0] ?? '') : label;
}
