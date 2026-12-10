/**
 * Script alerts weighed in the page: a Frost Script's `alert(…)` calls, run by
 * the formula module (crates/frost-script-wasm) here in the page, loaded only
 * for a reader with a script alert or the alert form's Script mode open. The
 * bars are the chart worker's (`marketBars`), as a rule's are (lib/rule-check).
 *
 * Each alert draws a mark of its own; the bars its marks hit are where it would
 * have fired, and what its alerts said is read for the newest bar alone.
 */
import { call } from '../engine/client';
import { formulaReady, runFormula, type FormulaBars } from '../engine/formula';
import { frameDepth } from '../engine/frame-cols';
import { framesOf } from '../engine/formula-meta';
import type { RuleCheck } from './rule-check';
import { decimalsOf, readAlerts } from './script-read';
import { tfMs } from './timeframes';

export interface ScriptCheck extends Omit<RuleCheck, 'text' | 'title'> {
  /** What its alerts that held on the newest bar said, a line each; null where none held. */
  said: string | null;
  /** A timeframe it reads has not got its newest closed bar yet: ask again before weighing the close. */
  late: boolean;
}

/** A script over a market's last closed bars. Thrown: why it does not run, or has no alert. */
export async function checkScript(source: string, inputs: readonly number[], market: string, timeframe: string, bars = 1000): Promise<ScriptCheck> {
  const [x, k] = await Promise.all([formulaReady(), call('marketBars', { market, timeframe, bars })]);
  const n = k.time.length;
  const decimals = decimalsOf(n ? k.close[n - 1]! : 1);
  const run = (series: { timeframe: string; cols: FormulaBars }[]) => {
    // Closed bars alone: an alert never reads a forming one.
    const out = runFormula(x, source, inputs, k, decimals, null, { chart: timeframe, now: Date.now(), forming: false, series });
    if ('error' in out) throw new Error(out.error);
    return out;
  };
  let r = run([]);
  const [frames, late] = [new Set<string>(), new Set<string>()];
  framesOf(r.meta, frames, late);
  if (frames.size > 0) {
    const first = n ? k.time[0]! : Date.now();
    const series = await Promise.all([...frames].map(async (tf) => ({ timeframe: tf, cols: await call('marketBars', { market, timeframe: tf, bars: frameDepth(first, Date.now(), tfMs(tf)) }) })));
    r = run(series);
    late.clear();
    framesOf(r.meta, frames, late);
  }
  const read = readAlerts(r.meta, r.values, n);
  if (read.alerts === 0) throw new Error('This script has no alert(condition, "Text") to be told of.');
  if (r.meta.split('\n').some((row) => row.startsWith('want\t'))) throw new Error('An alert’s script reads its own market alone.');
  const fired = [...read.hits].sort((a, b) => a - b).map((i) => k.time[i]!);
  const newest = n - 1;
  return {
    late: late.size > 0,
    fired,
    said: read.hits.has(newest) ? read.said.filter((s) => s).join('\n') : null,
    closed: n ? k.time[newest]! : null,
    close: n ? k.close[newest]! : null,
    barMs: k.barMs,
    bars: n,
    from: n ? k.time[0]! : null,
  };
}
