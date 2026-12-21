/**
 * A table's headers that sort it: a click sorts by that column (numbers biggest or newest first, words A to Z),
 * a second the other way, a third back to the table's own order. Each table keeps its choice in this browser.
 */
import { createSignal, type JSX } from 'solid-js';
import { readJson, writePref } from '../lib/prefs';
import { nextSort, sortRows, type Sort, type SortKey } from '../lib/sort-rows';

/** A header that sorts its table: what tableSort gives as `Th`. */
export type SortTh = (p: { col: string; num?: boolean; tip?: string; children: JSX.Element }) => JSX.Element;

export function tableSort<T>(name: string, cols: Record<string, SortKey<T>>) {
  const pref = `tableSort:${name}`;
  const saved = readJson(pref) as Sort;
  const [sort, setSort] = createSignal<Sort>(saved && typeof saved.col === 'string' && cols[saved.col] ? { col: saved.col, desc: saved.desc === true } : null);
  const pick = (col: string, words: boolean) => {
    const next = nextSort(sort(), col, words);
    setSort(next);
    writePref(pref, JSON.stringify(next));
  };
  const sorted = (list: readonly T[]): T[] => {
    const s = sort();
    const key = s && cols[s.col];
    return key ? sortRows(list, key, s.desc) : [...list];
  };
  /** A header that sorts by `col`; `num` for a column of numbers (right-aligned, biggest first). */
  const Th: SortTh = (p) => {
    const on = () => sort()?.col === p.col;
    return (
      <th class={p.num ? 'num om-sortable' : 'om-sortable'} data-tip={p.tip} aria-sort={on() ? (sort()!.desc ? 'descending' : 'ascending') : 'none'}>
        <button class="om-sorthead" classList={{ on: on(), num: p.num }} onClick={() => pick(p.col, !p.num)}>
          <span>{p.children}</span>
          <svg class="om-sortmark" classList={{ up: on() && !sort()!.desc }} viewBox="0 0 8 8" width="7" height="7" aria-hidden="true">
            <path d="M1 2.5L4 5.5L7 2.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
          </svg>
        </button>
      </th>
    );
  };
  return { sort, sorted, Th };
}
