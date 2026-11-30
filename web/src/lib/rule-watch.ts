/**
 * Rule alerts watched by the page: each is weighed when a bar of its timeframe
 * closes, never on a trade, on the bars every chart reads (lib/rule-check).
 * Loaded by lib/alerts only in the tab that watches, and only once an active
 * rule alert exists.
 *
 * A bar that closed before the alert was made is never told, and one that
 * closed before this tab was watching only if it closed a moment ago: the page
 * was not there to see it. The server records a bar's
 * trigger once however many tabs tell it (`last_bar`).
 */
import { alertState, ruleFired } from './alerts';
import { checkRule } from './rule-check';
import type { Alert } from './api';

/** Bars weighed: enough for a long average to settle as the chart's has. */
const LOOKBACK = 1000;
/** After a bar's close, how long before it is weighed: the exchange's closing trades reach the history by then. */
const SETTLE_MS = 4_000;
/** The bar due is not in the history yet: asked again this soon, for a few minutes. */
const RETRY_MS = 5_000;
const RETRY_FOR_MS = 5 * 60_000;
/** Then, or after a failure, once a minute. */
const SLOW_MS = 60_000;
/** A bar that closed longer ago than this, on the first look, was not seen by this page. */
const FRESH_MS = 2 * 60_000;

interface Watch {
  key: string;
  /** The newest closed bar seen, null before the first look. */
  closed: number | null;
  /** When the next bar is due closed. */
  expected: number;
  due: number;
  busy: boolean;
}

const watches = new Map<number, Watch>();
let started = false;

export function watchRules(): void {
  if (started) return;
  started = true;
  setInterval(tick, 1000);
  tick();
}

function tick(): void {
  const now = Date.now();
  const active = alertState.alerts.filter((a) => a.active && a.condition === 'rule' && a.rule && a.timeframe);
  const ids = new Set(active.map((a) => a.id));
  for (const id of watches.keys()) if (!ids.has(id)) watches.delete(id);
  for (const a of active) {
    const key = `${a.market} ${a.timeframe} ${a.rule}`;
    let w = watches.get(a.id);
    if (!w || w.key !== key) {
      w = { key, closed: null, expected: 0, due: 0, busy: false };
      watches.set(a.id, w);
    }
    if (w.busy || now < w.due) continue;
    w.busy = true;
    const held = w;
    void look(a, held).finally(() => (held.busy = false));
  }
}

async function look(a: Alert, w: Watch): Promise<void> {
  try {
    const r = await checkRule(a.rule!, a.market, a.timeframe!, LOOKBACK);
    const now = Date.now();
    if (r.closed === null || r.close === null) {
      w.due = now + SLOW_MS;
      return;
    }
    if (w.closed === null || r.closed > w.closed) {
      const closedAt = r.closed + r.barMs;
      // A bar that closed before the alert was made is not its to tell.
      const seen = closedAt > a.createdAt && (w.closed !== null || now - closedAt < FRESH_MS);
      if (seen && r.fired.at(-1) === r.closed && (a.lastBar ?? -Infinity) < r.closed) ruleFired(a, r.close, r.closed);
      w.closed = r.closed;
      w.expected = closedAt + r.barMs;
      w.due = w.expected + SETTLE_MS;
    } else {
      w.due = now + (now < w.expected + RETRY_FOR_MS ? RETRY_MS : SLOW_MS);
    }
  } catch {
    w.due = Date.now() + SLOW_MS;
  }
}
