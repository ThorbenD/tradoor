/**
 * The order book heatmap's worker: a canvas of its own under each chart that
 * shows one. Everything is worked out in Rust (crates/heatmap-wasm): the
 * samples held a market, the levels, each cell's colour, where the picture
 * lands on the chart, the book now and the magnifier's cells. Here are only
 * what Rust cannot reach: the canvases, the browser's database, the messages.
 *
 * A chart keeps the samples as a picture, a pixel a cell: a column is
 * coloured once, when it comes, and a frame is then a stretched copy of the
 * picture, however much is held. A chart's view comes straight from its
 * engine worker over a port after each frame it draws, and is drawn at once,
 * in step with it.
 */
import heatUrl from '../wasm/heatmap/heatmap.wasm?url';
import { COLUMNS, columnWidth, heatArchive, ROWS, SAMPLE_MS, short, type HeatLayer, type HeatSettings } from '../lib/heatmap';
import { deflate, HOUR_COLUMNS, inflate, loadHours, saveHour, storedGrid } from './heat-store';
import { historyRepairFrom, readServerHistory } from './heat-history';
import { drawHeatStrips } from './heat-rows';
import { loadWasm } from '../lib/wasm-load';

/** Rows of a chart's picture (HEIGHT in the Rust). */
const HEIGHT = ROWS * 2;
// Paint calls are synchronous, so all charts can share the downsampling canvas.
const downsample = new OffscreenCanvas(1, 1).getContext('2d')!;
/** The time axis under the price pane, as the engine draws it. */
const TIME_AXIS = 22;

export type HeatIn =
  | { t: 'chart'; id: string; canvas: OffscreenCanvas; port: MessagePort }
  | { t: 'set'; id: string; layers: HeatLayerStyle[]; settings: HeatSettings; sides: [string, string]; bg: string; light: boolean; barMs: number; width: number; height: number; dpr: number }
  | { t: 'drop'; id: string }
  | { t: 'col'; market: string; time: number; step: number; mid: number; base: number; sizes: Float32Array; bid: number; reach?: [number, number] }
  | { t: 'hover'; id: string; x: number; y: number; grid: number }
  | { t: 'resume' }
  | { t: 'keep'; on: boolean; days: number };

interface HeatLayerStyle {
  layer: HeatLayer;
  market: string;
  visible: boolean;
  min: number;
  max: number;
  /** The colormap, then bids' and asks' ramps, 256 colours each. */
  lut: Uint32Array;
  colors: string[];
}

export interface HeatHover {
  layer: HeatLayer;
  /** The columns shown, oldest first, and how long each covers. */
  times: number[];
  span: number;
  /** The rows' low prices, highest first, and their height. */
  prices: number[];
  step: number;
  /** `cells[row][column]`, sizes in the chart's unit, and their colours (-1: none; bids and asks apart, an ask's 256 on, in the asks' ramp). */
  cells: number[][];
  shades: number[][];
  /** The price when the middle column was taken. */
  mid: number;
}

/** The intensity range in use and the one worked out, and the least and most held, for the slider. */
export interface HeatLevels {
  min: number;
  max: number;
  autoMin: number;
  autoMax: number;
  least: number;
  most: number;
  priceStep: number;
  rows: number;
}

export type HeatOut =
  | { t: 'hover'; id: string; cells: HeatHover[] }
  | { t: 'levels'; id: string; layer: HeatLayer; market: string; levels: HeatLevels }
  | { t: 'steps'; steps: Map<string, number> };

interface Heat {
  memory: WebAssembly.Memory;
  heat_input(): number;
  heat_lut(): number;
  heat_scratch(): number;
  heat_out(): number;
  tape_new(ms: number): number;
  heat_bytes(len: number): number;
  heat_bytes_at(): number;
  tape_history_in(id: number, len: number, step: number, replace: number, target: number, closedBefore: number): number;
  tape_free(id: number): void;
  tape_align(id: number, step: number): void;
  tape_put(id: number, time: number, step: number, base: number, mid: number, bid: number): void;
  tape_newest(id: number): number;
  tape_step(id: number): number;
  tape_pack(id: number, k0: number, n: number): number;
  tape_fine_in(id: number, len: number, step: number, over: number, target: number): number;
  chart_new(tape: number): number;
  chart_free(id: number): void;
  chart_set(id: number, tape: number, min: number, max: number, gamma: number, usd: number, group: number, sensitivity: number, sides: number): void;
  chart_view(id: number, from: number, room: number, t0: number, tn: number, p0: number, p500: number, p1000: number, w: number, foot: number, barMs: number, extend: number, dpr: number): number;
  chart_rebuild(id: number): void;
  chart_sync(id: number): number;
  chart_publish(id: number): number;
  chart_read(id: number, op: number, a?: number, b?: number, n?: number): number;
}

const loading = loadWasm<Heat>(heatUrl);
let x: Heat | null = null;
/** Views of the module's memory, made afresh each time: one goes stale when the memory grows. */
const f64 = (ptr: number, n: number) => new Float64Array(x!.memory.buffer, ptr, n);
function putPixels(ctx: OffscreenCanvasRenderingContext2D, n: number, at: number): void {
  const rgba = new Uint8ClampedArray(x!.memory.buffer, x!.heat_scratch(), n * HEIGHT * 4);
  ctx.putImageData(new ImageData(rgba, n, HEIGHT), at, 0);
}
const say = (m: HeatOut) => (self as unknown as Worker).postMessage(m);
// Operations of chart_read, in the same order as its WASM interface.
const enum ChartRead { Live, Levels, Strips, Cells, Profile, Hover, Reach }
const sensitivity = { high: 0, med: 1, low: 2 } as const;
const sides = { together: 0, apart: 1, bids: 2, asks: 3 } as const;

/** The markets the server records, and their rows' height: their history comes from it. */
const serverSteps = new Map<string, number>();
const publishSteps = () => say({ t: 'steps', steps: serverSteps });
const served = fetch('/api/heatmap/markets', { signal: AbortSignal.timeout(5_000) })
  .then((r) => (r.ok ? r.json() : { markets: [] }))
  .then((b: { markets?: { market: string; step: number }[] }) => {
    for (const { market, step } of b.markets ?? []) if (Number.isFinite(step) && step > 0) serverSteps.set(market, step);
  }).catch(() => {}).then(publishSteps);
const ownMarket = (market: string) => market.split('+')[0]!;

interface Tape {
  id: number;
  own: string;
  last: number;
  ready: boolean;
  reach?: [number, number];
  reload: () => void;
  repair: (now: number) => void;
}

/** A market's tapes in the module, by `market|width`. */
const tapes = new Map<string, Tape>();
const key = (market: string, ms: number) => `${market}|${ms}`;
/** Settings, General: whether this browser keeps the heatmap it records, and for how many days. */
let keeping = { on: true, days: 7 };
const DAY_COLUMNS = 86_400_000 / SAMPLE_MS;
/** Saves one after another, so an older one never lands over a newer. */
let saving: Promise<void> = Promise.resolve();

/** Bytes into the module's buffer: room first, then the view, as making room can grow the memory and leave a view made before it on the old. */
function bytesIn(bytes: Uint8Array): void {
  const at = x!.heat_bytes(bytes.length);
  new Uint8Array(x!.memory.buffer, at, bytes.length).set(bytes);
}

function rebuildTape(tape: number): void {
  for (const chart of charts.values()) chart.rebuild(tape);
}

/** A market's tape of columns `ms` wide, made with what this browser kept and what the server holds. */
function tapeOf(market: string, ms: number): Tape {
  const held = tapes.get(key(market, ms));
  if (held) return held;
  const tape = x!.tape_new(ms);
  const now = Date.now();
  const nowK = Math.floor(now / SAMPLE_MS);
  const alive = () => tapes.get(key(market, ms)) === entry;
  // The first market sets the grid even on a tape that sums several markets.
  const own = ownMarket(market);
  const server = market === own;
  let repairSequence = 0;
  const remote = async (since?: number) => {
    if (!server || !alive()) return;
    const archive = heatArchive(own, serverSteps);
    if (!archive) return;
    const closedBefore = Math.floor(Date.now() / ms);
    const to = closedBefore * ms - 1;
    const from = Math.max(to - COLUMNS * ms, since ?? 0);
    const sequence = since === undefined ? 0 : ++repairSequence;
    const url = `/api/heatmap?market=${encodeURIComponent(archive.market)}&from=${from}&to=${to}&every=${ms}`;
    const result = await readServerHistory(await fetch(url).catch(() => null));
    if (!result || !alive() || (sequence && sequence !== repairSequence)) return;
    const { step, bytes } = result;
    const current = serverSteps.get(archive.market);
    const changed = current !== step;
    if (changed && current !== archive.step) return;
    const target = step * (archive.target / archive.step);
    const replace = x!.tape_step(tape) !== target;
    bytesIn(bytes);
    const imported = x!.tape_history_in(tape, bytes.length, step, Number(replace), target, sequence ? closedBefore : 0);
    if (imported < 0) return;
    // Archive coverage is also a repair cursor before any live sample arrives.
    entry.last = Math.max(entry.last, to);
    if (!imported) return;
    if (changed) {
      // Only a fully decoded reply can update the sampler and other tapes.
      serverSteps.set(archive.market, step);
      publishSteps();
      for (const other of tapes.values()) {
        if (other.id === tape) continue;
        const grid = heatArchive(other.own, serverSteps);
        if (grid?.market !== archive.market || x!.tape_step(other.id) === grid.target) continue;
        x!.tape_align(other.id, grid.target);
        rebuildTape(other.id);
        other.reload();
      }
    }
    rebuildTape(tape);
  };
  let retry = 0;
  const repair = (at: number) => {
    if (!server || retry) return;
    const since = historyRepairFrom(at, ms, entry.last || now);
    if (since === undefined) return;
    void remote(since);
    // The file recorder writes fine samples once a minute.
    retry = setTimeout(() => {
      retry = 0;
      void remote(since);
    }, 65_000);
  };
  const entry: Tape = { id: tape, own, last: 0, ready: false, reload: remote, repair };
  tapes.set(key(market, ms), entry);
  void served.then(async () => {
    const since = Math.max(nowK - Math.round((COLUMNS * ms) / SAMPLE_MS) + 1, nowK - keeping.days * DAY_COLUMNS);
    const stored = await loadHours(market, Math.floor(since / HOUR_COLUMNS));
    if (!alive()) return;
    const step = heatArchive(own, serverSteps)?.target ?? (x!.tape_step(tape) || await storedGrid(stored));
    for (const hour of stored) {
      if (hour.step !== step) continue;
      const bytes = await inflate(hour.data).catch(() => null);
      if (!alive()) return;
      if (!bytes) continue;
      bytesIn(bytes);
      x!.tape_fine_in(tape, bytes.length, hour.step, 0, step);
    }
    if (!alive()) return;
    entry.ready = true;
    rebuildTape(tape);
    await remote();
  });
  return entry;
}

/**
 * The hour a column falls in, kept every 15 s and once more when the next
 * hour starts: packed in Rust, deflated here. Not for the markets the server
 * records (it keeps their 3 s columns a week itself), nor when Settings say not.
 */
function keep(market: string, { id: tape, ready }: Tape, k: number, before: number): void {
  if (!keeping.on || !ready || serverSteps.has(market)) return;
  const save = (h: number) => {
    const len = x!.tape_pack(tape, h * HOUR_COLUMNS, HOUR_COLUMNS);
    if (len === 0) return;
    const packed = new Uint8Array(x!.memory.buffer, x!.heat_bytes_at(), len).slice();
    const step = x!.tape_step(tape);
    saving = saving.then(async () => saveHour({ market, h, step, data: await deflate(packed) })).catch(() => {});
  };
  const h = Math.floor(k / HOUR_COLUMNS);
  if (before >= 0 && Math.floor(before / HOUR_COLUMNS) < h) save(Math.floor(before / HOUR_COLUMNS));
  if (k % 5 === 0 || k - before > 1) save(h);
}

class Layer {
  private readonly id = x!.chart_new(0);
  /** The picture: a pixel a cell, in a canvas, so a frame is a copy of it on the GPU. */
  private pctx: OffscreenCanvasRenderingContext2D | undefined;
  private staging: OffscreenCanvasRenderingContext2D | undefined;
  private readonly lctx = new OffscreenCanvas(1, HEIGHT).getContext('2d')!;
  private levelsKey = '';
  market = '';
  tape = -1;
  private css: string[] = [];
  private palette: string[] = [];

  constructor(readonly layer: HeatLayer) {}

  set(m: HeatLayerStyle, s: HeatSettings, barMs: number): void {
    tapeOf(m.market, SAMPLE_MS);
    const tape = tapeOf(m.market, columnWidth(barMs)).id;
    if (m.market !== this.market) {
      this.levelsKey = '';
      this.releasePicture();
    }
    this.market = m.market;
    this.tape = tape;
    this.palette = m.colors;
    new Uint32Array(x!.memory.buffer, x!.heat_lut(), 256 * 3).set(m.lut);
    const side = this.layer !== 'combined' && s.sides === 'apart' ? 'together' : s.sides;
    x!.chart_set(this.id, tape, m.min, m.max, s.gamma, s.quote ? 1 : 0, s.resolution === 'sd' ? 4 : 1, sensitivity[s.sensitivity], sides[side]);
  }

  rebuild(): void {
    x!.chart_rebuild(this.id);
  }

  prepare(view: number[], foot: number, barMs: number, extend: number, dpr: number, name: string, draw: () => void): boolean {
    const id = this.id;
    const [from, room, t0, tn, p0, p500, p1000, width] = view as [number, number, number, number, number, number, number, number];
    if (!x!.chart_view(id, from, room, t0, tn, p0, p500, p1000, width, foot, barMs, extend, dpr)) return false;
    // The columns closed since the last frame, coloured into the picture; the live one, as the book stands.
    const deadline = performance.now() + 4;
    for (;;) {
      const n = x!.chart_sync(id);
      const [at, fresh] = f64(x!.heat_out(), 2);
      if (fresh) {
        this.staging ??= new OffscreenCanvas(COLUMNS, HEIGHT).getContext('2d')!;
        this.staging.clearRect(0, 0, COLUMNS, HEIGHT);
      }
      if (n === 0) break;
      putPixels(this.staging ?? this.pctx!, n, at!);
      if (this.staging && performance.now() >= deadline) {
        draw();
        return !!this.pctx;
      }
    }
    if (!x!.chart_publish(id)) return !!this.pctx;
    if (this.staging) {
      this.releasePicture();
      this.pctx = this.staging;
      this.staging = undefined;
    }
    this.css = this.palette;
    if (x!.chart_read(id, ChartRead.Live)) putPixels(this.lctx, 1, 0);
    this.levels(name);
    return true;
  }

  paint(ctx: OffscreenCanvasRenderingContext2D, dpr: number): void {
    const n = x!.chart_read(this.id, ChartRead.Strips);
    drawHeatStrips(ctx, downsample, this.pctx!.canvas, this.lctx.canvas, f64(x!.heat_out(), n * 8), dpr);
  }

  /** The book now against the right edge: each cell a bar as long as its size in the heatmap's colours, and the depth summed out from the price, asks upward and bids downward, in the bull and bear colours. */
  book(ctx: OffscreenCanvasRenderingContext2D, view: number[], colors: [string, string]): void {
    const n = x!.chart_read(this.id, ChartRead.Profile);
    if (n === 0) return;
    const o = f64(x!.heat_out(), n * 7);
    const w = view[7]!;
    // Each bar in the heatmap's colour for its size: a wall stands out as it does on the heatmap.
    for (let i = 0; i < n * 7; i += 7) {
      const shade = o[i + 6]!;
      if (shade < 0) continue;
      ctx.fillStyle = this.css[shade]!;
      ctx.fillRect(o[i]!, o[i + 1]!, o[i + 2]!, o[i + 3]!);
    }
    // The depth summed out from the price: a curve through each cell's middle, from the right edge at the
    // price outward, shaded under — asks upward from the lowest, bids downward from the highest.
    // On an inverted scale (the top price below the foot's) asks lie under the price: each curve starts at the edge nearest it.
    const inverted = view[4]! < view[6]!;
    ctx.lineWidth = 1.25;
    ctx.lineJoin = 'round';
    for (const side of [1, 0]) {
      const curve = new Path2D();
      let start: number | undefined;
      let end = 0;
      for (let j = 0; j < n; j++) {
        const i = (side === 1 ? j : n - j - 1) * 7;
        if (o[i + 4] !== side) continue;
        const top = o[i + 1]!, h = o[i + 3]!;
        if (start === undefined) {
          start = (side === 1) !== inverted ? top + h : top;
          curve.moveTo(w, start);
        }
        end = top + h / 2;
        curve.lineTo(o[i + 5]!, end);
      }
      if (start === undefined) continue;
      const area = new Path2D(curve);
      area.lineTo(w, end);
      area.closePath();
      ctx.fillStyle = colors[side]!;
      ctx.globalAlpha = 0.22;
      ctx.fill(area);
      ctx.strokeStyle = colors[side]!;
      ctx.globalAlpha = 0.9;
      ctx.stroke(curve);
    }
    ctx.globalAlpha = 1;
  }

  /** Aggregated: the price interval with coverage from every live book. */
  reach(ctx: OffscreenCanvasRenderingContext2D): void {
    const r = tapes.get(key(this.market, SAMPLE_MS))?.reach;
    if (!r || !x!.chart_read(this.id, ChartRead.Reach, ...r)) return;
    const [top, bottom, w] = f64(x!.heat_out(), 3);
    ctx.save();
    ctx.setLineDash([3, 3]);
    ctx.lineWidth = 1;
    ctx.strokeStyle = 'rgba(200,200,200,0.55)';
    ctx.beginPath();
    for (const y of [top!, bottom!]) {
      const at = Math.round(y) + 0.5;
      ctx.moveTo(w! - Math.min(140, w! * 0.25), at);
      ctx.lineTo(w!, at);
    }
    ctx.stroke();
    ctx.restore();
  }

  /** Each cell's size written in it, where the cells are drawn big enough to hold it. */
  values(ctx: OffscreenCanvasRenderingContext2D, compact: boolean): void {
    const n = x!.chart_read(this.id, ChartRead.Cells, compact ? 30 : 44, 11);
    if (n === 0) return;
    const o = f64(x!.heat_out(), n * 6);
    ctx.font = '10px ui-monospace, monospace';
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    for (let i = 0; i < n * 6; i += 6) {
      const shade = o[i + 5]!;
      // Dark figures on the bright end of the colormap, light ones on the rest.
      ctx.fillStyle = shade > 170 ? '#111' : shade >= 0 ? '#eee' : '#8889';
      ctx.fillText(compact ? short(o[i + 4]!) : Math.round(o[i + 4]!).toLocaleString('en-US'), o[i]! + o[i + 2]! / 2, o[i + 1]! + o[i + 3]! / 2);
    }
  }

  /** The intensity range to the page, for its slider, when it changed. */
  private levels(name: string): void {
    x!.chart_read(this.id, ChartRead.Levels);
    const values = f64(x!.heat_out(), 8);
    const key = values.join();
    if (key === this.levelsKey) return;
    this.levelsKey = key;
    const [min, max, autoMin, autoMax, least, most, rows, priceStep] = values;
    const levels = { min: min!, max: max!, autoMin: autoMin!, autoMax: autoMax!, least: least!, most: most!, rows: rows!, priceStep: priceStep! };
    say({ t: 'levels', id: name, layer: this.layer, market: this.market, levels });
  }

  hover(px: number, py: number, size: number): HeatHover | null {
    if (!x!.chart_read(this.id, ChartRead.Hover, px, py, size)) return null;
    const n = size >= 5 ? 5 : 3;
    const o = Array.from(f64(x!.heat_out(), 3 * n * n + 2 * n + 3));
    const grid = (from: number) => Array.from({ length: n }, (_, r) => o.slice(from + r * n, from + r * n + n));
    return { layer: this.layer, times: o.slice(0, n), span: o[n]!, prices: o.slice(n + 1, 2 * n + 1), step: o[2 * n + 1]!, cells: grid(2 * n + 2), shades: grid(2 * n + 2 + n * n), mid: o[2 * n + 2 + 2 * n * n]! };
  }

  close(): void {
    x!.chart_free(this.id);
    // The picture's memory given back now, not whenever it is collected.
    this.releasePicture();
    this.lctx.canvas.width = 0;
    if (this.staging) this.staging.canvas.width = 0;
  }

  private releasePicture(): void {
    if (this.pctx) this.pctx.canvas.width = 0;
    this.pctx = undefined;
  }
}

class Chart {
  readonly layers = new Map<HeatLayer, Layer>();
  private readonly ctx: OffscreenCanvasRenderingContext2D;
  private options: Extract<HeatIn, { t: 'set' }> | null = null;
  private view: number[] | null = null;
  private viewKey = '';
  private frame = 0;
  private shown: Layer[] = [];

  constructor(private readonly canvas: OffscreenCanvas, private readonly port: MessagePort) {
    this.ctx = canvas.getContext('2d')!;
    port.onmessage = (e: MessageEvent<number[]>) => {
      const key = e.data.join();
      if (key === this.viewKey && !this.frame) return;
      this.viewKey = key;
      this.view = e.data;
      cancelAnimationFrame(this.frame);
      this.frame = 0;
      this.paint();
    };
  }

  set(m: Extract<HeatIn, { t: 'set' }>): void {
    this.options = m;
    for (const [kind, layer] of this.layers) {
      if (m.layers.some((s) => s.layer === kind)) continue;
      layer.close();
      this.layers.delete(kind);
    }
    for (const style of m.layers) {
      const layer = this.layers.get(style.layer) ?? new Layer(style.layer);
      layer.set(style, m.settings, m.barMs);
      this.layers.set(style.layer, layer);
    }
    this.draw();
  }

  rebuild(tape: number): void {
    for (const layer of this.layers.values()) {
      if (layer.tape !== tape) continue;
      layer.rebuild();
      this.draw();
    }
  }

  draw = (): void => {
    this.frame ||= requestAnimationFrame(() => {
      this.frame = 0;
      this.paint();
    });
  };

  private paint(): void {
    this.shown = [];
    if (!this.options) return;
    const { width, height, dpr, bg, light, settings: s, barMs, sides, layers, id } = this.options;
    const { ctx } = this;
    const [w, h] = [Math.round(width * dpr), Math.round(height * dpr)];
    if (w < 1 || h < 1) return;
    if (this.canvas.width !== w || this.canvas.height !== h) [this.canvas.width, this.canvas.height] = [w, h];
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, width, height);
    const v = this.view;
    if (!v) return;
    const foot = v[8] ?? height - TIME_AXIS;
    const extend = s.extend === 'viewport' ? -1 : s.extend === 'bars' ? s.extendBars : 0;
    for (const style of layers) {
      const layer = this.layers.get(style.layer)!;
      if (style.visible && layer.prepare(v, foot, barMs, extend, dpr, id, this.draw)) this.shown.push(layer);
    }
    const lead = this.shown[0];
    if (!lead) return;
    ctx.save();
    ctx.beginPath();
    ctx.rect(0, 0, v[7]!, foot);
    ctx.clip();
    // Draw the chart's own market last. Screen lets both books light up on dark charts.
    ctx.globalAlpha = s.opacity;
    for (let i = this.shown.length - 1; i >= 0; i--) {
      this.shown[i]!.paint(ctx, dpr);
      if (light) ctx.globalAlpha = s.opacity * 0.75;
      else ctx.globalCompositeOperation = 'screen';
    }
    ctx.globalAlpha = 1;
    ctx.globalCompositeOperation = 'source-over';
    if (s.cellValues) lead.values(ctx, s.compact);
    if (s.show === 'both') lead.book(ctx, v, sides);
    lead.reach(ctx);
    ctx.restore();
  }

  hover(px: number, py: number, size: number): HeatHover[] {
    return this.shown.flatMap((layer) => layer.hover(px, py, size) ?? []);
  }

  close(): void {
    cancelAnimationFrame(this.frame);
    this.port.close();
    for (const layer of this.layers.values()) layer.close();
  }
}

const charts = new Map<string, Chart>();

/** Give back tapes no chart or recorder uses. */
function freeTapes(): void {
  const fine = new Set<string>();
  const shown = new Set<number>();
  for (const chart of charts.values()) for (const layer of chart.layers.values()) {
    shown.add(layer.tape);
    fine.add(key(layer.market, SAMPLE_MS));
    fine.add(key(ownMarket(layer.market), SAMPLE_MS));
  }
  for (const [k, tape] of tapes) {
    if (fine.has(k) || shown.has(tape.id)) continue;
    x!.tape_free(tape.id);
    tapes.delete(k);
  }
}

function handle(m: HeatIn): void {
  if (m.t === 'chart') charts.set(m.id, new Chart(m.canvas, m.port));
  else if (m.t === 'drop') {
    charts.get(m.id)?.close();
    charts.delete(m.id);
    freeTapes();
  } else if (m.t === 'set') {
    charts.get(m.id)?.set(m);
    freeTapes();
  } else if (m.t === 'col') {
    const advertised = heatArchive(ownMarket(m.market), serverSteps)?.target;
    if (advertised !== undefined && advertised !== m.step) return;
    const fine = tapeOf(m.market, SAMPLE_MS);
    const before = x!.tape_newest(fine.id);
    new Float32Array(x!.memory.buffer, x!.heat_input(), ROWS).set(m.sizes.subarray(0, ROWS));
    // Into every width of it shown: a wider column takes its latest sample.
    for (const [k, tape] of tapes) if (k.startsWith(`${m.market}|`)) {
      tape.repair(m.time);
      tape.last = m.time;
      x!.tape_put(tape.id, m.time, m.step, m.base, m.mid, m.bid);
    }
    keep(m.market, fine, Math.floor(m.time / SAMPLE_MS), before);
    fine.reach = m.reach;
    for (const c of charts.values()) for (const layer of c.layers.values()) {
      if (layer.market === m.market) c.draw();
    }
  } else if (m.t === 'resume') {
    for (const tape of tapes.values()) tape.repair(Date.now());
  } else if (m.t === 'keep') {
    keeping = { on: m.on, days: m.days };
  } else if (m.t === 'hover') say({ t: 'hover', id: m.id, cells: charts.get(m.id)?.hover(m.x, m.y, m.grid) ?? [] });
}

// Messages wait for the module, in the order they came.
const queue: HeatIn[] = [];
self.onmessage = (e: MessageEvent<HeatIn>) => {
  if (x) handle(e.data);
  else queue.push(e.data);
};
void loading.then((heat) => {
  x = heat;
  for (const m of queue.splice(0)) handle(m);
});
