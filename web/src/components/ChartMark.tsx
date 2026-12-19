/**
 * The tradoor owl over a live chart, bottom left of its price pane, where the
 * engine leaves it to the page (`set_page_mark`). It perches as the logo
 * (mark.svg), and now and then, 10 to 60 seconds apart at random, takes off: the flight sprite takes its
 * place for three wingbeats through the four frames of public/owl-fly.svg (one
 * picture, its frames side by side, set on the logo's face), a lift and a glide
 * back down, and the logo again, with nothing running between. A click opens the
 * partners' rewards; dragged, it flies with the pointer, and can be thrown
 * (owl-flight). Weather may sit on it (weather/: snow for now), told of its
 * wingbeats and flights. A picture of the chart gets the owl stamped in the same
 * corner (lib/capture-title).
 */
import { createEffect, createSignal, on, onCleanup, onMount } from 'solid-js';
import { setOverlay } from '../app/ui';
import { tl } from '../lib/i18n';
import { takeOff } from './owl-flight';
import { bringWeather, type Weather, weatherNow } from './weather/weather';

/** How long it perches between flights: somewhere in this span, drawn afresh each time. */
const [SOONEST_MS, LATEST_MS] = [10_000, 60_000];
const PLAY_MS = 1_500;
/** Pulled this far (px), it is a drag and not a click. */
const DRAG_PX = 5;
/** The frame it lands on, wings level, before the logo is back. */
const REST = 1;
/** Up, level, down, level: three beats from the perch and back to it. */
const BEATS = [2, 3, 0, 1, 2, 3, 0, 1, 2, 3, 0, 1];
const at = (frame: number) => `${(frame * 100) / 3}% 0`;
/** Every mark on the page plays at once, from one clock. */
const marks = new Set<() => void>();
let clock: ReturnType<typeof setTimeout> | undefined;
/** The next flight for every mark, at a time drawn anew after each. */
const next = () => {
  clock = setTimeout(() => {
    marks.forEach((p) => p());
    next();
  }, SOONEST_MS + Math.random() * (LATEST_MS - SOONEST_MS));
};
/** Once the page is idle: here rather than app/ui's, whose export would weigh on the start-up chunk. */
const idle = (run: () => void) => ('requestIdleCallback' in self ? requestIdleCallback(run, { timeout: 2000 }) : setTimeout(run, 50));
const still = () => matchMedia('(prefers-reduced-motion: reduce)').matches;

export function ChartMark(props: { x: number; y: number; paused: boolean }) {
  let fly: HTMLSpanElement | undefined;
  let owl: HTMLSpanElement | undefined;
  let perch: HTMLImageElement | undefined;
  let button: HTMLButtonElement | undefined;
  /** Off its perch: held, flying or away. */
  const [out, setOut] = createSignal(false);
  let end: (() => void) | undefined;
  let dragged = false;
  let letGo = () => {};
  /** The weather around it, once its chunk is in. */
  let sky: Weather | undefined;
  const press = (e: PointerEvent) => {
    e.stopPropagation();
    letGo();
    dragged = false;
    if (e.button !== 0 || out() || still()) return;
    const move = (m: PointerEvent) => {
      if (m.pointerId !== e.pointerId || Math.hypot(m.clientX - e.clientX, m.clientY - e.clientY) < DRAG_PX || !button) return;
      letGo();
      dragged = true;
      rest();
      sky?.scatter();
      end = takeOff(button, m, () => {
        end = undefined;
        setOut(false);
        sky?.settle();
      });
      setOut(true);
    };
    letGo = () => {
      removeEventListener('pointermove', move);
      removeEventListener('pointerup', letGo);
      removeEventListener('pointercancel', letGo);
    };
    addEventListener('pointermove', move);
    addEventListener('pointerup', letGo);
    addEventListener('pointercancel', letGo);
  };
  /** The logo or the sprite, set at once on both: two opacity animations start on their own, and
   * where the logo's had begun and the sprite's not yet, the owl was gone for a wingbeat. */
  let landing: ReturnType<typeof setTimeout> | undefined;
  const flying = (on: boolean) => {
    if (perch) perch.style.opacity = on ? '0' : '';
    if (owl) owl.style.opacity = on ? '1' : '';
  };
  /** Back on its perch as the logo, nothing playing. */
  const rest = () => {
    clearTimeout(landing);
    for (const el of [fly, owl, perch]) for (const a of el?.getAnimations() ?? []) a.cancel();
    flying(false);
  };
  const play = () => {
    if (out() || props.paused || document.hidden || still() || !fly || !owl || !perch) return;
    rest();
    sky?.shake();
    const beating = PLAY_MS * 0.8;
    // The sprite in the logo's place for the wingbeats, the logo back once it has landed.
    flying(true);
    landing = setTimeout(() => flying(false), beating);
    // The wings: four frames a beat, held each for an equal step.
    owl.animate(
      BEATS.map((f, i) => ({ backgroundPosition: at(f), offset: i / BEATS.length, easing: 'step-end' })).concat({ backgroundPosition: at(REST), offset: 1, easing: 'step-end' }),
      { duration: beating },
    );
    // Up off the perch and a little forward while it beats, then a glide back down.
    fly.animate(
      [
        { transform: 'translate(0, 0)', offset: 0 },
        { transform: 'translate(3px, -7px)', offset: 0.45 },
        { transform: 'translate(2px, -6px)', offset: 0.7 },
        { transform: 'translate(0, 0)', offset: 1 },
      ],
      { duration: PLAY_MS, easing: 'ease-in-out' },
    );
  };
  createEffect(on(() => props.paused, (p) => sky?.pause(p)));
  onMount(() => {
    marks.add(play);
    if (clock === undefined) next();
    let gone = false;
    const kind = still() ? undefined : weatherNow();
    if (kind) {
      idle(() =>
        bringWeather(kind).then((make) => {
          if (gone || !button) return;
          sky = make(button);
          sky.pause(props.paused);
          if (out()) sky.scatter();
        }, () => {}),
      );
    }
    onCleanup(() => {
      gone = true;
      clearTimeout(landing);
      sky?.dispose();
      letGo();
      end?.();
      marks.delete(play);
      if (marks.size === 0) {
        clearTimeout(clock);
        clock = undefined;
      }
    });
  });
  return (
    <button
      ref={button}
      class="chart-mark"
      classList={{ out: out() }}
      style={{ left: `${props.x}px`, top: `${props.y}px` }}
      aria-label={tl('Support tradoor')}
      data-tip="Support tradoor"
      onPointerDown={press}
      onClick={(e) => {
        // The click a drag ends in is not one; a key's always is (detail 0).
        if (!dragged || e.detail === 0) setOverlay({ kind: 'referrals' });
      }}
    >
      <span ref={fly} class="fly">
        <img ref={perch} class="perch" src="/mark.svg" alt="" draggable={false} />
        <span ref={owl} class="owl" style={{ 'background-position': at(REST) }} />
      </span>
    </button>
  );
}
