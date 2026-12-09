/**
 * The order system on the charts. On a chart of an account's own exchange and
 * coin (an order on Lighter's BTC shows on Lighter's BTC chart, not another
 * exchange's):
 *
 * - each resting order a dashed line across the chart, its side's colour,
 *   named at the left and priced at the right (as levels stay in sight
 *   however the chart is scrolled); a stop, take profit or stop loss dotted;
 * - the position a solid line at its entry, with what it is up or down, and
 *   its liquidation price;
 * - its recent fills as arrows, under the bar for a buy, over it for a sell;
 * - the position's entry, its orders, take profit and stop as lines a drag
 *   moves: the entry dragged sets a take profit or a stop where it is let go
 *   (ChartPanel's `liveDrag`), an order dragged is moved there;
 * - each algorithm running a line over its time — a TWAP from its start to
 *   its end — at what it has filled at so far, with how far it has got.
 *
 * Testnet's prices are its own: on a mainnet chart its lines sit at
 * testnet's prices, and say "testnet". Built here, loaded with the order
 * system; the chart only takes the shapes (app/ui `liveShapes`).
 */
import { createEffect, createRoot, createSignal, untrack } from 'solid-js';
import { ladderPress, setLiveShapes, type ShownTrades } from '../app/ui';
import { catalog } from '../lib/api';
import { isTestnetMarket } from '../lib/markets';
import { CHART_THEME, readableOn } from '../lib/theme';
import { doc } from '../workspace/store';
import { chartPrefs, liqOf, placeOf, trade, type FillMarks } from './client';
import { isGuard } from './protect';
import { coins, pct, price, usd } from './format';
import { isExit, type AccountRef, type AlgoState, type Fill } from './protocol';

type Shape = ShownTrades['parts'][number];

/** How far a line still open runs past now. */
const AHEAD = 30 * 60_000;
/** Fills marked: the last ones, of the last day. */
const FILLS = 40;
const DAY = 86_400_000;

/**
 * What a ticket would place, before it is sent: its entry, take profit and
 * stop, a scale's orders, a basket's legs, drawn dashed as previews on the
 * coin's chart. A line dragged moves the field it came from (`move`).
 */
/** `box`: its words in a box of its colour, as a position's are (a ladder's average). `tag: false`: no price on the axis. */
export type DraftLine = { price: number; label: string; tone: 'entry' | 'tp' | 'sl' | 'buy' | 'sell'; field?: string; box?: boolean; tag?: boolean };
export type Draft = { account: AccountRef; coin: string; lines: DraftLine[]; move?: (field: string, price: number) => void };
const [drafts, setDrafts] = createSignal<Record<string, Draft>>({});

/** Fills on one side within the same minute (a ladder swept at once) stand as one badge with their
 *  count; a click opens them into a column of their own, another closes it. By group key. */
const [openFills, setOpenFills] = createSignal<ReadonlySet<string>>(new Set());
export function toggleFills(key: string): void {
  const next = new Set(openFills());
  if (!next.delete(key)) next.add(key);
  setOpenFills(next);
}

/** A form's preview, by the form's own key; null takes it away. */
export function setDraft(key: string, d: Draft | null): void {
  // Untracked: a form's effect calls this, and must not run again on its own write.
  const all = { ...untrack(drafts) };
  if (d && d.lines.length) all[key] = d;
  else if (key in all) delete all[key];
  else return;
  setDrafts(all);
}

/** Order lines let go at a new price, drawn there until the exchange shows the order moved (or 4 s
 *  pass): no jump back to the old price while the move is on its way. */
const moving = new Map<string, { price: number; until: number }>();
let redraw: (() => void) | null = null;

/** An order line held where it was dropped; null lets it go back (a refused move). */
export function holdMove(oid: string, price: number | null): void {
  if (price === null) moving.delete(oid);
  else moving.set(oid, { price, until: Date.now() + 4_000 });
  redraw?.();
}

/** A preview line let go somewhere: its form's field takes the price. */
export function moveDraft(key: string, field: string, price: number): void {
  drafts()[key]?.move?.(field, price);
}

/** The theme's colours the lines are drawn from: a theme picked draws them again. */
const THEMED = ['background', 'text', 'bull', 'bear', 'ui.primary', 'ui.bull', 'ui.bear', 'ui.bg'];

let started = false;

export function startChartLive(): void {
  if (started) return;
  started = true;
  createRoot(() => {
    // The catalog's markets of each exchange the order system trades, by coin: where its shapes go.
    const [index, setIndex] = createSignal(new Map<string, string[]>());
    void catalog().then((c) => {
      const m = new Map<string, string[]>();
      for (const p of c.products) {
        if (p.venue !== 'hyperliquid-perp' && p.venue !== 'lighter-perp') continue;
        // A testnet account's shapes go on its coin's testnet chart (the mainnet one where there is
        // none), a mainnet account's never on a testnet chart.
        const net = isTestnetMarket(p.market) ? 'testnet' : 'mainnet';
        for (const coin of new Set([p.base, `k${p.base}`])) m.set(`${p.venue}|${coin}|${net}`, [...(m.get(`${p.venue}|${coin}|${net}`) ?? []), p.market]);
      }
      setIndex(m);
    });
    // A clock for what moves with time: lines running to now, a TWAP's next slice.
    const [now, setNow] = createSignal(Date.now());
    setInterval(() => setNow(Date.now()), 10_000);
    let pending: ReturnType<typeof setTimeout> | undefined;
    // Several changes in one go (a field and its preview, a fill and its order gone) drawn once.
    let queued = false;
    // While a button is held on a chart (a line being dragged, the chart panned), the lines are not
    // sent again: the engine would put a dragged line back where the page last had it, under the
    // pointer that holds it. Let go, they catch up a moment later: sent at once, they reached the
    // engine before the release did, put the line back, and the drop was reported where it began, so
    // a dragged TP or SL was "moved" to the price it had. The drop holds it (holdMove) in the meantime.
    // A click that never moved (a price picked off the chart) drags nothing: let go at once, or its
    // preview came 400 ms after the click.
    let down = false;
    let moved = false;
    let from = { x: 0, y: 0 };
    let release: ReturnType<typeof setTimeout> | undefined;
    const draw = () => (down && !ladderPress.on) || setLiveShapes(build(index()));
    redraw = () => setLiveShapes(build(index()));
    addEventListener('pointerdown', (ev) => {
      const e = ev as PointerEvent;
      clearTimeout(release);
      ladderPress.on = false;
      down = e.target instanceof Element && !!e.target.closest('.canvasbox');
      moved = false;
      from = { x: e.clientX, y: e.clientY };
    }, true);
    addEventListener('pointermove', (ev) => { const e = ev as PointerEvent; return down && !moved && (moved = Math.hypot(e.clientX - from.x, e.clientY - from.y) > 4); }, true);
    for (const up of ['pointerup', 'pointercancel'] as const) {
      addEventListener(up, () => {
        if (!down) return;
        if (!moved || ladderPress.on) return (down = false), redraw?.();
        release = setTimeout(() => ((down = false), redraw?.()), 400);
      }, true);
    }
    let lastDrafts = untrack(drafts);
    let lastShape = '';
    createEffect(() => {
      // Read here so the effect runs again on any of them.
      const inputs = [index(), now(), trade.accounts(), trade.states(), trade.algos(), drafts(), chartPrefs(), openFills(), ...THEMED.map((k) => doc.theme[k])];
      void inputs;
      // A preview being set up, or a line that is new, gone or moved (an order placed, moved, filled or
      // cancelled, a position opened or closed), goes to the chart at once, drawn on its next frame as a
      // drawing is. Only what the mark moves (a position's P&L) waits for the four-a-second redraw.
      const shape = lineKey();
      if (drafts() !== lastDrafts || shape !== lastShape) {
        lastDrafts = drafts();
        lastShape = shape;
        clearTimeout(pending);
        pending = undefined;
        if (!queued) (queued = true), queueMicrotask(() => ((queued = false), draw()));
        return;
      }
      // A position's mark moves many times a second: drawn again at most four times a second.
      if (pending) return;
      pending = setTimeout(() => {
        pending = undefined;
        draw();
      }, 250);
    });
  });
}

/** Where every line stands, without what the mark moves: changed, the lines go to the chart at once. */
function lineKey(): string {
  let key = '';
  for (const [id, s] of Object.entries(trade.states())) {
    if (!s) continue;
    key += `${id}:`;
    for (const p of s.positions) if (p.size !== 0) key += `p${p.coin},${p.size},${p.entry},${p.liquidation};`;
    for (const o of s.orders) key += `o${o.oid},${o.price},${o.trigger},${o.size};`;
    key += `f${s.fills.length},${s.fills[0]?.tid ?? ''}|`;
  }
  for (const a of trade.algos()) key += `a${a.id},${a.status}|`;
  return key;
}

/** One of the chart's own colours, as the workspace has it. */
const chartColor = (name: string): string => String(doc.theme[name] ?? CHART_THEME.find((t) => t.name === name)?.value ?? '');

const css = (name: string, fallback: string) => getComputedStyle(document.documentElement).getPropertyValue(name).trim() || fallback;

/** The labels' backing: the page's own colour, so a label reads over the candles. */
let back = '';

/** A level across the chart: named and priced at its right end, by the price axis. */
const level = (at: number, label: string, color: string, dash: 'solid' | 'dashed' | 'dotted', width = 1): Shape => ({
  kind: 'horizontal',
  points: [{ time: Date.now(), price: at }],
  label,
  style: { color, width, dash, textColor: color, priceLabels: true, labelRight: true, ...(back ? { textBg: back } : {}) },
});

/** A line over a time, named at its middle: a TWAP from its start to its end. */
const span = (from: number, to: number, at: number, label: string, color: string, dash: 'solid' | 'dashed' | 'dotted', width = 1): Shape => ({
  kind: 'trendline',
  points: [
    { time: from, price: at },
    { time: to, price: at },
  ],
  label,
  style: { color, width, dash, textColor: color, ...(back ? { textBg: back } : {}) },
});

/** A fill at its bar, under it for a buy and over it for a sell (`atBar`): an arrow, a B or an S, or its
 *  price in a box (`badge`). The engine stacks those on one bar in a column. */
const arrow = (time: number, at: number, buy: boolean, color: string, marks: FillMarks): Shape => ({
  kind: buy ? 'markup' : 'markdown',
  points: [{ time, price: at }],
  label: marks === 'badges' ? (buy ? 'B' : 'S') : marks === 'quote' ? price(at) : null,
  style: { color, atBar: true, ...(marks === 'arrows' ? {} : { badge: true }) },
});

/** A line's name in a box of the line's own colour, its words black or white: a limit order's, as a position's. */
const solid = (s: Shape): Shape => ({ ...s, style: { ...s.style, textBg: String(s.style.color), textColor: ink(String(s.style.color)) } });

/** Black or white, whichever reads on a colour (#rrggbb): the words in a position's box. */
const ink = (color: string): string => {
  if (!/^#[0-9a-f]{6}$/i.test(color)) return '#000000';
  const [r, g, b] = [0, 1, 2].map((i) => parseInt(color.slice(1 + i * 2, 3 + i * 2), 16) / 255);
  return 0.2126 * r! + 0.7152 * g! + 0.0722 * b! > 0.4 ? '#000000' : '#ffffff';
};

/** A position's line: dotted, its side, size and P&L in a box of its colour at the left, its price a tag on the axis (`compact`). */
const entryLine = (at: number, label: string, color: string): Shape => ({
  kind: 'horizontal',
  points: [{ time: Date.now(), price: at }],
  label,
  style: { color, width: 1, dash: 'dashed', textColor: ink(color), priceLabels: true, compact: true, textBg: color },
});

/** Amounts as they may be shown: hidden behind stars for a shared screen. */
const HIDDEN = '★★★';

/** A line a drag acts on: what it is, for whom, and what ChartPanel does when it is let go. */
const handle = (s: Shape, live: Record<string, string | number>): Shape => ({ ...s, style: { ...s.style, ...live } });

const live = (a: AlgoState) => a.status === 'running' || a.status === 'paused';
const KIND: Record<string, string> = { chase: 'Chase', twap: 'TWAP', scale: 'Scale', swarm: 'Swarm', when: 'When' };

// The lines' ids, by what each is (its order, its position, its fills, its preview's field), not by where it
// falls in the list: as a TWAP runs, fills and orders come and go, and by place the line under the pointer
// changed id under it, so its hover box went off and on and a line let go was looked up as another.
const ids = new Map<string, number>();
let nextId = 0;
const withIds = (list: Shape[]): Shape[] => {
  const used = new Set<string>();
  return list.map((shape, i) => {
    const st = shape.style;
    let key = st.live ? `${st.live}|${st.account ?? ''}|${st.coin ?? ''}|${st.oid ?? ''}|${st.fills ?? ''}|${st.draft ?? ''}|${st.field ?? ''}` : `#${i}`;
    while (used.has(key)) key += '+';
    used.add(key);
    let id = ids.get(key);
    if (id === undefined) {
      if (nextId >= 999_999) ids.clear(), (nextId = 0);
      ids.set(key, (id = -2_000_000 - nextId++));
    }
    return { ...shape, id };
  });
};

function build(index: Map<string, string[]>): Record<string, Shape[]> {
  const out = drawn(index);
  // Every level across the share of the chart Settings › Trading › Chart gives them, at its side.
  const { band, bandSide } = chartPrefs();
  const part = band === 'half' ? 0.5 : band === 'quarter' ? 0.25 : 0;
  const at = (s: Shape): Shape => (part && s.kind === 'horizontal' ? { ...s, style: { ...s.style, part: bandSide === 'right' ? -part : part } } : s);
  for (const m of Object.keys(out)) out[m] = withIds(out[m]!.map(at));
  return out;
}

function drawn(index: Map<string, string[]>): Record<string, Shape[]> {
  const out: Record<string, Shape[]> = {};
  if (!index.size) return out;
  const now = Date.now();
  // The page's colours, on the chart's background: one lost on it (a white accent on a white chart, a pale
  // amber on a paper one) gives way to one that reads there.
  const ground = chartColor('background');
  const onChart = (color: string, ...instead: string[]) => [color, ...instead].find((c) => /^#[0-9a-f]{6}/i.test(c) && readableOn(c, ground)) ?? chartColor('text');
  const bull = onChart(css('--bull', '#089981'), chartColor('bull'));
  const bear = onChart(css('--bear', '#f23645'), chartColor('bear'));
  const warn = onChart(css('--warn', '#ffc247'), '#b86e00');
  const accent = onChart(css('--primary', '#aafd35'));
  const page = css('--bg', '');
  back = /^#[0-9a-f]{6}$/i.test(page) ? `${page}d9` : '';
  // The previews first, dashed and named so: nothing of them is on the exchange yet, so what is (an order
  // placed, the position) draws over them, its line and its price on the axis.
  const tone = { entry: accent, tp: bull, sl: bear, buy: bull, sell: bear };
  for (const [key, d] of Object.entries(drafts())) {
    const markets = index.get(`${d.account.venue}-perp|${d.coin}|${d.account.network}`) ?? index.get(`${d.account.venue}-perp|${d.coin}|mainnet`);
    if (!markets) continue;
    const list = d.lines.filter((l) => l.price > 0).map((l) => {
      const shape = level(l.price, l.label ? `Preview · ${l.label}` : '', tone[l.tone], 'dashed', 1);
      if (l.tag === false) shape.style = { ...shape.style, priceLabels: false };
      return handle(l.box ? solid(shape) : shape, { live: 'draft', draft: key, field: l.field ?? '' });
    });
    for (const m of markets) (out[m] ??= []).push(...list);
  }
  const accounts = trade.accounts();
  const algos = trade.algos().filter(live);
  for (const a of accounts) {
    const s = trade.states()[a.id];
    if (!s) continue;
    const venue = `${a.venue}-perp`;
    // The account named only where another on the same exchange could be meant.
    const who = accounts.filter((x) => x.venue === a.venue).length > 1 ? ` · ${a.label}` : '';
    const net = a.network === 'testnet' ? ' · testnet' : '';
    const mine = algos.filter((x) => x.spec.account === a.id);
    const recent = s.fills.filter((f) => now - f.time < DAY);
    const coinSet = new Set([...s.positions.filter((p) => p.size !== 0).map((p) => p.coin), ...s.orders.map((o) => o.coin), ...recent.slice(0, FILLS).map((f) => f.coin), ...mine.map((x) => x.spec.coin)]);
    for (const coin of coinSet) {
      const markets = index.get(`${venue}|${coin}|${a.network}`) ?? index.get(`${venue}|${coin}|mainnet`);
      if (!markets) continue;
      const list = shapesOf(a, coin, s, recent, mine, { now, bull, bear, warn, accent, who, net });
      for (const m of markets) (out[m] ??= []).push(...list);
    }
  }
  return out;
}

function shapesOf(
  a: AccountRef,
  coin: string,
  s: NonNullable<ReturnType<typeof trade.states>[string]>,
  recent: Fill[],
  algos: AlgoState[],
  c: { now: number; bull: string; bear: string; warn: string; accent: string; who: string; net: string },
): Shape[] {
  const out: Shape[] = [];
  const dec = trade.markets()[placeOf(a)]?.get(coin)?.szDecimals ?? 4;
  const { fills, hide, noFills } = chartPrefs();
  const amt = (sz: number) => (hide ? HIDDEN : coins(sz, dec));
  const ahead = c.now + AHEAD;
  // Fills first, so the lines are drawn over them: a minute's fills on one side one mark with its count until opened.
  const groups = new Map<string, Fill[]>();
  // Off from the chart's right-click menu: none at all.
  for (const f of noFills ? [] : recent.filter((x) => x.coin === coin).slice(0, FILLS)) {
    const key = `${a.id}|${coin}|${f.buy ? 'b' : 's'}|${Math.floor(f.time / 60_000)}`;
    groups.set(key, [...(groups.get(key) ?? []), f]);
  }
  for (const [key, list] of groups) {
    const f = list[0]!;
    const color = f.buy ? c.bull : c.bear;
    // One shape for fills on the chart, never an arrow beside a box: arrows are each a fill, a column on a
    // busy bar; a box (B S, or the price) is a minute's fills with their count, at their average, until clicked open.
    if (list.length === 1 || fills === 'arrows') for (const g of list) out.push(arrow(g.time, g.price, g.buy, color, fills));
    else if (!openFills().has(key)) {
      const size = list.reduce((sum, g) => sum + g.size, 0);
      const avg = size > 0 ? list.reduce((sum, g) => sum + g.price * g.size, 0) / size : f.price;
      const mark = arrow(f.time, avg, f.buy, color, fills);
      out.push(handle({ ...mark, label: `${mark.label} ×${list.length}` }, { live: 'fills', fills: key }));
    }
    else for (const g of list) out.push(handle(arrow(g.time, g.price, g.buy, color, fills), { live: 'fills', fills: key }));
  }

  const p = s.positions.find((x) => x.coin === coin && x.size !== 0);
  if (p) {
    const tone = p.size > 0 ? c.bull : c.bear;
    // The mark, from what the position is up or down: the account's own exchange's price, not the chart's.
    const mark = p.entry + p.pnl / p.size;
    // Only what matters at a glance: the side, the size, how it stands. The price is on the axis.
    const how = hide ? HIDDEN : `${coins(p.size, dec)} · ${usd(p.pnl, true)} (${pct(p.roe)})`;
    out.push(handle(entryLine(p.entry, `${p.size > 0 ? '▲ LONG' : '▼ SHORT'} ${how}${c.who}`, tone), { live: 'entry', account: a.id, coin, mark, long: p.size > 0 ? 1 : 0, entry: p.entry, size: p.size, margin: p.margin }));
    const liq = liqOf(a, p);
    // Where it is anywhere near: a line far off the chart only squeezes its scale.
    if (liq && liq > 0 && Math.abs(liq - p.entry) / p.entry < 0.5) out.push(level(liq, `Liq.${p.liquidation ? '' : ' est.'}${c.who}`, c.warn, 'dashed'));
  }

  // Orders of one kind at one price (a ladder's stops, say) are one line: their total, how many, and a
  // drag moves them all. Drawn one by one they lie on each other and only the last one's size shows.
  const lines = new Map<string, { at: number; name: string; tone: string; exit: boolean; tp: boolean; size: number; oids: string[] }>();
  for (const o of s.orders.filter((x) => x.coin === coin)) {
    const shown = o.trigger ?? o.price;
    const held = moving.get(String(o.oid));
    if (held && (Date.now() > held.until || Math.abs(shown - held.price) <= shown * 1e-6)) moving.delete(String(o.oid));
    const at = moving.get(String(o.oid))?.price ?? shown;
    if (!(at > 0)) continue;
    const exit = isExit(o) || o.trigger !== null;
    const tp = /take profit/i.test(o.kind);
    const name = !exit ? (o.buy ? 'Buy' : 'Sell') : isGuard(a.id, coin, o.trigger) ? 'Liq guard' : o.reduceOnly ? (tp ? 'TP' : 'SL') : `Stop ${o.buy ? 'buy' : 'sell'}`;
    const tone = exit && o.reduceOnly ? (tp ? c.bull : c.bear) : o.buy ? c.bull : c.bear;
    const key = `${name}|${o.buy}|${at}`;
    const line = lines.get(key);
    if (line) line.size += o.size, line.oids.push(String(o.oid));
    else lines.set(key, { at, name, tone, exit, tp, size: o.size, oids: [String(o.oid)] });
  }
  for (const l of lines.values()) {
    const shape = level(l.at, `${l.name} ${amt(l.size)}${l.oids.length > 1 ? ` ×${l.oids.length}` : ''}${c.who}`, l.tone, 'dashed');
    // A closing order knows its position: dragged, it says what the position makes or loses where it is.
    const of: Record<string, string | number> = l.exit && p ? { exit: l.tp ? 'tp' : 'sl', entry: p.entry, size: p.size, margin: p.margin, long: p.size > 0 ? 1 : 0 } : {};
    out.push(handle(l.exit ? shape : solid(shape), { live: 'order', account: a.id, coin, oid: l.oids.join(','), name: l.name, at: l.at, ...of }));
  }

  const book = trade.books()[placeOf(a)]?.[coin];
  const mid = book && book.bid > 0 && book.ask > 0 ? (book.bid + book.ask) / 2 : 0;
  for (const x of algos.filter((y) => y.spec.coin === coin)) {
    const sp = x.spec;
    const side = sp.buy ? 'buy' : 'sell';
    if (sp.kind === 'when') {
      // A price it waits for, on this coin: a line at the level.
      for (const k of sp.conditions) if (k.kind === 'price' && k.coin === coin) out.push(level(k.value, `When ${k.above ? 'over' : 'under'}: ${side} ${amt(sp.size)}${c.who}`, c.accent, 'dashed'));
      continue;
    }
    // Where it has got: at what it filled at so far, or where it is working (a chase's price), or the book's middle.
    const working = Number(/\bat ([\d.]+)/.exec(x.detail)?.[1]);
    const at = x.avg > 0 ? x.avg : working > 0 ? working : mid;
    if (!(at > 0)) continue;
    const end = sp.kind === 'twap' ? x.started + sp.minutes * 60_000 : sp.kind === 'chase' && sp.minutes > 0 ? x.started + sp.minutes * 60_000 : ahead;
    // Its time on the chart, from its start to its end, at what it has filled at: named in a box so it
    // reads over the candles, short: how much is done, at what average, a TWAP's slices (the Trade
    // panel counts down to the next); another's own words (where a chase follows).
    const filled = `${sp.size > 0 ? Math.round((x.filled / sp.size) * 100) : 0}% filled`;
    const avg = x.avg > 0 ? ` · avg ${price(x.avg)}` : '';
    const more = sp.kind === 'twap' ? ` · ${x.lotsDone}/${x.lotsTotal} slices` : x.detail ? ` · ${x.detail}` : '';
    // The thick line is its time; its words go on a level at the same price, in a box at the right edge as
    // an order's are: a line's own label sits at its middle, under the price scale when its end is still to come.
    out.push(span(x.started, Math.max(end, c.now), at, '', c.accent, 'solid', 2));
    out.push(solid(level(at, `${KIND[sp.kind] ?? sp.kind} ${side} ${filled}${avg}${more}${c.who}`, c.accent, 'dashed')));
    if (sp.kind === 'twap' && sp.bounds) {
      out.push(span(x.started, end, sp.bounds.low, `TWAP low ${price(sp.bounds.low)}`, c.accent, 'dotted'));
      out.push(span(x.started, end, sp.bounds.high, `TWAP high ${price(sp.bounds.high)}`, c.accent, 'dotted'));
    }
  }
  return out;
}
