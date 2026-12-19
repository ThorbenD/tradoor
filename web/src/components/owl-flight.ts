/**
 * The chart's owl let off its perch (components/ChartMark): it hangs on the
 * pointer with its wings beating, flies home in a curve when let go, and thrown
 * it flies off the screen, to come back in from the far side. It looks the way
 * it flies, left or right, and lands as the logo looks, to the right. It flies
 * over the whole page, so in an element of its own on the body, and one frame
 * loop runs only while it is out and on the screen.
 */

/** Wings down, half up, up, level: one beat through the sprite's frames. */
const BEAT = [2, 3, 0, 1];
const GLIDE = 1;
/** Let go faster than this (px/s), it is thrown. */
const THROWN = 900;
/** A throw's speed on the way out, whatever the hand did. */
const [OUT_MIN, OUT_MAX] = [800, 2200];
/** The hand's speed is taken over its last moves, this long (ms). */
const HAND_MS = 100;
/** How long it stays away. */
const [AWAY_MIN_MS, AWAY_MAX_MS] = [3_000, 5_000];
/** How often (ms) the perch's place is read again on the way home: a chart can move under it. */
const PERCH_MS = 250;
const clamp = (v: number, lo: number, hi: number) => Math.min(Math.max(v, lo), hi);

/** Off the perch at `home`, held by the pointer of `e`; `landed` once it is back. What it returns ends it at once. */
export function takeOff(home: HTMLElement, e: PointerEvent, landed: () => void): () => void {
  // Where the perch is: read again at most every PERCH_MS, as a read can make the page lay itself out.
  let seen = home.getBoundingClientRect();
  let seenAt = performance.now();
  const perch = (now = performance.now()) => {
    if (now - seenAt > PERCH_MS) [seen, seenAt] = [home.getBoundingClientRect(), now];
    return seen;
  };
  const start = seen;
  const size = start.width;
  const air = document.createElement('div');
  air.className = 'mark-air';
  air.style.width = air.style.height = `${size}px`;
  // A frame each, shown in turn: a wingbeat changes no picture, so nothing is painted again in flight.
  const wings = BEAT.map((f) => {
    const w = document.createElement('span');
    w.className = 'owl';
    w.style.backgroundPosition = `${(f * 100) / 3}% 0`;
    w.style.opacity = '0';
    return w;
  });
  air.append(...wings);
  document.body.append(air);

  // Its middle, its speed (px/s), and how it is turned: 1 looks right, -1 left, between the two it is turning.
  let [x, y] = [start.left + size / 2, start.top + size / 2];
  let [vx, vy] = [0, 0];
  let [face, facing, tilt] = [1, 1, 0];
  let [beat, shown] = [0, -1];
  let mode: 'held' | 'home' | 'out' = 'held';
  let pointer = { id: e.pointerId, x: e.clientX, y: e.clientY };
  let hand: { t: number; x: number; y: number }[] = [];
  // The curve home: where it began, at what speed, how long it takes and how far along it is (s).
  let curve = { x, y, vx, vy, t: 0, took: 1 };
  let raf = 0;
  let last = 0;
  let away: ReturnType<typeof setTimeout> | undefined;

  const goHome = (least = 0.7) => {
    const p = perch();
    const far = Math.hypot(p.left + size / 2 - x, p.top + size / 2 - y);
    const fast = Math.min(1, 700 / Math.max(1, Math.hypot(vx, vy)));
    curve = { x, y, vx: vx * fast, vy: vy * fast, t: 0, took: clamp(far / 420, least, 3.2) };
    mode = 'home';
  };

  /** Back in from the side across from where it left; thrown up or down, from the top. */
  const comeBack = () => {
    const sideways = Math.abs(vx) > Math.abs(vy) * 0.5;
    const dir = sideways ? Math.sign(vx) : Math.random() < 0.5 ? -1 : 1;
    x = sideways ? (dir > 0 ? -size : innerWidth + size) : innerWidth * (0.2 + Math.random() * 0.6);
    y = sideways ? innerHeight * (0.12 + Math.random() * 0.2) : -size;
    [vx, vy] = sideways ? [dir * 700, 40] : [dir * 400, 300];
    face = facing = dir;
    // Its perch can be right by that side: long enough to swing out over the charts first.
    goHome(2.4);
    run();
  };

  const frame = (now: number) => {
    const dt = clamp((now - last) / 1000, 0.001, 0.05);
    last = now;
    let rate = 11;
    let sway = 0;
    if (mode === 'held') {
      // Right on the hand: anything softer reads as lag.
      const [dx, dy] = [pointer.x - x, pointer.y - y];
      [x, y, vx, vy] = [pointer.x, pointer.y, dx / dt, dy / dt];
      rate += Math.min(8, Math.hypot(vx, vy) / 120);
      sway = Math.sin(now / 160) * 2;
    } else if (mode === 'out') {
      [x, y] = [x + vx * dt, y + vy * dt];
      rate = 19;
      const gone = size * 1.5;
      if (x < -gone || y < -gone || x > innerWidth + gone || y > innerHeight + gone) {
        air.style.visibility = 'hidden';
        raf = 0;
        away = setTimeout(comeBack, AWAY_MIN_MS + Math.random() * (AWAY_MAX_MS - AWAY_MIN_MS));
        return;
      }
    } else {
      const p = perch(now);
      curve.t += dt;
      const t = curve.t / curve.took;
      // Landed, or its chart is out of sight.
      if (t >= 1 || p.width === 0) return end();
      // From where it was let go, at the speed it had, down onto the perch from above; read each frame, as a chart can move.
      const [tx, ty] = [p.left + size / 2, p.top + size / 2];
      const [a, b, c, d] = [2 * t ** 3 - 3 * t ** 2 + 1, t ** 3 - 2 * t ** 2 + t, -2 * t ** 3 + 3 * t ** 2, t ** 3 - t ** 2];
      const nx = a * curve.x + b * curve.vx * curve.took + c * tx;
      const ny = a * curve.y + b * curve.vy * curve.took + c * ty + d * 110 * curve.took;
      [x, y, vx, vy] = [nx, ny, (nx - x) / dt, (ny - y) / dt];
      sway = Math.sin(now / 180) * 4 * Math.min(1, (1 - t) * 4) * Math.min(1, t * 6);
      // Beating, then wings out on the way down, then a few quick beats to land.
      rate = t > 0.8 ? 15 : t > 0.45 && vy > 70 ? 0 : 11;
    }

    // It looks where it goes, and to the right again as it comes down on the perch.
    if (mode === 'home' && curve.took - curve.t < 0.3) facing = 1;
    else if (Math.abs(vx) > 60) facing = Math.sign(vx);
    face += clamp(facing - face, -dt * 12, dt * 12);
    const lean = mode === 'home' && curve.took - curve.t < 0.3 ? 0 : clamp(Math.atan2(vy, Math.abs(vx) + 250) * 35, -28, 28);
    tilt += (lean - tilt) * (1 - Math.exp(-dt * 10));
    beat += dt * rate;
    // The glide frame is level wings, BEAT's last.
    const f = rate === 0 ? BEAT.indexOf(GLIDE) : Math.floor(beat) % 4;
    if (f !== shown) {
      if (shown >= 0) wings[shown]!.style.opacity = '0';
      wings[(shown = f)]!.style.opacity = '1';
    }
    draw(sway);
    raf = requestAnimationFrame(frame);
  };
  const draw = (sway: number) => {
    air.style.transform = `translate(${x - size / 2}px, ${y - size / 2 + sway}px) scaleX(${face}) rotate(${tilt}deg)`;
  };
  const run = () => {
    air.style.visibility = '';
    if (raf) return;
    last = performance.now();
    draw(0);
    raf = requestAnimationFrame(frame);
  };

  const move = (ev: PointerEvent) => {
    if (ev.pointerId !== pointer.id) return;
    pointer = { id: ev.pointerId, x: ev.clientX, y: ev.clientY };
    hand = hand.filter((h) => ev.timeStamp - h.t < HAND_MS).concat({ t: ev.timeStamp, x: ev.clientX, y: ev.clientY });
  };
  const release = (ev: PointerEvent) => {
    if (ev.pointerId !== pointer.id) return;
    letGo();
    // From the moves and not the frames, so a page that stutters does not swallow a throw.
    const from = hand.find((h) => ev.timeStamp - h.t < HAND_MS);
    const s = from ? Math.max(0.016, (ev.timeStamp - from.t) / 1000) : 1;
    [vx, vy] = from ? [(pointer.x - from.x) / s, (pointer.y - from.y) / s] : [0, 0];
    const speed = Math.hypot(vx, vy);
    if (ev.type === 'pointerup' && speed > THROWN) {
      const k = clamp(speed, OUT_MIN, OUT_MAX) / speed;
      [vx, vy] = [vx * k, vy * k];
      mode = 'out';
    } else goHome();
  };
  const letGo = () => {
    air.classList.remove('held');
    removeEventListener('pointermove', move);
    removeEventListener('pointerup', release);
    removeEventListener('pointercancel', release);
  };
  const hold = (ev: PointerEvent) => {
    pointer = { id: ev.pointerId, x: ev.clientX, y: ev.clientY };
    hand = [];
    mode = 'held';
    air.classList.add('held');
    addEventListener('pointermove', move);
    addEventListener('pointerup', release);
    addEventListener('pointercancel', release);
  };
  const end = () => {
    letGo();
    cancelAnimationFrame(raf);
    clearTimeout(away);
    air.remove();
    landed();
  };

  // Caught in the air.
  air.addEventListener('pointerdown', (ev) => {
    ev.preventDefault();
    ev.stopPropagation();
    if (ev.button === 0 && !air.classList.contains('held')) hold(ev);
  });
  hold(e);
  run();
  return end;
}
