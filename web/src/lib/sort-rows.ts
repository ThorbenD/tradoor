/** Sorting a table's rows by one column (panels/sort-table draws the headers). */

/** What a column sorts by in a row: a number or words; nothing sorts last, whichever way. */
export type SortKey<T> = (row: T) => number | string | null | undefined;
export type Sort = { col: string; desc: boolean } | null;

/** The order a list is in by one column; rows that tie keep their order. */
export function sortRows<T>(list: readonly T[], key: SortKey<T>, desc: boolean): T[] {
  const rows = list.map((row, i) => ({ row, i, v: key(row) }));
  const none = (v: unknown) => v === null || v === undefined || (typeof v === 'number' && Number.isNaN(v));
  rows.sort((x, y) => {
    if (none(x.v) || none(y.v)) return none(x.v) === none(y.v) ? x.i - y.i : none(x.v) ? 1 : -1;
    const c = typeof x.v === 'number' && typeof y.v === 'number' ? x.v - y.v : String(x.v).localeCompare(String(y.v), undefined, { numeric: true, sensitivity: 'base' });
    return c === 0 ? x.i - y.i : desc ? -c : c;
  });
  return rows.map((r) => r.row);
}

/** The next sort after a click on `col`: its first way, then the other, then none. */
export function nextSort(now: Sort, col: string, words: boolean): Sort {
  const first = !words;
  if (now?.col !== col) return { col, desc: first };
  return now.desc === first ? { col, desc: !first } : null;
}
