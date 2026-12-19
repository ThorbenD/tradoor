/**
 * Snow over the chart's owl (weather.ts), in showers: twice a minute, each at a
 * random moment of its half minute (the same for every owl), a cloud comes over it and snow falls on it for a few seconds, filling
 * the top of its wing and, layer by layer, its head (a line on the crown, a mound,
 * then a hood); then the cloud goes. The snow stays on it between showers, so a
 * second shower finishes the hood. A wingbeat on the perch shakes some off (the
 * wing's, and a layer of the head's); taken off its perch, all of it falls off and
 * a shower breaks up, and the next comes once it has landed.
 * Only a shower moves anything: flakes, cloud and the filling snow step on one
 * clock for every owl, 15 times a second (snow falls under a pixel a step, so it
 * looks as smooth as at 60). Measured alone, a shower costs ~5% of one core, half
 * of CSS animations at the screen's rate; between showers nothing runs at all.
 */
import type { MakeWeather } from './weather';
import './snow.css';

/** Each flake: across the box (%), where it lands (% of the box's height: on the owl, or past it), how long a fall takes (s). */
const FLAKES: [left: number, land: number, fall: number][] = [
  [-10, 105, 3.6], [6, 15, 3.1], [14, 22, 3.9], [24, 27, 3.3], [33, 29, 4.2], [43, 32, 3],
  [52, 35, 3.7], [62, 33, 3.2], [71, 33, 4], [80, 35, 3.4], [92, 32, 3.8], [108, 105, 3.2],
];
/** The cloud's bottom, where the flakes start (% of the box, above it). */
const CLOUD_FOOT = -48;
/** How long a shower snows (ms). */
const SHOWER_MS = 8_000;
/** Each half minute of the clock has one shower, starting at a random moment in it: two a minute,
 * never in step, and at least REST_MS of clear sky between one and the next. */
const [SLOT_MS, REST_MS] = [30_000, 4_000];
/** The first shower, and the one after landing, start no sooner than this (ms). */
const SOON_MS = 3_000;
/** When the shower of half minute `k` (counted on the wall clock) starts: drawn from `k` alone, so
 * every owl on the page, and in every tab, has the same showers, and two charts snow at once. */
const showerAt = (k: number) => {
  const r = Math.sin(k * 12.9898) * 43_758.5453;
  return k * SLOT_MS + (r - Math.floor(r)) * (SLOT_MS - SHOWER_MS - REST_MS);
};
/** Snowing time (ms) it takes to cover the wing, and to put the whole hood on the head: a shower and a bit. */
const [WING_MS, HEAD_MS] = [5_000, 11_000];
/** What a wingbeat on the perch takes off the head's snow: a layer. */
const SHAKEN = 1 / 3;
/** How long the cloud takes to come and to go (ms). */
const [COME_MS, GO_MS] = [1_200, 1_500];
const NS = 'http://www.w3.org/2000/svg';
/** The cloud drifts this far (px) and back, over this long (ms). */
const [DRIFT_PX, DRIFT_MS] = [3, 14_000];
const between = (lo: number, hi: number) => lo + Math.random() * (hi - lo);

/** One clock for every scene, so two owls' steps fall in one frame; it runs only while one is snowing. */
const TICK_MS = 1000 / 15;
const ticks = new Set<(now: number) => void>();
let clock: ReturnType<typeof setInterval> | undefined;
const join = (tick: (now: number) => void) => {
  ticks.add(tick);
  clock ??= setInterval(() => {
    if (document.hidden) return;
    const now = performance.now();
    ticks.forEach((t) => t(now));
  }, TICK_MS);
  return () => {
    ticks.delete(tick);
    if (ticks.size === 0) clearInterval(clock), (clock = undefined);
  };
};

// Drawn in the logo's own frame (mark.svg at 340 wide), in the order they pile up: along the top
// of its wing, thin then thick; on its head, a line on the crown, a mound with the right ear dusted,
// then a hood over the crown and down the ear.
const WING = [
  'M18 9C26 14 34 22 42 30L62 40L82 48L102 55L122 59L142 64L162 69L178 74L190 84L162 78L142 73L122 69L102 65L82 58L62 50L42 39L26 22Z',
  'M16 4C27 10 35 17 43 25L63 35L83 43L103 50L123 54L143 59L163 64L180 70L191 86L162 79L142 74L122 70L102 66L82 59L62 51L42 40L25 22Z',
];
const HEAD = [
  'M194 86C206 74 220 70 234 70C250 70 264 74 278 84C262 79 210 79 194 86Z',
  'M191 87C198 70 214 63 234 63C254 63 270 70 280 85C262 84 210 84 191 87ZM278 86L300 71L320 55L334 43L330 50L314 64L294 79L281 89Z',
  'M188 89C189 75 198 65 211 62C215 54 228 51 237 55C246 50 259 54 264 61C276 65 281 75 282 86L300 72L320 55L335 42L333 53L316 68L298 82L282 94C268 99 252 96 241 100C230 103 212 100 190 93Z',
];
const CLOUD = 'M11 21A7 7 0 0 1 10 7.4A10.5 10.5 0 0 1 29 4.5A9 9 0 0 1 44 7.6A7 7 0 0 1 50 21Z';
/** Bits of snow that fly off, at most, and where they lie, in the logo's frame (%): along the head's crown, along the top of the wing. */
const BITS = 18;
const HEAD_LINE = { x: [58, 84], y: (_x: number) => 26 };
const WING_LINE = { x: [6, 52], y: (x: number) => 6 + (x - 6) * 0.45 };

const svg = (view: string, d: string) => {
  const s = document.createElementNS(NS, 'svg');
  s.setAttribute('viewBox', view);
  s.setAttribute('aria-hidden', 'true');
  const p = document.createElementNS(NS, 'path');
  p.setAttribute('d', d);
  s.append(p);
  return s;
};
const el = (cls: string, ...kids: Node[]) => {
  const e = document.createElement('span');
  e.className = cls;
  e.append(...kids);
  return e;
};

export const make: MakeWeather = (box) => {
  /** Off its perch, or its chart paused: no shower. */
  let [away, paused] = [false, false];
  let showering = false;
  let next: ReturnType<typeof setTimeout> | undefined;
  let ends: ReturnType<typeof setTimeout> | undefined;
  /** On the clock while snow falls. */
  let leave: (() => void) | undefined;
  const ticking = (on: boolean) => {
    if (on && !leave) leave = join(step);
    else if (!on && leave) leave(), (leave = undefined);
  };

  const cloud = el('wx-cloud', svg('0 0 60 22', CLOUD));
  const falling = FLAKES.map(([left, land, fall], i) => {
    const f = el('wx-f');
    f.style.left = `${left}%`;
    f.style.top = `${CLOUD_FOOT}%`;
    f.style.height = `${land - CLOUD_FOOT}%`;
    // Each at its own point of its fall, every other one swaying the other way.
    return { f, ms: fall * 1000, at: ((i * 0.37) % 1) * fall * 1000, sway: i % 2 ? -1.5 : 1.5 };
  });
  const flakes = el('wx-flakes', ...falling.map((x) => x.f));
  const wing = WING.map((d) => el('wx-lie', svg('0 0 340 267', d)));
  const head = HEAD.map((d) => el('wx-lie', svg('0 0 340 267', d)));
  const crumbs = Array.from({ length: BITS }, () => el('wx-crumb'));
  // Beside the owl's flying part, not on it: taken off its perch, the owl is hidden and the bits still fall.
  const bits = el('wx-on wx-bits', ...crumbs);
  const on = el('wx-on', ...wing, ...head);
  const root = el('wx snow dry', cloud, flakes);
  box.append(root, bits);
  // On the owl's flying part, so it rises with a wingbeat and hides with the owl when it is away.
  (box.querySelector('.fly') ?? root).append(on);

  /** A heap: its layers, each shown once enough snow lies there, from the middle of its share on, so a knocked-off one takes a while to come back. It grows only while it snows. */
  const heap = (layers: HTMLElement[], ms: number) => {
    let [from, since, piling] = [0, 0, false];
    const shown = layers.map(() => '');
    /** How much lies there, 0 to 1. */
    const get = (now = performance.now()) => Math.min(1, from + (piling ? (now - since) / ms : 0));
    const show = (now: number) => {
      const v = get(now);
      layers.forEach((e, i) => {
        const o = Math.min(1, Math.max(0, (v - (i + 0.5) / layers.length) / 0.08)).toFixed(2);
        if (o !== shown[i]) e.style.opacity = shown[i] = o;
      });
    };
    return {
      get,
      show,
      set: (v: number, p: boolean) => {
        [from, since, piling] = [v, performance.now(), p];
        show(since);
      },
    };
  };
  const heaps = [heap(wing, WING_MS), heap(head, HEAD_MS)] as const;
  const [wingHeap, headHeap] = heaps;
  /** Snow goes on piling up, or stops where it is. */
  const piling = (p: boolean) => heaps.forEach((h) => h.set(h.get(), p));

  /** A step: each flake down its column (a % of the column's own height), fading in under the cloud and out as it lands. */
  function step(now: number) {
    for (const x of falling) {
      const t = ((now + x.at) % x.ms) / x.ms;
      x.f.style.transform = `translate(${(Math.sin(t * Math.PI) * x.sway).toFixed(2)}px, ${(t * 100).toFixed(2)}%)`;
      x.f.style.opacity = (t < 0.12 ? t / 0.12 : t > 0.9 ? (1 - t) / 0.1 : 1).toFixed(2);
    }
    heaps.forEach((h) => h.show(now));
    cloud.style.transform = `translateX(${((DRIFT_PX * (1 - Math.cos((now / DRIFT_MS) * 2 * Math.PI))) / 2).toFixed(2)}px)`;
  }

  /** Bits fly off, as many as fell from the head and the wing; `hard`, as when it is grabbed: more of
   * them, flung wider, falling further. One animation each, on the compositor, gone in a second or so. */
  const burst = (headLost: number, wingLost: number, hard: boolean) => {
    const per = hard ? 10 : 4;
    const lines = [
      ...Array<typeof HEAD_LINE>(Math.round(headLost * per)).fill(HEAD_LINE),
      ...Array<typeof WING_LINE>(Math.round(wingLost * per * 0.7)).fill(WING_LINE),
    ].slice(0, BITS);
    lines.forEach((line, i) => {
      const c = crumbs[i]!;
      const x = between(line.x[0]!, line.x[1]!);
      c.style.left = `${x}%`;
      c.style.top = `${line.y(x)}%`;
      c.style.width = c.style.height = Math.random() < (hard ? 0.5 : 0.2) ? '3px' : '2px';
      const side = Math.random() < 0.5 ? -1 : 1;
      const dx = side * (hard ? between(4, 26) : between(3, 12));
      const up = hard ? between(2, 9) : between(2, 5);
      const fall = hard ? between(30, 60) : between(12, 22);
      c.animate(
        [
          { transform: 'translate(0, 0)', opacity: 1, easing: 'ease-out' },
          { transform: `translate(${dx * 0.35}px, ${-up}px)`, opacity: 1, offset: 0.25, easing: 'ease-in' },
          { transform: `translate(${dx}px, ${fall}px)`, opacity: 0 },
        ],
        { duration: hard ? between(900, 1400) : between(550, 800) },
      );
    });
  };

  // One fade an element at a time, held where it ends, so none pile up.
  const fades = new Map<HTMLElement, Animation>();
  const fade = (e: HTMLElement, show: boolean, ms: number) => {
    fades.get(e)?.cancel();
    const a = e.animate(
      show ? [{ opacity: 0, transform: 'translateY(-4px)' }, { opacity: 1 }] : [{ opacity: 1 }, { opacity: 0, transform: 'translateY(-6px)' }],
      { duration: ms, easing: 'ease-out', fill: 'forwards' },
    );
    fades.set(e, a);
    return a;
  };

  /** The half minute whose shower came last. */
  let done = -1;
  /** The next shower still to come, not sooner than SOON_MS when `fresh` (just shown, just landed). */
  const later = (fresh = false) => {
    clearTimeout(next);
    const now = Date.now();
    let k = Math.max(done + 1, Math.floor(now / SLOT_MS));
    while (showerAt(k) < now + (fresh ? SOON_MS : 0)) k++;
    next = setTimeout(() => ((done = k), shower()), showerAt(k) - now);
  };
  /** A cloud comes, it snows a while, the cloud goes. */
  function shower() {
    if (away || paused || document.hidden) return later();
    showering = true;
    root.classList.remove('dry');
    step(performance.now());
    ticking(true);
    fade(cloud, true, COME_MS);
    fade(flakes, true, COME_MS);
    piling(true);
    ends = setTimeout(() => stop(GO_MS), SHOWER_MS);
  }
  /** The shower over: snow stops piling, cloud and flakes go, the clock stops once they are gone. */
  const stop = (ms: number) => {
    clearTimeout(ends);
    if (!showering) return;
    showering = false;
    piling(false);
    fade(cloud, false, ms);
    fade(flakes, false, ms).onfinish = () => {
      if (showering) return;
      root.classList.add('dry');
      ticking(false);
    };
    if (!away && !paused) later();
  };

  later(true);
  return {
    /** A wingbeat: the wing's snow all off, the head's a layer less. */
    shake() {
      const [h, w] = [headHeap.get(), wingHeap.get()];
      const left = Math.max(0, h - SHAKEN);
      headHeap.set(left, showering);
      wingHeap.set(0, showering);
      burst(h - left, w, false);
    },
    scatter() {
      if (away) return;
      away = true;
      clearTimeout(next);
      const [h, w] = [headHeap.get(), wingHeap.get()];
      stop(400);
      heaps.forEach((x) => x.set(0, false));
      burst(h, w, true);
    },
    settle() {
      away = false;
      if (!paused) later(true);
    },
    pause(p) {
      paused = p;
      root.classList.toggle('paused', p);
      on.classList.toggle('paused', p);
      if (p) {
        clearTimeout(next);
        stop(0);
      } else if (!away && !showering) later(true);
    },
    dispose() {
      clearTimeout(next);
      clearTimeout(ends);
      ticking(false);
      root.remove();
      bits.remove();
      on.remove();
    },
  };
};
