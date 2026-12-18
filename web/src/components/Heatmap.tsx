/**
 * The order book heatmap on a chart: its canvas under the engine's, the book
 * sampled while any chart shows it, a strip of settings over the chart, and a
 * magnifier on the cells under the pointer. Loaded the first time a chart
 * switches it on; until then none of it costs a byte or a socket.
 */
import { createEffect, createMemo, createSignal, For, onCleanup, onMount, Show } from 'solid-js';
import { pointerDrag } from '../lib/drag';
import { send } from '../engine/client';
import type { HeatHover, HeatIn, HeatLevels, HeatOut } from '../engine/heat-worker';
import { decimalsOf, formatPrice } from '../lib/format';
import { colormap, COLORMAPS, css, HEAT_DEFAULTS, HEAT_KINDS, heatArchive, heatKind, heatScale, heatStep, isLight, parseHeatBound, ramp as rampOf, readHeat, sample, SAMPLE_MS, short, sideStops, words, writeHeat, type HeatLayer, type HeatPriceRange, type HeatScale, type HeatSettings } from '../lib/heatmap';
import { Icon } from '../lib/icons';
import { bestAsk, bestBid, holdBook, releaseFlow } from '../lib/orderflow';
import { catalog, type Product } from '../lib/api';
import { useDismiss } from '../lib/dismiss';
import { parseMarket, venueLabel, VENUES, type Venue } from '../lib/markets';
import { resolveOther } from '../lib/other-markets';
import { CHART_THEME } from '../lib/theme';
import { recorderSettings } from '../lib/fp-settings';
import { doc, marketOf, patchPanel, timeframeOf } from '../workspace/store';
import type { ChartPanelState } from '../workspace/model';
import { tfMs } from '../lib/timeframes';
import { formatClock } from '../lib/timezone';
import { Segmented, Switch, Tabs } from './controls';
import { tl, tlf } from '../lib/i18n';

let worker: Worker | null = null;
const hovers = new Map<string, (cells: HeatHover[]) => void>();
type LevelsMessage = Extract<HeatOut, { t: 'levels' }>;
const levelsOf = new Map<string, (message: LevelsMessage) => void>();
const layerName = { combined: 'Heatmap', spot: 'Spot', perp: 'Perpetuals' } as const;
const DOLLAR_QUOTES = /^(USD[CT]?|FDUSD|BUSD)$/;
const BOUND_LABEL = { min: 'Minimum', max: 'Maximum' } as const;
type Bound = keyof typeof BOUND_LABEL;

function heat(): Worker {
  if (worker) return worker;
  worker = new Worker(new URL('../engine/heat-worker.ts', import.meta.url), { type: 'module', name: 'tradoor-heatmap' });
  worker.onmessage = (e: MessageEvent<HeatOut>) => {
    const m = e.data;
    if (m.t === 'hover') hovers.get(m.id)?.(m.cells);
    else if (m.t === 'levels') levelsOf.get(m.id)?.(m);
  };
  return worker;
}
const post = (m: HeatIn, transfer: Transferable[] = []) => heat().postMessage(m, transfer);

const STEPS = 'tradoor-heat-steps';

/** The markets the server records, and their rows' height: sampled here at the same, so both line up. */
let served: Promise<Map<string, number>> | null = null;
const servedSteps = () =>
  (served ??= fetch('/api/heatmap/markets')
    .then((r) => (r.ok ? r.json() : { markets: [] }))
    .then((b: { markets?: { market: string; step: number }[] }) => new Map((b.markets ?? []).map((m) => [m.market, m.step])))
    .catch(() => new Map()));

/** The rows' height a market was recorded at before, while it still suits the price; else `fresh`, kept for next time. */
function rowsOf(market: string, fresh: number): number {
  let steps: Record<string, number> = {};
  try {
    steps = JSON.parse(localStorage.getItem(STEPS) ?? '{}') ?? {};
  } catch {
    // None kept, or no storage.
  }
  const kept = steps[market];
  if (typeof kept === 'number' && kept >= fresh / 2 && kept <= fresh * 2) return kept;
  try {
    localStorage.setItem(STEPS, JSON.stringify({ ...steps, [market]: fresh }));
  } catch {
    // The step is kept for this page alone.
  }
  return fresh;
}

/**
 * A tape's books sampled every SAMPLE_MS for as long as a chart shows them:
 * the chart's own market first, then any others of the same coin summed in
 * (Aggregate). `key` names the tape: the market alone, or the markets joined.
 */
const recorders = new Map<string, { users: number; stop: () => void }>();

/** Wide recordings use their own key because their price rows have a different height. */
const tapeKey = (markets: readonly string[], range: HeatPriceRange = 'standard'): string => `${range === 'wide' ? 'wide/' : ''}${markets.join('+')}`;

function record(markets: readonly string[], range: HeatPriceRange): () => void {
  const wide = range === 'wide';
  const key = tapeKey(markets, range);
  const ownKey = tapeKey(markets.slice(0, 1), range);
  let r = recorders.get(key);
  if (!r) {
    const flows = markets.map((m) => holdBook(m, wide));
    let step = 0;
    let server: number | undefined;
    let ready = false;
    void servedSteps().then((m) => {
      server = heatArchive(ownKey, m)?.target;
      ready = true;
    });
    const timer = setInterval(() => {
      if (!ready) return;
      const live = flows.filter((f) => f.state.book === 'live' && f.book.synced && f.book.bids.size > 0 && f.book.asks.size > 0);
      if (live.length === 0) return;
      // The price from the chart's own book where it is live, else the first that is.
      const lead = live.includes(flows[0]!) ? flows[0]! : live[0]!;
      const mid = (bestBid(lead.book.bids) + bestAsk(lead.book.asks)) / 2;
      if (!(mid > 0)) return;
      // The rows' height is set by the first sample and kept, across reloads too: the columns kept from before line up only at the same rows.
      step ||= server ?? rowsOf(ownKey, heatStep(mid, lead.tick(), range));
      const now = Date.now();
      const { base, sizes, bid, reach } = sample(live.map((f) => f.book), step, mid);
      post({ t: 'col', market: key, time: now, step, mid, base, sizes, bid, reach }, [sizes.buffer]);
      // Aggregated, the chart's own market goes on being recorded too: back to it alone, nothing is missing.
      if (flows.length > 1 && live.includes(flows[0]!)) {
        const own = sample([flows[0]!.book], step, mid);
        post({ t: 'col', market: ownKey, time: now, step, mid, base: own.base, sizes: own.sizes, bid: own.bid }, [own.sizes.buffer]);
      }
    }, SAMPLE_MS);
    r = {
      users: 0,
      stop: () => {
        clearInterval(timer);
        // Let go of soon: with every exchange ticked, two dozen sockets kept five minutes is what slowed the page.
        for (const f of flows) releaseFlow(f, 10_000);
      },
    };
    recorders.set(key, r);
  }
  r.users += 1;
  return () => {
    if (--r.users > 0) return;
    r.stop();
    recorders.delete(key);
  };
}

/** A CSS colour as `#rrggbb`, whatever it was written as. */
function hex(color: string): string {
  const ctx = new OffscreenCanvas(1, 1).getContext('2d')!;
  ctx.fillStyle = color;
  const v = ctx.fillStyle;
  if (v.startsWith('#')) return v;
  const [r = 0, g = 0, b = 0] = v.match(/\d+/g)!.map(Number);
  return `#${[r, g, b].map((c) => c.toString(16).padStart(2, '0')).join('')}`;
}

export interface HeatmapProps {
  /** The engine slot this heatmap draws under. */
  sid: string;
  /** The chart's panel: its market, timeframe and the heatmap's settings, read and saved here. */
  panel: ChartPanelState;
  gl: HTMLCanvasElement;
  box: HTMLDivElement;
  /** Its settings open, under the toolbar's button. */
  menu: boolean;
  onMenu: (open: boolean) => void;
  /** A finger's crosshair, where the chart draws it: the lens follows it, as a mouse's pointer. */
  finger?: { x: number; y: number } | null;
}

/** A position on the slider, 0 to 1, for a size between the least and most held: sizes in a book run over orders of magnitude. */
const toPos = (v: number, lo: number, hi: number) => (lo > 0 && hi > lo && v > 0 ? Math.min(1, Math.max(0, Math.log(v / lo) / Math.log(hi / lo))) : 0);
const fromPos = (p: number, lo: number, hi: number) => lo * (hi / lo) ** p;

export function Heatmap(own: HeatmapProps) {
  const id = own.sid;
  // What the chart panel used to hand over, read here: the chart's own startup carries none of it.
  const props = {
    get market() {
      return marketOf(own.panel);
    },
    get barMs() {
      return tfMs(timeframeOf(own.panel));
    },
    get background() {
      return doc.theme.background ?? CHART_THEME.find((t) => t.name === 'background')?.value ?? '#0f0f0f';
    },
    get settings() {
      return own.panel.heatSettings;
    },
    get gl() {
      return own.gl;
    },
    get box() {
      return own.box;
    },
    get menu() {
      return own.menu;
    },
    onMenu: (open: boolean) => own.onMenu(open),
    onSettings: (heatSettings: string) => patchPanel(own.panel.id, { heatSettings }),
    onClose: () => {
      own.onMenu(false);
      patchPanel(own.panel.id, { heat: false });
    },
  };
  const canvas = document.createElement('canvas');
  canvas.className = 'heatcanvas';
  const settings = createMemo(() => readHeat(props.settings));
  const change = (patch: Partial<HeatSettings>) => props.onSettings(writeHeat({ ...settings(), ...patch }));
  const changeScale = (layer: HeatLayer, patch: Partial<HeatScale>) => {
    if (layer === 'combined') change(patch);
    else {
      const { sources } = settings();
      change({ sources: { ...sources, [layer]: { ...sources[layer], ...patch } } });
    }
  };
  const [size, setSize] = createSignal({ width: 0, height: 0, dpr: devicePixelRatio });
  const [cell, setCell] = createSignal<{ layers: HeatHover[]; x: number; y: number; finger?: boolean } | null>(null);
  const open = () => props.menu;
  const setOpen = (v: boolean | ((was: boolean) => boolean)) => props.onMenu(typeof v === 'function' ? v(open()) : v);
  /** Where the settings open: under the toolbar's Heatmap button, else (from the quick toolbar) atop the chart. */
  const anchor = () => {
    const b = props.box.closest('.chartcol')?.querySelector('.heat-btn')?.getBoundingClientRect();
    const r = props.box.getBoundingClientRect();
    return b && b.width > 0 ? { left: b.left, top: b.bottom + 4 } : { left: r.left + r.width / 2 - 190, top: r.top + 60 };
  };
  const [tab, setTab] = createSignal<'general' | 'spot' | 'perp' | 'interaction' | 'aggregate'>('general');
  const sourceTab = () => {
    const kind = tab();
    return settings().mode === 'split' && (kind === 'spot' || kind === 'perp') ? kind : undefined;
  };
  const [ranges, setRanges] = createSignal<Partial<Record<HeatLayer, LevelsMessage>>>({});
  let menu: HTMLDivElement | undefined;
  useDismiss(open, (event) => {
    // The popup is removed on pointerdown, before the browser would blur the field.
    if (event.type === 'pointerdown') menu?.querySelector<HTMLInputElement>('.heat-num:focus')?.blur();
    setOpen(false);
  });

  onMount(() => {
    props.box.insertBefore(canvas, props.gl);
    const offscreen = canvas.transferControlToOffscreen();
    const channel = new MessageChannel();
    post({ t: 'chart', id, canvas: offscreen, port: channel.port2 }, [offscreen, channel.port2]);
    send({ t: 'heat', id, port: channel.port1, bg: `${hex(props.background)}00` }, [channel.port1]);
    const observer = new ResizeObserver(() => {
      const r = props.box.getBoundingClientRect();
      setSize({ width: r.width, height: r.height, dpr: devicePixelRatio });
    });
    observer.observe(props.box);
    levelsOf.set(id, (message) => setRanges((v) => ({ ...v, [message.layer]: message })));

    // The magnifier: asked of the worker once a frame at most, as the pointer moves.
    let at: { x: number; y: number; finger?: boolean } | null = null;
    let frame = 0;
    hovers.set(id, (layers) => setCell(layers.length && at ? { layers, ...at } : null));
    const move = (e: PointerEvent) => {
      if (e.pointerType === 'touch' || !settings().lens) return;
      const r = props.box.getBoundingClientRect();
      at = { x: e.clientX - r.left, y: e.clientY - r.top };
      frame ||= requestAnimationFrame(() => {
        frame = 0;
        if (at) post({ t: 'hover', id, x: at.x, y: at.y, grid: settings().lensGrid });
      });
    };
    const leave = (e: PointerEvent) => {
      // A finger lifted can leave its crosshair standing: the lens goes with the crosshair, below.
      if (e.pointerType === 'touch') return;
      at = null;
      setCell(null);
    };
    // A finger's crosshair (a hold, then a drag) asks for the lens as the mouse does.
    let fingered = false;
    createEffect(() => {
      const f = own.finger;
      if (f && settings().lens) {
        fingered = true;
        at = { x: f.x, y: f.y, finger: true };
        frame ||= requestAnimationFrame(() => {
          frame = 0;
          if (at) post({ t: 'hover', id, x: at.x, y: at.y, grid: settings().lensGrid });
        });
      } else if (fingered) {
        fingered = false;
        at = null;
        setCell(null);
      }
    });
    props.box.addEventListener('pointermove', move, { passive: true });
    props.box.addEventListener('pointerleave', leave);
    onCleanup(() => {
      observer.disconnect();
      cancelAnimationFrame(frame);
      props.box.removeEventListener('pointermove', move);
      props.box.removeEventListener('pointerleave', leave);
      hovers.delete(id);
      levelsOf.delete(id);
    });
  });

  // The other exchanges' markets of this coin, as the catalogue lists them, for Aggregate.
  const [products, setProducts] = createSignal<readonly Product[]>();
  void catalog().then((c) => setProducts(c.products), () => undefined);
  /** Every venue with a book, and the chart's coin's market there, where it is listed. */
  const listed = createMemo(() => {
    const own = parseMarket(props.market);
    if (!own || own.venue === 'index') return [];
    const catalogued = products();
    if (!catalogued) {
      // These Binance pairs use the same symbol on Spot and Perpetuals and can stream directly.
      const venues: Venue[] = [own.venue];
      if (/^(BTC|ETH|SOL)USDT$/.test(own.symbol)) {
        if (own.venue === 'binance-perp') venues.push('binance-spot');
        else if (own.venue === 'binance-spot') venues.push('binance-perp');
      }
      return venues.map((venue) => ({ venue, market: `${venue}:${own.symbol}` }));
    }
    const quote = catalogued.find((product) => product.market === props.market)?.quote;
    // Order books share the chart's price axis without currency conversion.
    const dollars = quote !== undefined && DOLLAR_QUOTES.test(quote);
    const compatible = quote ? catalogued.filter((product) => product.quote === quote || (dollars && DOLLAR_QUOTES.test(product.quote))) : catalogued;
    return VENUES.flatMap((venue) => {
      const market = venue === own.venue ? props.market : resolveOther(venue, props.market, compatible);
      return market ? [{ venue, market }] : [];
    });
  });
  const chosen = createMemo(() => {
    const { exchanges, mode } = settings();
    if (exchanges !== 'auto') return new Set(exchanges.split(',').filter(Boolean));
    if (mode === 'combined' || props.market.endsWith('_TESTNET')) return new Set<string>();
    return new Set(listed().filter((v) => !v.market.endsWith('_TESTNET')).map((v) => v.venue));
  });
  /** The books summed: the chart's own, then the others chosen, as the catalogue names them. */
  const markets = createMemo(
    () => [props.market, ...listed().filter((v) => v.market !== props.market && chosen().has(v.venue)).map((v) => v.market)],
    undefined,
    { equals: (a, b) => a.join() === b.join() },
  );
  const toggle = (venues: readonly string[], on: boolean) => {
    const next = new Set(chosen());
    for (const v of venues) if (on) next.add(v); else next.delete(v);
    change({ exchanges: [...next].join(',') });
  };
  const layerOrder = (): readonly HeatLayer[] => {
    const own = heatKind(props.market);
    return settings().mode === 'combined' ? ['combined'] : own === 'spot' ? HEAT_KINDS : ['perp', 'spot'];
  };
  const groups = {} as Record<HeatLayer, () => readonly string[]>;
  const priceRange = (layer: HeatLayer) => heatScale(settings(), layer).priceRange;
  for (const layer of ['combined', ...HEAT_KINDS] as const) {
    const group = createMemo(
      () => !layerOrder().includes(layer) ? [] : markets().filter((market) => layer === 'combined' || heatKind(market) === layer),
      undefined,
      { equals: (a, b) => tapeKey(a) === tapeKey(b) },
    );
    groups[layer] = group;
    const range = createMemo(() => priceRange(layer));
    createEffect(() => {
      const books = group();
      if (books.length) onCleanup(record(books, range()));
    });
  }
  const layerTape = (layer: HeatLayer) => tapeKey(groups[layer](), priceRange(layer));
  const visible = (layer: HeatLayer) => layer === 'combined' || settings().sources[layer].visible;
  const setSourceVisible = (kind: (typeof HEAT_KINDS)[number], visible: boolean) => {
    const { sources } = settings();
    change({ sources: { ...sources, [kind]: { ...sources[kind], visible } } });
  };
  const scaleLayers = () => settings().mode === 'split' ? HEAT_KINDS : ['combined'] as const;
  const levels = (layer: HeatLayer): HeatLevels | undefined => {
    const message = ranges()[layer];
    return message?.market === layerTape(layer) ? message.levels : undefined;
  };
  // Kept in this browser as long as Settings, General keeps footprints.
  createEffect(() => post({ t: 'keep', ...recorderSettings() }));
  // The background is the heatmap's to paint under a see-through chart; a theme change reaches both.
  createEffect(() => send({ t: 'heat', id, bg: `${hex(props.background)}00` }));
  /** A light chart takes the heatmap's light colours: the faint end fades into the white. */
  const light = () => isLight(hex(props.background));
  const colors = (layer: HeatLayer) => colormap(heatScale(settings(), layer).colormap, light());
  /** The candles' colours, as the chart's theme has them now. */
  const candle = (name: 'bull' | 'bear') => doc.theme[name] ?? CHART_THEME.find((t) => t.name === name)?.value ?? (name === 'bull' ? '#a4c588' : '#d97161');
  /** The book now's colours, bids then asks: the candles' unless chosen. */
  const sides = (): [string, string] => [settings().bidColor || candle('bear'), settings().askColor || candle('bull')];
  /** Bids' and asks' ramps, for the two sides apart: dark to their colour to near white. */
  const sideColors = createMemo(() => sides().map((c) => rampOf(sideStops(hex(c)), light())));
  const layers = createMemo(() => layerOrder().flatMap((layer) => {
    const markets = groups[layer]();
    if (!markets.length) return [];
    const palette = colors(layer);
    const { min, max } = heatScale(settings(), layer);
    return [{
      layer, market: layerTape(layer), visible: visible(layer), min, max,
      lut: words([...palette, ...sideColors()[0]!, ...sideColors()[1]!]), colors: palette.map(css),
    }];
  }));
  createEffect(() => post({ t: 'set', id, layers: layers(), settings: settings(), sides: sides(), bg: props.background, barMs: props.barMs, ...size() }));
  createEffect(() => {
    layers();
    setCell(null);
  });

  onCleanup(() => {
    send({ t: 'heat', id, port: null, bg: props.background });
    post({ t: 'drop', id });
    canvas.remove();
  });

  const unit = (v: number) => {
    const s = settings();
    const n = s.compact ? short(v) : Math.round(v).toLocaleString('en-US');
    return s.quote ? `$${n}` : n;
  };
  const volumeUnit = (layer: HeatLayer, quote = settings().quote) => {
    const market = groups[layer]()[0];
    const product = products()?.find((p) => p.market === market);
    if (product) return quote ? product.quote : product.base;
    const pair = /^[^:]+:(BTC|ETH|SOL)(USDT)$/.exec(market ?? '');
    return pair?.[quote ? 2 : 1] ?? (quote ? tl('Quote currency') : tl('Coins'));
  };
  const boundValue = (layer: HeatLayer, bound: Bound) => heatScale(settings(), layer)[bound] || levels(layer)?.[bound] || 0;
  const gradient = (name: string) => `linear-gradient(90deg, ${colormap(name, light()).filter((_, i) => i % 51 === 0).map(css).join(', ')})`;
  const ramp = (layer: HeatLayer) => gradient(heatScale(settings(), layer).colormap);

  /** The slider's ends: the least and most held, widened to the range in use. */
  const span = (layer: HeatLayer) => {
    const l = levels(layer);
    if (!l || !(l.most > 0)) return null;
    const lo = Math.max(l.least, l.most / 1e4, 1e-9);
    return { lo: Math.min(lo, l.min || lo), hi: Math.max(l.most, l.max) };
  };
  const adjust = (layer: HeatLayer, which: Bound, value: number) => {
    const l = levels(layer);
    if (!l) return;
    const other = which === 'min' ? l.max : l.min;
    const bounded = which === 'min' ? Math.min(value, other * 0.98) : Math.max(value, other * 1.02);
    changeScale(layer, { [which]: Number(bounded.toPrecision(3)) });
  };
  const drag = (layer: HeatLayer, which: Bound, e: PointerEvent) => {
    const track = (e.currentTarget as HTMLElement).parentElement!;
    const sp = span(layer);
    if (!sp) return;
    e.preventDefault();
    const moveTo = (ev: PointerEvent) => {
      const r = track.getBoundingClientRect();
      const p = Math.min(1, Math.max(0, (ev.clientX - r.left) / r.width));
      adjust(layer, which, fromPos(p, sp.lo, sp.hi));
    };
    pointerDrag(moveTo);
    moveTo(e);
  };
  const resetRange = (layer: HeatLayer) => {
    if (layer === 'combined') change({ min: 0, max: 0, gamma: HEAT_DEFAULTS.gamma });
    else changeScale(layer, { min: 0, max: 0 });
  };

  const BoundInput = (p: { layer: HeatLayer; which: Bound; inline?: boolean }) => {
    const [editing, setEditing] = createSignal(false);
    const amount = () => boundValue(p.layer, p.which);
    const display = () => amount() > 0 ? short(amount()) : '';
    const label = () => `${tl(layerName[p.layer])} · ${tl(BOUND_LABEL[p.which])} (${volumeUnit(p.layer)})`;
    let initial = '';
    let dirty = false;
    const commit = (input: HTMLInputElement): boolean => {
      if (!dirty) return true;
      const value = parseHeatBound(input.value);
      const other = heatScale(settings(), p.layer)[p.which === 'min' ? 'max' : 'min'];
      if (value === null) input.setCustomValidity(tl('Enter a non-negative amount, for example 650K or 6.2M.'));
      else if (value > 0 && other > 0 && (p.which === 'min' ? value >= other : value <= other)) {
        input.setCustomValidity(tl('The minimum must be lower than the maximum.'));
      } else {
        changeScale(p.layer, { [p.which]: value });
        return true;
      }
      return false;
    };
    return (
      <input
        class="heat-num"
        classList={{ 'heatbar-bound': p.inline }}
        type="text"
        aria-label={label()}
        aria-description={tl('Type an amount such as 650K or 6.2M. Clear the field for Auto.')}
        placeholder={p.inline ? '–' : tl('Auto')}
        value={editing() ? initial : display()}
        spellcheck={false}
        onFocus={(e) => {
          dirty = false;
          initial = amount() > 0 ? String(amount()) : '';
          setEditing(true);
          e.currentTarget.select();
        }}
        onInput={(e) => {
          dirty = true;
          e.currentTarget.setCustomValidity('');
        }}
        onBlur={(e) => {
          const input = e.currentTarget;
          if (editing()) commit(input);
          input.setCustomValidity('');
          setEditing(false);
          input.value = display();
        }}
        onKeyDown={(e) => {
          if (e.key !== 'Enter' && e.key !== 'Escape') return;
          e.preventDefault();
          e.stopPropagation();
          const input = e.currentTarget;
          if (e.key === 'Enter' && !commit(input)) {
            input.reportValidity();
            return;
          }
          setEditing(false);
          input.blur();
        }}
      />
    );
  };

  const Slider = (p: { layer: HeatLayer }) => (
    <Show when={span(p.layer)} fallback={<span class="heat-ramp wide" style={{ background: ramp(p.layer) }} />}>
      {(sp) => (
        <span class="heat-slider" data-tip="Below the minimum stays background. The maximum reaches the brightest colour.">
          <span class="heat-track">
            <span class="heat-scale-ramp" style={{
              background: ramp(p.layer),
              left: `${toPos(levels(p.layer)?.min ?? 0, sp().lo, sp().hi) * 100}%`,
              right: `${(1 - toPos(levels(p.layer)?.max ?? 0, sp().lo, sp().hi)) * 100}%`,
            }} />
            <For each={['min', 'max'] as const}>
              {(which) => {
                const value = () => levels(p.layer)?.[which] ?? 0;
                const position = () => toPos(value(), sp().lo, sp().hi);
                return (
                  <button
                    class="heat-handle"
                    type="button"
                    role="slider"
                    aria-label={`${tl(layerName[p.layer])} · ${tl(which === 'min' ? 'Minimum' : 'Maximum')}`}
                    aria-valuemin={sp().lo}
                    aria-valuemax={sp().hi}
                    aria-valuenow={value()}
                    aria-valuetext={unit(value())}
                    style={{ left: `${position() * 100}%` }}
                    onPointerDown={(e) => drag(p.layer, which, e)}
                    onKeyDown={(e) => {
                      const step = e.key === 'ArrowLeft' || e.key === 'ArrowDown' ? -0.02 : e.key === 'ArrowRight' || e.key === 'ArrowUp' ? 0.02 : 0;
                      if (!step) return;
                      e.preventDefault();
                      adjust(p.layer, which, fromPos(Math.min(1, Math.max(0, position() + step)), sp().lo, sp().hi));
                    }}
                  />
                );
              }}
            </For>
          </span>
        </span>
      )}
    </Show>
  );
  const Swatches = (p: { layer: HeatLayer }) => (
    <div class="heat-maps" role="group" aria-label={tl('Colormap')}>
      <For each={Object.entries(COLORMAPS)}>
        {([key, c]) => (
          <button
            class="heat-swatch"
            classList={{ on: heatScale(settings(), p.layer).colormap === key }}
            aria-pressed={heatScale(settings(), p.layer).colormap === key}
            aria-label={c.name}
            data-tip={c.name}
            style={{ background: gradient(key) }}
            onClick={() => changeScale(p.layer, { colormap: key })}
          />
        )}
      </For>
    </div>
  );
  const Bounds = (p: { layer: HeatLayer }) => (
    <For each={['min', 'max'] as const}>
      {(which) => (
        <label class="heat-row">
          <span class="dim">{tl(BOUND_LABEL[which])}</span>
          <BoundInput layer={p.layer} which={which} />
        </label>
      )}
    </For>
  );

  const Choice = <T extends string | number | boolean>(p: { label: string; value: T; options: readonly (readonly [T, string])[]; set: (v: T) => void; tip?: string }) => (
    <div class="heat-row" data-tip={p.tip}>
      <span class="dim">{tl(p.label)}</span>
      <Segmented label={tl(p.label)} items={p.options.map(([id, label]) => ({ id, label: tl(label) }))} value={p.value} onChange={p.set} />
    </div>
  );
  const PriceRange = (p: { layer: HeatLayer }) => (
    <Choice
      label="Price range"
      value={priceRange(p.layer)}
      options={[['standard', 'Standard'], ['wide', 'Wide']] as const}
      set={(priceRange) => changeScale(p.layer, { priceRange })}
      tip="Wide records a larger span with coarser price rows. Any available server history is grouped into the same rows."
    />
  );
  const Scale = (p: { layer: HeatLayer }) => {
    const rowSize = () => (levels(p.layer)?.priceStep ?? 0) * (settings().resolution === 'sd' ? 4 : 1);
    return (
      <div class="heat-scale-settings">
        <Swatches layer={p.layer} />
        <div class="heat-row heat-scale">
          <span class="dim">{tl('Intensity')}</span>
          <Slider layer={p.layer} />
          <button class="tb" classList={{ on: !heatScale(settings(), p.layer).min && !heatScale(settings(), p.layer).max }} onClick={() => resetRange(p.layer)}>{tl('Auto')}</button>
        </div>
        <div class="heat-bounds">
          <Bounds layer={p.layer} />
          <span class="dim heat-bounds-unit">{volumeUnit(p.layer)}</span>
        </div>
        <p class="dim">
          {rowSize() > 0 ? tlf('Volume per price row ({0} {1})', formatPrice(rowSize(), Math.min(10, decimalsOf(rowSize()))), volumeUnit(p.layer, true)) : tl('Volume per price row.')}
        </p>
        <PriceRange layer={p.layer} />
      </div>
    );
  };
  const onOff = [
    [true, 'On'],
    [false, 'Off'],
  ] as const;

  return (
    <>
      <Show when={settings().toolbar}>
        <div class="heatbar" role="group" aria-label={tl('Heatmap scales')} onPointerDown={(e) => e.stopPropagation()}>
          <div class="heatbar-scales" classList={{ 'heatbar-split': settings().mode === 'split' }}>
            <For each={scaleLayers()}>
              {(layer) => (
                <div class="heatbar-scale" classList={{ 'heatbar-hidden': !visible(layer) }}>
                  {layer !== 'combined' && <Switch on={visible(layer)} label={tl(layerName[layer])} onChange={(on) => setSourceVisible(layer, on)} />}
                  <b>{tl(layerName[layer])}</b>
                  <BoundInput layer={layer} which="min" inline />
                  <Slider layer={layer} />
                  <BoundInput layer={layer} which="max" inline />
                  <span class="dim heatbar-unit">{volumeUnit(layer)}</span>
                  <button class="iconbtn" aria-label={`${tl(layerName[layer])} · ${tl('Reset intensity range')}`} data-tip="Reset intensity range" onClick={() => resetRange(layer)}>
                    <Icon name="reset" size={12} />
                  </button>
                </div>
              )}
            </For>
          </div>
          <button class="iconbtn" classList={{ on: open() }} aria-label={tl('Heatmap settings')} data-tip="Heatmap settings" onClick={() => setOpen((v) => !v)}>
            <Icon name="settings" size={13} />
          </button>
        </div>
      </Show>
        <Show when={props.menu && anchor()}>
          {(at) => (
          <div ref={menu} class="heatmenu" style={{ left: `${Math.max(8, Math.min(at().left, innerWidth - 388))}px`, top: `${at().top}px` }} onPointerDown={(e) => e.stopPropagation()}>
            <div class="heat-row heat-head">
              <b>{tl('Heatmap')}</b>
              <Switch on label={tl('Turn the heatmap off')} onChange={() => props.onClose()} />
              <button class="iconbtn heat-x" aria-label={tl('Close the settings')} onClick={() => setOpen(false)}>
                <Icon name="close" size={12} />
              </button>
            </div>
            <div class="heat-row">
              <Tabs<ReturnType<typeof tab>>
                class="heat-tabs"
                label={tl('Heatmap settings')}
                items={[
                  { id: 'general', label: tl('General') },
                  ...(settings().mode === 'split' ? [
                    { id: 'spot', label: tl('Spot') },
                    { id: 'perp', label: tl('Perps') },
                  ] as const : []),
                  { id: 'interaction', label: tl('Interaction') },
                  { id: 'aggregate', label: `${tl('Aggregate')}${markets().length > 1 ? ` ${markets().length}` : ''}` },
                ]}
                value={tab()}
                onChange={setTab}
              />
            </div>
            <Show when={tab() === 'general'}>
              <Choice label="Resolution" value={settings().resolution} options={[['hd', 'HD'], ['sd', 'SD']] as const} set={(resolution) => change({ resolution })} tip="HD: a cell a row of the book, for lower timeframes. SD: four rows a cell, for higher ones" />
              <Choice
                label="Display"
                value={settings().mode}
                options={[['split', 'Spot / Perpetuals'], ['combined', 'Combined']] as const}
                set={(mode) => change({ mode })}
              />
              <div class="heat-row heat-head">
                <span>{tl('Show scales on chart')}</span>
                <Switch on={settings().toolbar} label={tl('Show scales on chart')} onChange={(toolbar) => change({ toolbar })} />
              </div>
              <Show when={settings().mode === 'combined'}>
                <Scale layer="combined" />
              </Show>
              <Choice label="Auto range" value={settings().sensitivity} options={[['high', 'More'], ['med', 'Some'], ['low', 'Walls']] as const} set={(sensitivity) => change({ sensitivity })} tip="How much lights up where the range is left to the book: used while Minimum or Maximum is empty" />
              <div class="heat-row">
                <span class="dim">Gamma</span>
                <input type="range" min="0.2" max="3" step="0.05" value={settings().gamma} onInput={(e) => change({ gamma: Number(e.currentTarget.value) })} />
                <span class="num">{settings().gamma.toFixed(2)}</span>
              </div>
              <div class="heat-row">
                <span class="dim">{tl('Opacity')}</span>
                <input type="range" min="0.1" max="1" step="0.05" value={settings().opacity} onInput={(e) => change({ opacity: Number(e.currentTarget.value) })} />
                <span class="num">{Math.round(settings().opacity * 100)}%</span>
              </div>
              <div class="heat-row heat-head" data-tip="Show the current order book and cumulative depth at the right edge.">
                <span>{tl('Book now')}</span>
                <Switch on={settings().show === 'both'} label={tl('Book now')} onChange={(on) => change({ show: on ? 'both' : 'heat' })} />
              </div>
              <Choice label="Extend latest" value={settings().extend} options={[['off', 'Off'], ['viewport', 'Viewport'], ['bars', 'Fixed bars']] as const} set={(extend) => change({ extend })} tip="Extend the latest order-book sample to the right. Past levels come from recorded order-book history." />
              <Show when={settings().extend === 'bars'}>
                <div class="heat-row">
                  <span class="dim">{tl('Extension bars')}</span>
                  <input aria-label={tl('Extension bars')} class="heat-num" type="number" min="1" max="500" value={settings().extendBars} onChange={(e) => change({ extendBars: Math.min(500, Math.max(1, Math.round(Number(e.currentTarget.value) || 1))) })} />
                </div>
              </Show>
              <Choice
                label="Book sides"
                value={settings().mode === 'split' && settings().sides === 'apart' ? 'together' : settings().sides}
                options={settings().mode === 'split' ? [['together', 'Together'], ['bids', 'Bids'], ['asks', 'Asks']] as const : [['together', 'Together'], ['apart', 'Apart'], ['bids', 'Bids'], ['asks', 'Asks']] as const}
                set={(sides) => change({ sides })}
              />
              <Show when={settings().show === 'both' || (settings().mode === 'combined' && settings().sides === 'apart')}>
                <div class="heat-row" data-tip="The book now's bids and asks: the candles' colours, following the theme, unless chosen here">
                  <span class="dim">{tl('Book colours')}</span>
                  <label class="heat-colour" data-tip="Bids' colour">
                    <input type="color" value={hex(sides()[0])} onInput={(e) => change({ bidColor: e.currentTarget.value })} />
                    <span class="dim">{tl('Bids')}</span>
                  </label>
                  <label class="heat-colour" data-tip="Asks' colour">
                    <input type="color" value={hex(sides()[1])} onInput={(e) => change({ askColor: e.currentTarget.value })} />
                    <span class="dim">{tl('Asks')}</span>
                  </label>
                  <Show when={settings().askColor || settings().bidColor}>
                    <button class="tb" data-tip="Back to the candles' colours" onClick={() => change({ askColor: '', bidColor: '' })}>
                      {tl('Candles')}
                    </button>
                  </Show>
                </div>
              </Show>
            </Show>
            <Show when={sourceTab()} keyed>
              {(kind) => (
                <section class="heat-source" role="tabpanel" aria-label={tl(layerName[kind])}>
                  <div class="heat-row heat-head">
                    <b>{tl(layerName[kind])}</b>
                    <Switch on={visible(kind)} label={tl(layerName[kind])} onChange={(on) => setSourceVisible(kind, on)} />
                  </div>
                  <Scale layer={kind} />
                  <Show when={!groups[kind]().length}>
                    <button class="tb heat-source-exchanges" onClick={() => setTab('aggregate')}>{tl('Select exchanges')}</button>
                  </Show>
                </section>
              )}
            </Show>
            <Show when={tab() === 'interaction'}>
              <Choice label="Cell values" value={settings().cellValues} options={onOff} set={(cellValues) => change({ cellValues })} tip="Each cell's size written in it, where it is drawn big enough" />
              <Choice label="Compact" value={settings().compact} options={onOff} set={(compact) => change({ compact })} tip="Sizes short: 1.2K" />
              <Choice label="Quote values" value={settings().quote} options={onOff} set={(quote) => change({ quote })} tip="Sizes in the quote currency rather than the coin" />
              <Choice label="Zoom tooltip" value={settings().lens} options={onOff} set={(lens) => change({ lens })} tip="A magnifier on the cells under the pointer" />
              <Choice label="Lens grid" value={settings().lensGrid} options={[[3, '3×3'], [5, '5×5']] as const} set={(lensGrid) => change({ lensGrid })} />
            </Show>
            <Show when={tab() === 'aggregate'}>
              <p class="dim heat-note">{tl('Choose additional order books for this market. In split mode, books of the same type share a scale.')}</p>
              <For each={HEAT_KINDS}>
                {(kind) => {
                  const venues = () => listed().filter((v) => v.venue.endsWith(kind));
                  const others = () => venues().filter((v) => v.market !== props.market).map((v) => v.venue);
                  const all = () => others().length > 0 && others().every((v) => chosen().has(v));
                  return (
                    <Show when={venues().length > 0}>
                      <div class="heat-row heat-group">
                        <b>{tl(layerName[kind])}</b>
                        <button class="tb" classList={{ on: all() }} disabled={others().length === 0} onClick={() => toggle(others(), !all())}>
                          {tl('All')}
                        </button>
                      </div>
                      <div class="heat-venues">
                        <For each={venues()}>
                          {(v) => {
                            const own = () => v.market === props.market;
                            return (
                              <label class="heat-venue" classList={{ on: own() || chosen().has(v.venue) }}>
                                <input type="checkbox" checked={own() || chosen().has(v.venue)} disabled={own()} onChange={(e) => toggle([v.venue], e.currentTarget.checked)} />
                                <span>{venueLabel(v.market)}</span>
                                <Show when={own()}>
                                  <span class="dim">{tl('current')}</span>
                                </Show>
                              </label>
                            );
                          }}
                        </For>
                      </div>
                    </Show>
                  );
                }}
              </For>
            </Show>
          </div>
          )}
        </Show>
      <Show when={cell()}>
        {(c) => {
          const h = () => c().layers[0]!;
          const n = () => h().times.length;
          const width = () => (n() === 5 ? 340 : 252);
          const left = () => Math.min(c().x + 16, props.box.clientWidth - width() - 8);
          const tall = () => (n() === 5 ? 230 : 176) + (c().layers.length > 1 ? 18 : 0);
          // Under a finger it opens above it, where the hand does not cover it.
          const top = () => Math.max(4, Math.min(c().finger && c().y - tall() - 40 >= 4 ? c().y - tall() - 40 : c().y + (c().finger ? 40 : 16), props.box.clientHeight - tall()));
          const mid = () => Math.floor(n() / 2);
          const away = () => (h().mid > 0 ? ((h().prices[mid()]! + h().step / 2) / h().mid - 1) * 100 : 0);
          const digits = () => decimalsOf(h().step);
          return (
            <div class="heat-lens" style={{ left: `${left()}px`, top: `${top()}px`, width: `${width()}px` }}>
              <div class="heat-lens-head">
                <b>{h().layer !== 'combined' && `${tl(layerName[h().layer])} · `}{formatClock(h().times[mid()]!).slice(0, 8)}</b>
                <span class="dim">
                  {formatPrice(h().prices[mid()]!, digits())} – {formatPrice(h().prices[mid()]! + h().step, digits())} · {tlf('{0} a column', h().span >= 60_000 ? `${Math.round(h().span / 60_000)} min` : `${h().span / 1000} s`)}
                </span>
              </div>
              <div class="heat-grid" style={{ 'grid-template-columns': `auto repeat(${n()}, 1fr)` }}>
                <span />
                <For each={h().times}>{(t, i) => <span class="dim" classList={{ mid: i() === mid() }}>{formatClock(t).slice(0, h().span >= 60_000 ? 5 : 8)}</span>}</For>
                <For each={h().cells}>
                  {(row, r) => (
                    <>
                      <span class="dim price">{formatPrice(h().prices[r()]!, digits())}</span>
                      <For each={row}>
                        {(v, i) => {
                          const shade = h().shades[r()]![i()]!;
                          // Apart, a bid's colour is from the bids' ramp and an ask's (256 on) from the asks'.
                          const apart = h().layer === 'combined' && settings().sides === 'apart';
                          const s = shade % 256;
                          const colour = shade < 0 ? undefined : css((apart ? sideColors()[shade >= 256 ? 1 : 0]! : colors(h().layer))[s]!);
                          return (
                            <span class="heat-cell" classList={{ mid: r() === mid() && i() === mid(), lit: s > 170 }} style={{ background: colour }}>
                              {v > 0 ? unit(v) : '·'}
                            </span>
                          );
                        }}
                      </For>
                    </>
                  )}
                </For>
              </div>
              <div class="heat-lens-foot">
                <For each={c().layers}>
                  {(layer) => {
                    const value = () => layer.cells[mid()]![mid()]!;
                    return (
                      <>
                        <span class="dim">{tl(layer.layer === 'combined' ? 'Resting here' : layerName[layer.layer])}</span>
                        <b>{value() > 0 ? unit(value()) : tl('none')}</b>
                      </>
                    );
                  }}
                </For>
                <span class="dim">{tl('From the price')}</span>
                <b classList={{ up: away() > 0, down: away() < 0 }}>
                  {away() > 0 ? '+' : ''}
                  {away().toFixed(2)}%
                </b>
              </div>
            </div>
          );
        }}
      </Show>
    </>
  );
}
