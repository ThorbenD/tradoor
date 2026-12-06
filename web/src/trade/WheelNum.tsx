/**
 * A number field set with the mouse wheel: a notch up or down is one step,
 * Shift ten steps, Ctrl or Alt a tenth of one; the arrow keys the same; and
 * it can still be typed. Every Scaler field is one, so a ladder is set up
 * without the keyboard. With `slide`, a slider under it too, over that range
 * (on a log scale for a range as wide as a size's).
 */
import { createSignal, Show } from 'solid-js';
import { tl } from '../lib/i18n';
import { Slider } from './Slider';

/** Pixels of wheel movement a step. */
const NOTCH = 40;

export function WheelNum(props: { label: string; tip?: string; value: number; set: (v: number) => void; step: number; min?: number; max?: number; digits: number; unit?: string; disabled?: boolean; slide?: { min: number; max: number; log?: boolean; marks?: boolean } }) {
  const [typing, setTyping] = createSignal<string | null>(null);
  let acc = 0;
  const clamp = (v: number) => Math.min(props.max ?? Infinity, Math.max(props.min ?? -Infinity, v));
  const fix = (v: number) => Number(clamp(v).toFixed(props.digits));
  const nudge = (dir: number, e: { shiftKey: boolean; ctrlKey: boolean; altKey: boolean }) => {
    const by = props.step * (e.shiftKey ? 10 : e.ctrlKey || e.altKey ? 0.1 : 1);
    setTyping(null);
    props.set(fix(props.value + dir * by));
  };
  const commit = () => {
    const t = typing();
    if (t === null) return;
    setTyping(null);
    const n = Number(t);
    if (t.trim() !== '' && Number.isFinite(n)) props.set(fix(n));
  };
  // The slider's place, 0 to 1000, and back: a log one moves by ratios, rounded to the step after.
  const toPos = (v: number, r: { min: number; max: number; log?: boolean }) =>
    1000 * Math.min(1, Math.max(0, r.log ? Math.log(Math.max(v, r.min) / r.min) / Math.log(r.max / r.min) : (v - r.min) / (r.max - r.min)));
  const fromPos = (pos: number, r: { min: number; max: number; log?: boolean }) => {
    const v = r.log ? r.min * (r.max / r.min) ** (pos / 1000) : r.min + ((r.max - r.min) * pos) / 1000;
    if (!r.log) return fix(Math.round(v / props.step) * props.step);
    // Two figures: 1,300 or 48,000, not 1,287.
    const unit = 10 ** Math.max(0, Math.floor(Math.log10(v)) - 1);
    return fix(Math.round(v / unit) * unit);
  };
  return (
    <label class="om-wheel" classList={{ off: !!props.disabled, slid: !!props.slide }} data-tip={props.tip ? `${tl(props.tip)} · ${tl('wheel to change, Shift ×10, Ctrl ÷10')}` : tl('wheel to change, Shift ×10, Ctrl ÷10')}>
      <span>{tl(props.label)}</span>
      {/* The box and its unit together: the unit stays inside the box, whatever is under it. */}
      <span class="om-in">
        <input
          class="om-input num"
          inputmode="decimal"
          data-pick=""
          disabled={props.disabled}
          value={typing() ?? props.value.toFixed(props.digits)}
          onInput={(e) => setTyping(e.currentTarget.value)}
          onBlur={commit}
          onKeyDown={(e) => {
            if (e.key === 'Enter') return commit();
            if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
              e.preventDefault();
              nudge(e.key === 'ArrowUp' ? 1 : -1, e);
            }
          }}
          onWheel={(e) => {
            if (props.disabled) return;
            // Not the page's scroll, nor the browser's zoom on Ctrl.
            e.preventDefault();
            // A mouse notch is one step; a trackpad's small movements add up to one.
            const d = (e.deltaY || e.deltaX) * (e.deltaMode === 1 ? 40 : 1);
            if (Math.abs(d) >= NOTCH) return (acc = 0), nudge(d < 0 ? 1 : -1, e);
            acc += d;
            if (Math.abs(acc) >= NOTCH) {
              nudge(acc < 0 ? 1 : -1, e);
              acc = 0;
            }
          }}
        />
        <Show when={props.unit}>
          <i class="dim">{props.unit}</i>
        </Show>
      </span>
      <Show when={props.slide}>
        {(r) => (
          <Slider
            value={toPos(props.value, r()) / 1000}
            marks={r().marks}
            set={(f) => (setTyping(null), props.set(fromPos(f * 1000, r())))}
            disabled={props.disabled}
            text={props.unit === '$' ? `$${props.value.toLocaleString('en-US', { maximumFractionDigits: props.digits })}` : `${props.value.toFixed(props.digits)}${props.unit ?? ''}`}
            step={(dir, big) => nudge(dir, { shiftKey: big, ctrlKey: false, altKey: false })}
            tip={props.tip ? `${tl(props.tip)} · ${tl('drag, or the mouse wheel')}` : tl('drag, or the mouse wheel')}
          />
        )}
      </Show>
    </label>
  );
}
