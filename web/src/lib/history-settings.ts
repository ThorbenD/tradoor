/**
 * Settings of the candle history kept in this browser (engine/fill-worker):
 * the few lines Settings and the fill share, apart from both.
 */
import { createSignal } from 'solid-js';

const KEY = 'tradoor.history';

export interface HistorySettings {
  /** Fetch and keep history at all. */
  on: boolean;
  /** Megabytes kept at most: the markets read longest ago are let go first. */
  mb: number;
}

export const KEEP_MB = [100, 250, 500, 1000, 2000] as const;

function load(): HistorySettings {
  try {
    const raw = JSON.parse(localStorage.getItem(KEY) ?? '{}') as Partial<HistorySettings>;
    return { on: raw.on !== false, mb: KEEP_MB.includes(raw.mb as (typeof KEEP_MB)[number]) ? raw.mb! : 500 };
  } catch {
    return { on: true, mb: 500 };
  }
}

const [settings, setSettings] = createSignal<HistorySettings>(load());
export const historySettings = settings;

export function storeHistorySettings(next: HistorySettings): void {
  setSettings(next);
  try {
    localStorage.setItem(KEY, JSON.stringify(next));
  } catch {
    // Kept for this page only.
  }
}
