import { createSignal, For } from 'solid-js';
/**
 * The size as a share of the most it could be: a track with marks at each quarter, dragged or clicked,
 * a little sticky at a mark; the mouse wheel and the arrow keys move it 1% (Shift 5%). Its share in a
 * bubble over the handle.
 *
 * While dragged the handle stays under the pointer, gliding, and the size follows it a whole percent at a
 * time. Let go, it stays where it was put: the size worked back from the order (rounded, and priced again
 * on every tick) would set it shaking. It follows the size again once that moves away, typed or otherwise.
 */
/**
 * Also any field's slider (WheelNum's `slide`): `text` the bubble's words in place of the share, `step` a
 * notch or arrow key's move (one way or the other, Shift held) in place of one percent.
 */
export function ShareSlider(props: { value: number; set: (f: number) => void; disabled?: boolean; text?: string; step?: (dir: number, big: boolean) => void; tip?: string }) {
  let track!: HTMLDivElement;
  /** Where the pointer holds it, 0 to 1, while it is dragged. */
  const [held, setHeld] = createSignal<number | null>(null);
  /** The share last chosen here, kept while the size stays near it. */
  const [chosen, setChosen] = createSignal<number | null>(null);
  const shown = () => held() ?? (chosen() !== null && Math.abs(props.value - chosen()!) < 0.015 ? chosen()! : props.value);
  /** A share rounded to a whole percent, a little sticky at a mark: 24% and 26% are a nudge from 25%. */
  const snap = (f: number) => {
    const mark = Math.round(f * 4) / 4;
    return Math.abs(f - mark) < 0.007 ? mark : Math.round(f * 100) / 100;
  };
  const choose = (f: number) => {
    const v = Math.min(1, Math.max(0, f));
    if (v === chosen() && held() === null) return;
    setChosen(v);
    props.set(v);
  };
  const follow = (e: PointerEvent) => {
    const r = track.getBoundingClientRect();
    const f = Math.min(1, Math.max(0, (e.clientX - r.left) / r.width));
    const v = snap(f);
    // At a mark the handle rests on it; between, it glides with the pointer.
    setHeld(v === Math.round(f * 4) / 4 ? v : f);
    if (v !== chosen()) setChosen(v), props.set(v);
  };
  const step = (dir: number, big: boolean) => (props.step ? props.step(dir, big) : choose(Math.round(shown() * 100 + dir * (big ? 5 : 1)) / 100));
  let wheel = 0;
  let wheelAt = 0;
  let wheelDir = 0;
  const pct = () => `${Math.round(snap(shown()) * 100)}%`;
  const at = () => `${shown() * 100}%`;
  return (
    <div
      ref={track}
      class="om-slide"
      classList={{ off: props.disabled, held: held() !== null }}
      role="slider"
      tabindex="0"
      aria-valuemin="0"
      aria-valuemax="100"
      aria-valuenow={Math.round(shown() * 100)}
      data-tip={props.tip ?? 'Of the margin available, times the leverage: drag, click, or the mouse wheel (Shift 5%)'}
      // Inside a label, a click would go on to its text box.
      onClick={(e) => e.preventDefault()}
      onPointerDown={(e) => {
        if (props.disabled || e.button !== 0) return;
        // Not a text selection, nor the panel's own drag: the slider has the pointer until it is let go.
        e.preventDefault();
        e.stopPropagation();
        track.focus();
        track.setPointerCapture(e.pointerId);
        follow(e);
      }}
      onPointerMove={(e) => track.hasPointerCapture(e.pointerId) && follow(e)}
      onPointerUp={() => setHeld(null)}
      onPointerCancel={() => setHeld(null)}
      onLostPointerCapture={() => setHeld(null)}
      onWheel={(e) => {
        if (props.disabled) return;
        e.preventDefault();
        // One notch, one percent (Shift five), whatever the mouse sends for it: a notch's 100 or 120 pixels,
        // three lines, or a smooth scroll's run of small movements, which add up. A pause starts afresh.
        const d = (e.deltaY || e.deltaX) * (e.deltaMode === 1 ? 33 : e.deltaMode === 2 ? 100 : 1);
        if (!d) return;
        if (e.timeStamp - wheelAt > 200 || Math.sign(d) !== wheelDir) (wheel = 0), (wheelDir = Math.sign(d));
        wheelAt = e.timeStamp;
        wheel += Math.abs(d);
        // The first step comes at half a notch, each next one a whole notch later, and never two at once.
        if (wheel < 50) return;
        step(wheelDir < 0 ? 1 : -1, e.shiftKey);
        wheel = Math.min(wheel, 100) - 100;
      }}
      onKeyDown={(e) => {
        const by = e.key === 'ArrowRight' || e.key === 'ArrowUp' ? 1 : e.key === 'ArrowLeft' || e.key === 'ArrowDown' ? -1 : 0;
        if (!by || props.disabled) return;
        e.preventDefault();
        step(by, e.shiftKey);
      }}
    >
      <div class="om-slide-fill" style={{ width: at() }} />
      <For each={[0, 0.25, 0.5, 0.75, 1]}>{(m) => <i classList={{ on: shown() >= m - 1e-9 }} style={{ left: `${m * 100}%` }} />}</For>
      <b style={{ left: at() }}>
        <em class="num">{props.text ?? pct()}</em>
      </b>
    </div>
  );
}
