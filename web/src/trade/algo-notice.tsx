/**
 * Algos run in this tab's trade worker: a TWAP's slices are sent from here, a chase moved from here.
 * While one runs, leaving asks first (the browser's own words: a page may not choose them), and a bar
 * says what closing does: the algo stops, what it had still to send is never sent, and an order it had
 * resting stays on the exchange (trade/algos.ts). Loaded with the order system, not with the page.
 */
import { createRoot, For, Show } from 'solid-js';
import { insert } from 'solid-js/web';
import type { AlgoState } from './protocol';
import { tl, tlf } from '../lib/i18n';

const NAMES: Record<string, string> = { chase: 'Chase', twap: 'TWAP', when: 'When' };

let watching = false;

/** Algos a tab was still running when it closed or reloaded, kept for the next page to show. */
const CUT_KEY = 'tradoor:cutAlgos';
const CUT_KEPT_MS = 24 * 3600_000;

const readCut = (): AlgoState[] => {
  try {
    const list = JSON.parse(localStorage.getItem(CUT_KEY) ?? '[]') as AlgoState[];
    return Array.isArray(list) ? list.filter((a) => a && a.spec && Date.now() - a.ended < CUT_KEPT_MS) : [];
  } catch {
    return [];
  }
};

/**
 * The algos a closed or reloaded tab cut short, taken once: stopped, with how far each got. Before this
 * a reload took them off the page without a word, and only a position's size said a TWAP stopped at 6 of 8.
 */
export function cutShort(): AlgoState[] {
  const list = readCut();
  try {
    localStorage.removeItem(CUT_KEY);
  } catch {
    // Read only: they may show again next time, nothing worse.
  }
  return list;
}

export function watchLeaving(algos: () => AlgoState[]): void {
  if (watching) return;
  watching = true;
  // Only those that keep sending or moving orders, or wait to send one (a When's condition): a scale's or a
  // swarm's orders, once placed, are the exchange's own and fill with tradoor closed.
  const live = () => algos().filter((a) => (a.spec.kind === 'twap' || a.spec.kind === 'chase' || a.spec.kind === 'when') && (a.status === 'running' || a.status === 'paused'));
  addEventListener('beforeunload', (e) => {
    if (!live().length) return;
    e.preventDefault();
    e.returnValue = true;
  });
  addEventListener('pagehide', () => {
    const now = Date.now();
    const cut = live().map((a): AlgoState => ({
      ...a,
      status: 'stopped',
      ended: now,
      sliceAt: undefined,
      nextAt: undefined,
      detail: a.spec.kind === 'when' && !a.filled
        ? tl('its tab closed or reloaded before its condition was met')
        : a.spec.kind === 'twap'
        ? tlf('its tab closed or reloaded after {0} of {1} slices', a.lotsDone, a.lotsTotal)
        : tl('its tab closed or reloaded'),
    }));
    if (!cut.length) return;
    try {
      // Another tab's, not yet shown, are kept beside this one's.
      localStorage.setItem(CUT_KEY, JSON.stringify([...readCut().filter((a) => !cut.some((c) => c.id === a.id)), ...cut]));
    } catch {
      // Storage full or closed: the algos stop as before, unrecorded.
    }
  });
  const bar = document.createElement('div');
  document.body.append(bar);
  createRoot(() =>
    insert(bar, () => (
      <Show when={live().length}>
        <div class="algo-leave" role="status">
          <span class="algo-leave-dot" aria-hidden="true" />
          <span class="algo-leave-text">
            <For each={live()}>{(a, i) => `${i() ? ', ' : ''}${NAMES[a.spec.kind] ?? a.spec.kind} ${a.spec.coin}`}</For>
            {' '}
            {tl('running in this tab.')} {tlf('Keep this tab open: closing or reloading it stops {0}, and what is still to be sent is cancelled. An order already resting stays on the exchange.', live().length > 1 ? tl('them') : tl('it'))}
          </span>
        </div>
      </Show>
    )),
  );
}
