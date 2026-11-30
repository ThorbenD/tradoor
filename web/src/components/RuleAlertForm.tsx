/**
 * The alert form's Indicator mode: a rule over the built-in indicators, one to
 * four rows, each a line of the chart's studies (or a bar field) against a
 * number, another line, a channel or its own average, or a divergence; weighed
 * on a timeframe's closed bars (crates/core/src/rules.rs).
 *
 * As the rows change, the rule is weighed over the market's last thousand bars
 * and the form says how often it would have fired, with the latest times to
 * jump the chart to: how a reader sees a rule fire too often, or a
 * divergence's lag, before saving it.
 */
import { createEffect, createMemo, createSignal, For, Index, on, onCleanup, Show } from 'solid-js';
import { chartSlot, send } from '../engine/client';
import { chartStudies } from '../lib/chart-studies';
import { tl } from '../lib/i18n';
import { checkRule, type RuleCheck } from '../lib/rule-check';
import { FIELDS, rowFilled, isChannel, isCompare, isDivergence, isMove, isRise, newRow, presets, readRuleText, RULE_OPS, studySources, writeRule, type Against, type RuleRow, type RuleSource } from '../lib/rule-text';
import { allTimeframes } from '../lib/timeframes';
import { formatAlertTime } from '../lib/timezone';

const MAX_ROWS = 4;

export interface RuleFormValue {
  rule: string;
  timeframe: string;
  repeat: boolean;
}

export function RuleAlertForm(props: {
  market: string;
  /** The chart whose studies are offered, and whose view a look back jumps. */
  chartId: string | null;
  timeframe: string;
  /** The rule being edited. */
  rule?: string | null;
  repeat?: boolean;
  onChange: (value: RuleFormValue | null) => void;
}) {
  const studies = () => (props.chartId ? chartStudies(props.chartId) : []);
  const read = props.rule ? readRuleText(props.rule) : null;
  const [rows, setRows] = createSignal<RuleRow[]>(read?.rows ?? [newRow()]);
  const [any, setAny] = createSignal(read?.any ?? false);
  const [timeframe, setTimeframe] = createSignal(props.timeframe);
  const [repeat, setRepeat] = createSignal(props.repeat ?? false);
  const [look, setLook] = createSignal<{ result: RuleCheck } | { error: string } | null>(null);

  const sources = createMemo<RuleSource[]>(() => {
    const list = [...FIELDS, ...studySources(studies())];
    // An edited rule's line whose study has left the chart is still offered as it is.
    for (const r of rows()) for (const t of [r.left, r.line, r.lo, r.hi]) if (t && t.includes('/') && !list.some((s) => s.value === t)) list.push({ value: t, label: t, study: null });
    return list;
  });
  const lines = () => sources().filter((s) => s.value !== 'volume' && s.value !== 'quote');
  const ready = createMemo(() => presets(studies()));
  const text = createMemo(() => writeRule(rows(), any()));

  /** A row with a field still empty: said plainly, not as the rules module's reason. */
  const unfinished = createMemo(() => !rows().every(rowFilled));

  createEffect(() => props.onChange(text() && !unfinished() ? { rule: text(), timeframe: timeframe().trim(), repeat: repeat() } : null));

  // Weighed a moment after the last change, the answer to the latest change only.
  let asked = 0;
  createEffect(
    on([text, timeframe, () => props.market], ([rule, tf, market]) => {
      const n = ++asked;
      if (unfinished()) {
        setLook({ error: tl('Fill in each row to see how often it would have fired.') });
        return;
      }
      const timer = setTimeout(() => {
        checkRule(rule, market, tf.trim(), 1000).then(
          (result) => n === asked && setLook({ result }),
          (e: unknown) => n === asked && setLook({ error: e instanceof Error ? e.message : String(e) }),
        );
      }, 350);
      onCleanup(() => clearTimeout(timer));
    }),
  );

  const patch = (i: number, p: Partial<RuleRow>) => setRows((list) => list.map((r, j) => (j === i ? { ...r, ...p } : r)));
  const choosePreset = (label: string) => {
    const p = ready().find((x) => x.label === label);
    if (!p) return;
    setRows(p.rows.map((r) => ({ ...r })));
    setAny(!!p.any);
  };

  /** Shows the chart around a bar it fired on. */
  const jump = (t: number, barMs: number) => {
    const id = props.chartId && chartSlot(props.chartId);
    if (id) send({ t: 'span', id, from: t - 60 * barMs, to: t + 20 * barMs });
  };

  // The values are read as accessors: a preset replaces a row, and its selects follow.
  const sourceSelect = (value: () => string, set: (v: string) => void, list: () => RuleSource[] = sources) => (
    <select value={value()} onChange={(e) => set(e.currentTarget.value)}>
      <For each={list()}>{(s) => <option value={s.value} selected={s.value === value()}>{tl(s.label)}</option>}</For>
    </select>
  );
  /** A channel's bound: a number typed, or a line picked. */
  const bound = (value: () => string, set: (v: string) => void) => (
    <span class="rl-bound">
      <select value={value().includes('/') ? value() : ''} onChange={(e) => set(e.currentTarget.value || '0')}>
        <option value="">{tl('Value')}</option>
        <For each={lines()}>{(s) => <option value={s.value} selected={s.value === value()}>{tl(s.label)}</option>}</For>
      </select>
      <Show when={!value().includes('/')}>
        <input inputmode="decimal" value={value()} onInput={(e) => set(e.currentTarget.value)} />
      </Show>
    </span>
  );

  return (
    <div class="rl">
      <label>
        {tl('Start from')}
        <select value="" onChange={(e) => (choosePreset(e.currentTarget.value), (e.currentTarget.value = ''))}>
          <option value="">{tl('A preset…')}</option>
          <For each={ready()}>{(p) => <option value={p.label}>{tl(p.label)}</option>}</For>
        </select>
      </label>
      <Index each={rows()}>
        {(row, i) => (
          <div class="rl-row">
            <div class="rl-line">
              {sourceSelect(() => row().left, (v) => patch(i, { left: v }))}
              <select value={row().op} onChange={(e) => patch(i, { op: e.currentTarget.value as RuleRow['op'] })}>
                <For each={RULE_OPS}>{(o) => <option value={o.value}>{tl(o.label)}</option>}</For>
              </select>
              <Show when={rows().length > 1}>
                <button type="button" class="rl-x" aria-label={tl('Remove')} onClick={() => setRows((list) => list.filter((_, j) => j !== i))}>
                  ×
                </button>
              </Show>
            </div>
            <div class="rl-line">
              <Show when={isCompare(row().op)}>
                <select value={row().against} onChange={(e) => patch(i, { against: e.currentTarget.value as Against, line: row().line || (lines().find((s) => s.value !== row().left)?.value ?? 'close') })}>
                  <option value="value">{tl('Value')}</option>
                  <option value="line">{tl('Line')}</option>
                  <option value="average">{tl('× its average')}</option>
                </select>
                <Show when={row().against === 'value'}>
                  <input inputmode="decimal" placeholder="30" value={row().value} onInput={(e) => patch(i, { value: e.currentTarget.value })} />
                </Show>
                <Show when={row().against === 'line'}>{sourceSelect(() => row().line, (v) => patch(i, { line: v }), lines)}</Show>
                <Show when={row().against === 'average'}>
                  <input inputmode="decimal" class="rl-n" value={row().times} onInput={(e) => patch(i, { times: e.currentTarget.value })} />
                  <span>{tl('× average of')}</span>
                  <input inputmode="numeric" class="rl-n" value={row().bars} onInput={(e) => patch(i, { bars: e.currentTarget.value })} />
                  <span>{tl('bars')}</span>
                </Show>
              </Show>
              <Show when={isChannel(row().op)}>
                {bound(() => row().lo, (v) => patch(i, { lo: v }))}
                <span>–</span>
                {bound(() => row().hi, (v) => patch(i, { hi: v }))}
              </Show>
              <Show when={isMove(row().op)}>
                <input inputmode="decimal" class="rl-n" placeholder="5" value={row().value} onInput={(e) => patch(i, { value: e.currentTarget.value })} />
                <span>{tl('% within')}</span>
                <input inputmode="numeric" class="rl-n" value={row().bars} onInput={(e) => patch(i, { bars: e.currentTarget.value })} />
                <span>{tl('bars')}</span>
              </Show>
              <Show when={isRise(row().op)}>
                <span>{tl('for')}</span>
                <input inputmode="numeric" class="rl-n" value={row().bars} onInput={(e) => patch(i, { bars: e.currentTarget.value })} />
                <span>{tl('bars')}</span>
              </Show>
              <Show when={isDivergence(row().op)}>
                <span>{tl('pivots')}</span>
                <input inputmode="numeric" class="rl-n" value={row().pivotLeft} onInput={(e) => patch(i, { pivotLeft: e.currentTarget.value })} />
                <span>/</span>
                <input inputmode="numeric" class="rl-n" value={row().pivotRight} onInput={(e) => patch(i, { pivotRight: e.currentTarget.value })} />
                <span>{tl('at most')}</span>
                <input inputmode="numeric" class="rl-n" value={row().span} onInput={(e) => patch(i, { span: e.currentTarget.value })} />
                <span>{tl('bars apart')}</span>
              </Show>
            </div>
            <Show when={isDivergence(row().op)}>
              <div class="rl-note">{tl('Told when the second pivot is known: its right-side bars after the low or high.')}</div>
            </Show>
          </div>
        )}
      </Index>
      <div class="rl-line">
        <Show when={rows().length < MAX_ROWS}>
          <button type="button" class="tb" onClick={() => setRows((list) => [...list, newRow()])}>
            {tl('+ Condition')}
          </button>
        </Show>
        <Show when={rows().length > 1}>
          <select value={any() ? 'any' : 'all'} onChange={(e) => setAny(e.currentTarget.value === 'any')}>
            <option value="all">{tl('All of them')}</option>
            <option value="any">{tl('Any of them')}</option>
          </select>
        </Show>
      </div>
      <label>
        {tl('Timeframe')}
        <input list="rl-timeframes" value={timeframe()} onInput={(e) => setTimeframe(e.currentTarget.value)} />
        <datalist id="rl-timeframes">
          <For each={allTimeframes([])}>{(t) => <option value={t} />}</For>
        </datalist>
      </label>
      <label>
        {tl('Trigger')}
        <select value={repeat() ? 'bar' : 'once'} onChange={(e) => setRepeat(e.currentTarget.value === 'bar')}>
          <option value="once">{tl('Only once')}</option>
          <option value="bar">{tl('Once per bar close')}</option>
        </select>
      </label>
      <div class="rl-look">
        <Show when={look()} keyed fallback={<span class="dim">{tl('Weighing…')}</span>}>
          {(r) => {
            if ('error' in r) return <span class="rl-error">▲ {r.error}</span>;
            const { fired, bars, barMs } = r.result;
            return (
              <>
                <span>
                  {fired.length === 0 ? tl('Would not have fired') : fired.length === 1 ? tl('Would have fired once') : `${tl('Would have fired')} ${fired.length}×`} {tl('in the last')} {bars} {tl('bars')}
                  <Show when={bars > 0 && fired.length > bars / 4}> · {tl('on many bars: a condition that holds, not one that turns')}</Show>
                </span>
                <Show when={fired.length > 0}>
                  <span class="rl-times">
                    <For each={fired.slice(-5).reverse()}>
                      {(t) => (
                        <button type="button" data-tip="Show on the chart" onClick={() => jump(t, barMs)}>
                          {formatAlertTime(t + barMs)}
                        </button>
                      )}
                    </For>
                  </span>
                </Show>
              </>
            );
          }}
        </Show>
      </div>
    </div>
  );
}
