/**
 * What each order kind on the ticket does, for someone who has never placed
 * one: a small drawn scene per kind that plays on a loop (SVG moved by the Web
 * Animations API, no video, no images), its three steps lit in time with it,
 * and a line each on what it is good for and what to watch. Opened from the
 * corner "?" of a kind's tab; ← → switch kinds, space pauses.
 */
import { createEffect, createSignal, For, on, onCleanup, onMount, Show, untrack, type JSX } from 'solid-js';
import { tl, tlf, tlx } from '../lib/i18n';
import './order-guide.css';

export type GuideKind = 'market' | 'limit' | 'stop' | 'chase' | 'twap' | 'scale' | 'swarm' | 'basket';

/** One loop of every scene, in ms. */
const D = 7000;

type F = [number, Keyframe];
type At = (frames: F[]) => (el: Element) => void;
type Pt = [number, number];

const clamp = (t: number) => Math.min(1, Math.max(0, t));
/** Seen from a (faded in), and gone again at b if given. */
const show = (a: number, b?: number): F[] => {
  const f: F[] = [[0, { opacity: 0 }], [clamp(a), { opacity: 0 }], [clamp(a + 0.03), { opacity: 1 }]];
  if (b !== undefined) f.push([clamp(b), { opacity: 1 }], [clamp(b + 0.03), { opacity: 0 }]);
  f.push([1, { opacity: b === undefined ? 1 : 0 }]);
  return f;
};
const tr = (x: number, y: number): Keyframe => ({ transform: `translate(${x}px,${y}px)` });
/** Moves through [t, x, y], still before the first and after the last. */
const move = (pts: [number, number, number][], ease = true): F[] => [[0, tr(pts[0]![1], pts[0]![2])], ...pts.map(([t, x, y]): F => [clamp(t), { ...tr(x, y), easing: ease ? 'ease-in-out' : 'linear' }]), [1, tr(pts.at(-1)![1], pts.at(-1)![2])]];
const scaleX = (t0: number, t1: number, from: number, to: number): F[] => [[0, { transform: `scaleX(${from})` }], [t0, { transform: `scaleX(${from})` }], [t1, { transform: `scaleX(${to})` }], [1, { transform: `scaleX(${to})` }]];
const pop = (t: number): F[] => [[0, { transform: 'scale(0)' }], [t, { transform: 'scale(0)' }], [clamp(t + 0.03), { transform: 'scale(1.4)' }], [clamp(t + 0.06), { transform: 'scale(1)' }], [1, { transform: 'scale(1)' }]];

/** A price line drawn from t0 to t1 at an even speed, with its dot at the tip; at(x) is when the tip passes x. */
function line(pts: Pt[], t0: number, t1: number) {
  const cum = [0];
  for (let i = 1; i < pts.length; i++) cum.push(cum[i - 1]! + Math.hypot(pts[i]![0] - pts[i - 1]![0], pts[i]![1] - pts[i - 1]![1]));
  const len = cum.at(-1)!;
  const tOf = (l: number) => t0 + (l / len) * (t1 - t0);
  const at = (x: number) => {
    for (let i = 1; i < pts.length; i++) {
      const [ax] = pts[i - 1]!, [bx] = pts[i]!;
      if (x <= bx) return tOf(cum[i - 1]! + ((x - ax) / (bx - ax || 1)) * (cum[i]! - cum[i - 1]!));
    }
    return t1;
  };
  /** Where the line first reaches height y, if it does. */
  const cross = (y: number) => {
    for (let i = 1; i < pts.length; i++) {
      const [ax, ay] = pts[i - 1]!, [bx, by] = pts[i]!;
      if ((ay - y) * (by - y) <= 0 && ay !== by) return ax + ((y - ay) / (by - ay)) * (bx - ax);
    }
    return null;
  };
  const Draw = (p: { at: At }) => (
    <g>
      <polyline class="og-price" points={pts.map((q) => q.join(',')).join(' ')} style={{ 'stroke-dasharray': `${len} ${len}` }} ref={p.at([[0, { strokeDashoffset: len }], [t0, { strokeDashoffset: len }], [t1, { strokeDashoffset: 0 }], [1, { strokeDashoffset: 0 }]])} />
      <circle class="og-dot" r="3.5" ref={p.at(move(pts.map((q, i): [number, number, number] => [tOf(cum[i]!), q[0], q[1]]), false))} />
    </g>
  );
  return { at, cross, Draw };
}

const Hline = (p: { y: number; cls: string; x0?: number; x1?: number; ref?: (el: Element) => void }) => <line class={p.cls} x1={p.x0 ?? 20} x2={p.x1 ?? 340} y1={p.y} y2={p.y} ref={p.ref} />;
const T = (p: { x: number; y: number; cls?: string; end?: boolean; mid?: boolean; ref?: (el: Element) => void; children: JSX.Element }) => (
  <text x={p.x} y={p.y} class={p.cls ?? 'og-t'} text-anchor={p.end ? 'end' : p.mid ? 'middle' : 'start'} ref={p.ref}>
    {p.children}
  </text>
);
/** A filled order: a ring that pops at (x, y). */
const Fill = (p: { at: At; x: number; y: number; t: number; cls?: string }) => (
  <g transform={`translate(${p.x} ${p.y})`}>
    <circle class={`og-ring ${p.cls ?? 'bull'}`} r="6" ref={p.at(pop(p.t))} />
  </g>
);

/** Book rows: price, height, size; a bar per row, asks red, bids green. */
function Book(p: { at: At; rows: { px: string; y: number; n: number; ask: boolean; take?: [number, number, number] }[]; x?: number }) {
  const x = p.x ?? 250;
  return (
    <For each={p.rows}>
      {(r) => (
        <>
          <T x={x - 8} y={r.y + 3.5} end cls="og-t num">{r.px}</T>
          <rect class={`og-bar ${r.ask ? 'bear' : 'bull'}`} x={x} y={r.y - 6} width={r.n * 24} height="12" ref={r.take ? p.at(scaleX(r.take[0], r.take[1], 1, r.take[2])) : undefined} />
        </>
      )}
    </For>
  );
}

const SCENES: Record<GuideKind, (at: At) => JSX.Element> = {
  market: (at) => (
    <>
      <T x={250} y={14} cls="og-t bear">{tl('sellers')}</T>
      <T x={250} y={160} cls="og-t bull">{tl('buyers')}</T>
      <Book at={at} rows={[{ px: '103', y: 28, n: 3, ask: true }, { px: '102', y: 46, n: 2, ask: true, take: [0.38, 0.46, 0.5] }, { px: '101', y: 64, n: 2, ask: true, take: [0.3, 0.38, 0] }, { px: '100', y: 100, n: 2, ask: false }, { px: '99', y: 118, n: 3, ask: false }, { px: '98', y: 136, n: 2, ask: false }]} />
      <g ref={at(show(0.05, 0.5))}>
        <g ref={at(move([[0.1, 0, 0], [0.3, 128, 0]]))}>
          <rect class="og-chip bull" x="30" y="55" width="64" height="18" rx="2" />
          <T x={62} y={67.5} mid cls="og-t on">{tl('BUY 3')}</T>
        </g>
      </g>
      <T x={30} y={100} cls="og-t num" ref={at(show(0.33))}>2 × 101</T>
      <T x={30} y={116} cls="og-t num" ref={at(show(0.42))}>1 × 102</T>
      <T x={30} y={140} cls="og-t bull b" ref={at(show(0.5))}>{tl('Bought 3 · avg 101.33')}</T>
      <T x={30} y={156} ref={at(show(0.55))}>{tl('done in a blink')}</T>
    </>
  ),
  limit: (at) => {
    const l = line([[20, 60], [50, 75], [80, 62], [110, 90], [140, 80], [170, 105], [200, 95], [230, 112], [255, 120], [280, 104], [310, 88], [340, 78]], 0.14, 0.86);
    const x = l.cross(120)!;
    return (
      <>
        <g ref={at(show(0.04))}>
          <Hline y={120} cls="og-order bull" />
          <T x={24} y={114} cls="og-t bull">{tl('your buy at 95')}</T>
        </g>
        <T x={24} y={48} cls="og-t num">{tl('now 100')}</T>
        <l.Draw at={at} />
        <T x={120} y={140} ref={at(show(0.16, l.at(x) - 0.02))}>{tl('waiting on the book…')}</T>
        <Fill at={at} x={x} y={120} t={l.at(x)} />
        <T x={x} y={140} mid cls="og-t bull b" ref={at(show(l.at(x) + 0.02))}>{tl('filled at 95')}</T>
      </>
    );
  },
  stop: (at) => {
    const l = line([[20, 72], [60, 62], [100, 74], [140, 66], [180, 86], [215, 98], [245, 126], [275, 140], [310, 152], [340, 148]], 0.1, 0.86);
    const x = l.cross(120)!;
    const t = l.at(x);
    return (
      <>
        <Hline y={72} cls="og-order dim" />
        <T x={338} y={66} end>{tl('you bought at 100')}</T>
        <Hline y={120} cls="og-order bear" />
        <T x={338} y={114} end cls="og-t bear">{tl('stop at 94')}</T>
        <l.Draw at={at} />
        <T x={30} y={140} ref={at(show(0.06, t - 0.02))}>{tl('z z z… sleeping, nothing on the book')}</T>
        <Fill at={at} x={x} y={120} t={t} cls="bear" />
        <T x={30} y={140} cls="og-t bear b" ref={at(show(t + 0.01))}>{tl('triggered → sold at market')}</T>
        <T x={30} y={156} ref={at(show(t + 0.12))}>{tl('it kept falling; you were already out')}</T>
      </>
    );
  },
  chase: (at) => {
    const l = line([[20, 112], [70, 104], [120, 96], [170, 88], [220, 80], [255, 80], [285, 86], [315, 82], [340, 78]], 0.08, 0.88);
    const step = (x: number, dy: number): [number, number, number][] => [[l.at(x) + 0.01, 0, dy + 8], [l.at(x) + 0.04, 0, dy]];
    const tf = l.at(285);
    return (
      <>
        <g ref={at(move([[0.08, 0, 0], ...step(70, -8), ...step(120, -16), ...step(170, -24), ...step(220, -32)]))}>
          <Hline y={118} cls="og-order bull" />
          <T x={338} y={130} end cls="og-t bull">{tl('your buy, following ↑')}</T>
        </g>
        <l.Draw at={at} />
        <Fill at={at} x={285} y={86} t={tf} />
        <T x={285} y={66} mid cls="og-t bull b" ref={at(show(tf + 0.02))}>{tl('filled, as a maker')}</T>
      </>
    );
  },
  twap: (at) => {
    const px = ['100.2', '99.8', '100.5', '100.1', '99.9'];
    return (
      <>
        <T x={180} y={16} mid ref={at(show(0.02, 0.15))}>{tl('$1,000 to buy')}</T>
        <For each={px}>
          {(p, i) => {
            const t = 0.15 + i() * 0.13;
            return (
              <>
                <g ref={at(move([[t, 0, 0], [t + 0.06, -40 + i() * 24, 76]]))}>
                  <rect class="og-chip bull" x={80 + i() * 40} y="24" width="39" height="18" rx="2" />
                  <T x={99.5 + i() * 40} y={36} mid cls="og-t on">$200</T>
                </g>
                <T x={59.5 + i() * 64} y={134} mid cls="og-t num" ref={at(show(t + 0.06))}>{p}</T>
              </>
            );
          }}
        </For>
        <line class="og-axis" x1="40" x2="336" y1="148" y2="148" />
        <rect class="og-progress" x="40" y="146.5" width="296" height="3" ref={at(scaleX(0.15, 0.82, 0, 1))} />
        <T x={40} y={162}>{tl('0 min')}</T>
        <T x={336} y={162} end>{tl('10 min')}</T>
        <T x={180} y={50} mid cls="og-t bull b" ref={at(show(0.82))}>{tl('your price ≈ 100.1, the average')}</T>
      </>
    );
  },
  scale: (at) => {
    const l = line([[60, 52], [105, 66], [135, 60], [165, 90], [195, 80], [225, 106], [247, 118], [266, 109], [282, 101]], 0.26, 0.88);
    // Five buys from 98 down to 94, a dollar size each; y is the price's height.
    const levels = [98, 97, 96, 95, 94].map((px, i) => ({ px, usd: 100 + i * 50, y: 70 + i * 15 }));
    const yOf = (px: number) => 70 + (98 - px) * 15;
    const hits = levels.flatMap((v) => {
      const x = l.cross(v.y);
      return x === null ? [] : [{ ...v, x, t: l.at(x) }];
    });
    // The average entry after each fill: dollars over coins.
    const avgs = hits.map((_, i) => {
      const done = hits.slice(0, i + 1);
      return done.reduce((s, h) => s + h.usd, 0) / done.reduce((s, h) => s + h.usd / h.px, 0);
    });
    const last = hits.at(-1)!.t;
    return (
      <>
        <For each={levels}>
          {(v, i) => (
            <g ref={at(show(0.04 + i() * 0.04))}>
              <Hline y={v.y} x0={60} x1={292} cls="og-order bull" />
              <T x={54} y={v.y + 3} end cls="og-t num">{`${v.px} $${v.usd}`}</T>
            </g>
          )}
        </For>
        <For each={hits}>
          {(h) => (
            <>
              <Hline y={h.y} x0={60} x1={292} cls="og-filled" ref={at(show(h.t))} />
              <Fill at={at} x={h.x} y={h.y} t={h.t} />
            </>
          )}
        </For>
        <l.Draw at={at} />
        <g ref={at(show(hits[0]!.t))}>
          <g ref={at(move(hits.map((h, i): [number, number, number] => [h.t + 0.02, 0, yOf(avgs[i]!)])))}>
            <line class="og-order avg" x1="60" x2="292" y1="0" y2="0" />
            <For each={avgs}>
              {(v, i) => (
                <T x={296} y={3} cls="og-t avg b num" ref={at(show(hits[i()]!.t + 0.02, i() < avgs.length - 1 ? hits[i() + 1]!.t + 0.01 : undefined))}>
                  {tlf('avg {0}', v.toFixed(2))}
                </T>
              )}
            </For>
          </g>
        </g>
        <T x={60} y={150} cls="og-t avg b" ref={at(show(last + 0.04))}>{tlf('your average entry: {0}', avgs.at(-1)!.toFixed(2))}</T>
        <T x={60} y={164} ref={at(show(last + 0.06))}>{tl('4 of 5 filled; the last one not reached (yet)')}</T>
      </>
    );
  },
  swarm: (at) => {
    const w = [12, 8, 14, 9, 11, 7, 13, 6];
    let x = 32;
    const starts = w.map((v) => ((x += v + 1), x - v - 1));
    return (
      <>
        <T x={268} y={24} cls="og-t bear">{tl('sellers')}</T>
        <Book at={at} x={268} rows={[{ px: '101', y: 40, n: 2.5, ask: true, take: [0.38, 0.44, 0] }, { px: '102', y: 58, n: 2, ask: true, take: [0.42, 0.48, 0.4] }, { px: '103', y: 76, n: 1.5, ask: true }]} />
        <g ref={at(show(0.04, 0.2))}>
          <rect class="og-chip bull" x="30" y="70" width="88" height="20" rx="2" />
          <T x={74} y={83.5} mid cls="og-t on">{tl('BUY 10')}</T>
        </g>
        <For each={w}>
          {(v, i) => (
            <g ref={at(show(0.2, 0.5))}>
              <rect class="og-chip bull" x={starts[i()]} y="72" width={v} height="16" ref={at(move([[0.24, 0, 0], [0.36 + (i() % 3) * 0.02, 200 - starts[i()]!, 34 + i() * 9 - 72]]))} />
            </g>
          )}
        </For>
        <T x={30} y={130} cls="og-t bull b" ref={at(show(0.5))}>{tl('bought 10 in one moment')}</T>
        <T x={30} y={146} ref={at(show(0.55))}>{tl('as 8 small prints, not one big one')}</T>
      </>
    );
  },
  basket: (at) => {
    const parts = [
      { w: 75, cls: 'bull', name: tl('BTC long'), usd: '$500 · 50%' },
      { w: 45, cls: 'bull', name: tl('ETH long'), usd: '$300 · 30%' },
      { w: 30, cls: 'bear', name: tl('SOL short'), usd: '$200 · 20%' },
    ];
    let x = 30;
    const starts = parts.map((p) => ((x += p.w), x - p.w));
    return (
      <>
        <T x={30} y={60} ref={at(show(0.02, 0.24))}>{tl('one size: $1,000')}</T>
        <For each={parts}>
          {(p, i) => (
            <>
              <rect class={`og-chip ${p.cls}`} x={starts[i()]} y="68" width={p.w - 1} height="22" ref={at(move([[0.25, 0, 0], [0.4 + i() * 0.03, 150 - starts[i()]!, 28 + i() * 42 - 68]]))} />
              <g ref={at(show(0.45 + i() * 0.03))}>
                <T x={160 + p.w} y={42 + i() * 42} cls={`og-t ${p.cls} b`}>{p.name}</T>
                <T x={160 + p.w} y={54 + i() * 42} cls="og-t num">{p.usd}</T>
              </g>
            </>
          )}
        </For>
        <T x={30} y={156} cls="og-t bull b" ref={at(show(0.62))}>{tl('one click, three positions')}</T>
      </>
    );
  },
};

const KINDS: { id: GuideKind; name: string; what: string; steps: [string, string, string]; good: string; watch: string; at: [number, number, number] }[] = [
  {
    id: 'market', name: 'Market', at: [0.05, 0.3, 0.5],
    what: 'Buy or sell right now, at the best price someone is offering.',
    steps: ['You press Buy', 'It takes the cheapest sellers there and then', 'Filled in a blink, at whatever they ask'],
    good: 'Getting in or out fast, when being filled matters more than the exact price.',
    watch: 'In a thin or fast market you can pay more than the price you saw (slippage).',
  },
  {
    id: 'limit', name: 'Limit', at: [0.04, 0.16, 0.62],
    what: 'Buy or sell only at your price or better. It waits on the book until the market comes to it.',
    steps: ['You pick your price, below the market to buy', 'The order waits; nothing happens yet', 'Price comes to it: filled at your price'],
    good: 'A set price, and usually lower fees, because you add to the book (a maker).',
    watch: 'If the price never comes back, it never fills.',
  },
  {
    id: 'stop', name: 'Stop', at: [0.04, 0.1, 0.55],
    what: 'A sleeping order that wakes when the price crosses your trigger, then trades at once.',
    steps: ['You set a price the trade should not pass', 'It sleeps: nothing on the book, nobody sees it', 'Price crosses it: a market order goes out'],
    good: 'Capping a loss (a stop loss), or buying a breakout as it happens.',
    watch: 'It fills at the market after the trigger, so a fast drop can fill it lower than the trigger.',
  },
  {
    id: 'chase', name: 'Chase', at: [0.06, 0.2, 0.78],
    what: 'A limit order that keeps moving itself to the front of the line until it fills.',
    steps: ['A buy goes to the best bid, just under the price', 'Price runs away: the order steps after it by itself', 'Filled as a maker, without moving it by hand'],
    good: 'Getting filled soon while still paying maker fees.',
    watch: 'In a strong run it can follow a long way, so it may fill higher than you first wanted.',
  },
  {
    id: 'twap', name: 'TWAP', at: [0.03, 0.15, 0.8],
    what: 'Time-weighted average price: one big order cut into equal slices, sent evenly over a time.',
    steps: ['One big order is cut into equal slices', 'One slice goes out every few minutes', 'You get about the average price of the whole stretch'],
    good: 'A large size without one big order moving the price.',
    watch: 'It takes time: if the price runs one way meanwhile, the average follows it.',
  },
  {
    id: 'scale', name: 'Scale', at: [0.04, 0.26, 0.74],
    what: 'Many limit orders spread over a price range, so you buy more as price falls (or sell more as it rises).',
    steps: ['A ladder of limit orders across a range', 'As price moves through, they fill one by one', 'Your average entry moves down with each fill'],
    good: 'Not having to pick the one exact price; a better average on a pullback.',
    watch: 'Some steps may never fill, and a fall through the whole ladder fills it all.',
  },
  {
    id: 'swarm', name: 'Swarm', at: [0.04, 0.22, 0.5],
    what: 'One market order cut into many small, uneven pieces that are all sent at the same moment.',
    steps: ['One market order is cut into small, uneven pieces', 'All of them go out together', 'Filled at once, as many small trades'],
    good: 'A big market order now, without one giant print on the tape.',
    watch: 'It is still a market order: it pays the spread and can slip like one.',
  },
  {
    id: 'basket', name: 'Basket', at: [0.02, 0.25, 0.6],
    what: 'Several coins in one go, long or short, each with its share of one size.',
    steps: ['One size and one click', 'Split across coins by the shares you set', 'Some long, some short: a whole idea in one order'],
    good: 'Trading a theme or a pair (long one, short another) in one move.',
    watch: 'Each coin is its own position afterwards, with its own risk.',
  },
];

/** One kind's scene and words, its animations started on mount and stopped on cleanup. */
function Play(props: { kind: (typeof KINDS)[number]; paused: boolean; replay: number }) {
  const list: [Element, F[]][] = [];
  const at: At = (frames) => (el) => list.push([el, frames]);
  const lit = (a: number, b: number): F[] => [[0, { opacity: 0.4 }], [a, { opacity: 0.4 }], [clamp(a + 0.02), { opacity: 1 }], [b, { opacity: 1 }], [clamp(b + 0.02), { opacity: 0.4 }], [1, { opacity: 0.4 }]];
  const ends = [...props.kind.at, 0.92];
  let anims: Animation[] = [];
  onMount(() => {
    anims = list.map(([el, f]) => el.animate(f.map(([offset, k]) => ({ ...k, offset })), { duration: D, iterations: Infinity, fill: 'both' }));
  });
  // A replay starts from the top; paused from the start (reduced motion), it rests where the outcome shows.
  createEffect(on(() => props.replay, () => {
    const t = untrack(() => props.paused) ? D * 0.8 : 0;
    for (const a of anims) a.currentTime = t;
  }));
  createEffect(() => {
    for (const a of anims) props.paused ? a.pause() : a.play();
  });
  onCleanup(() => anims.forEach((a) => a.cancel()));
  return (
    <>
      <svg class="og-stage" viewBox="0 0 360 170" role="img" aria-label={tl(props.kind.what)}>
        {/* tradoor's mark behind every scene, faint and still, as a chart's watermark is. */}
        <g class="og-wm" aria-hidden="true">
          <image href="/mark.svg" x="96" y="63" width="56" height="44" />
          <text x="160" y="86" textLength="104" lengthAdjust="spacing" class="og-wm-big">TRADOOR</text>
          <text x="160" y="101" textLength="104" lengthAdjust="spacing" class="og-wm-sub">TERMINAL</text>
        </g>
        <g ref={at([[0, { opacity: 0 }], [0.03, { opacity: 1 }], [0.92, { opacity: 1 }], [0.97, { opacity: 0 }], [1, { opacity: 0 }]])}>{SCENES[props.kind.id](at)}</g>
      </svg>
      <p class="og-what">{tl(props.kind.what)}</p>
      <ol class="og-steps">
        <For each={props.kind.steps}>{(s, i) => <li ref={at(lit(ends[i()]!, ends[i() + 1]!))}>{tl(s)}</li>}</For>
      </ol>
      <dl class="og-notes">
        <dt>{tl('Good for')}</dt>
        <dd>{tl(props.kind.good)}</dd>
        <dt>{tl('Watch out')}</dt>
        <dd>{tl(props.kind.watch)}</dd>
      </dl>
    </>
  );
}

export default function OrderGuide(props: { kind: GuideKind; onClose: () => void }) {
  const [index, setIndex] = createSignal(Math.max(0, KINDS.findIndex((k) => k.id === props.kind)));
  const [paused, setPaused] = createSignal(matchMedia('(prefers-reduced-motion: reduce)').matches);
  const [replay, setReplay] = createSignal(0);
  const go = (d: number) => setIndex((i) => (i + d + KINDS.length) % KINDS.length);
  let box!: HTMLDivElement;
  onMount(() => box.focus());
  const key = (e: KeyboardEvent) => {
    if (e.key === 'Escape') props.onClose();
    else if (e.key === 'ArrowLeft') go(-1);
    else if (e.key === 'ArrowRight') go(1);
    else if (e.key === ' ') setPaused(!paused());
    else return;
    e.preventDefault();
    e.stopPropagation();
  };
  return (
    <div class="backdrop" onPointerDown={() => props.onClose()}>
      <div class="dialog og" ref={box} tabIndex={-1} onPointerDown={(e) => e.stopPropagation()} onKeyDown={key}>
        <header>
          <span class="title caps">{tl('Order types, explained')}</span>
          <span class="spacer" />
          <button class="x" onClick={() => props.onClose()}>
            esc ✕
          </button>
        </header>
        <nav class="og-kinds" role="tablist">
          <For each={KINDS}>
            {(k, i) => (
              <button role="tab" aria-selected={index() === i()} classList={{ on: index() === i() }} onClick={() => setIndex(i())}>
                {k.id === 'stop' ? tlx('order', 'Stop') : tl(k.name)}
              </button>
            )}
          </For>
        </nav>
        <div class="og-body">
          <Show when={KINDS[index()]} keyed>
            {(k) => <Play kind={k} paused={paused()} replay={replay()} />}
          </Show>
        </div>
        <footer>
          <span>{tl('← → another order type · space pauses')}</span>
          <span class="og-ctl">
            <button class="tb" onClick={() => setPaused(!paused())}>{paused() ? `▶ ${tl('Play')}` : `❚❚ ${tl('Pause')}`}</button>
            <button class="tb" onClick={() => (setPaused(false), setReplay(replay() + 1))}>↻ {tl('Replay')}</button>
          </span>
        </footer>
      </div>
    </div>
  );
}
