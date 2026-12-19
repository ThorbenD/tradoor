/**
 * The liquidation map: where the positions opened over the window would be
 * liquidated, price along the bottom, each exchange's share stacked in its
 * colour, longs below the price and shorts above. The curves are the running
 * totals out from the price: what a move to there would close out.
 *
 * An estimate, and said so on the panel: the server spreads each rise in open
 * interest over an assumed mix of leverage (bins/server/src/liq_map.rs).
 */
import { createEffect, createMemo, createSignal, For, onCleanup, Show } from 'solid-js';
import { api, catalog, type LiqMap } from '../lib/api';
import { ExchangeLogo, exchangeOfVenue } from '../lib/exchanges';
import { formatPrice, formatTurnover, priceDecimals } from '../lib/format';
import { byExchange, cumulative, LEV_ALL, LEV_CHOICES, LIQ_LEVERAGE, liqCoin, niceTicks, priceRow, priceTicks, rowsFor, type Stack } from '../lib/liq-map';
import { symbolOf } from '../lib/markets';
import { formatDateTime } from '../lib/timezone';
import { LIQMAP_SPANS, LIQMAP_WINDOWS, type LiqMapPanelState } from '../workspace/model';
import { marketOf, patchPanel } from '../workspace/store';
import { MarketButton } from './common';
import { watchPixels } from '../lib/pixel-size';
import { palette, stepDecimals } from './flow-canvas';
import { tl, tlf } from '../lib/i18n';

/** How often the map is asked for again: the server works it out once a minute. */
const POLL_MS = 60_000;
const PAD = { left: 52, right: 56, top: 22, bottom: 22 };

const usd = (v: number): string => `$${formatTurnover(v)}`;

export function LiqMapPanel(props: { panel: LiqMapPanelState }) {
  const id = props.panel.id;
  const coin = () => liqCoin(symbolOf(marketOf(props.panel)));
  const [map, setMap] = createSignal<LiqMap | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const [rows, setRows] = createSignal(200);
  const [hover, setHover] = createSignal<{ row: number; x: number; y: number } | null>(null);
  let host!: HTMLDivElement;
  let canvas!: HTMLCanvasElement;

  createEffect(() => {
    const q = { coin: coin(), window: props.panel.window, span: props.panel.span, rows: rows(), lev: props.panel.lev };
    // An index (TOTAL, BTC.D, the VIX) is no coin anyone is liquidated in: Bitcoin's map is not its.
    if (marketOf(props.panel).startsWith('index:')) {
      setMap(null);
      setError(tl('An index has no liquidations: choose a coin\'s market'));
      return;
    }
    let current = true;
    const load = async () => {
      try {
        const m = await api.liqMap(q);
        if (!current) return;
        setMap(m);
        setError(null);
      } catch (e) {
        if (current) setError(e instanceof Error ? e.message : String(e));
      }
    };
    void load();
    const timer = setInterval(() => void load(), POLL_MS);
    onCleanup(() => {
      current = false;
      clearInterval(timer);
    });
  });

  const stacks = createMemo((): Stack[] => {
    const m = map();
    return m ? byExchange(m, props.panel.off) : [];
  });
  const allExchanges = createMemo(() => {
    const m = map();
    return m ? byExchange(m) : [];
  });
  const rowCount = () => map()?.long[0]?.length ?? 0;
  const at = () => {
    const m = map();
    return m ? priceRow(m, rowCount()) : 0;
  };
  const sums = createMemo(() => cumulative(stacks(), rowCount(), at()));
  const totals = createMemo(() => {
    const c = sums();
    return { long: c.long[0] ?? 0, short: c.short[rowCount() - 1] ?? 0 };
  });
  // The market's own decimals: the map's price is a minute's midpoint, not a traded price.
  const [decimals, setDecimals] = createSignal(2);
  createEffect(() => {
    const m = marketOf(props.panel);
    void catalog().then((c) => setDecimals(priceDecimals(c.byMarket.get(m)?.lastPrice ?? 0)));
  });

  const plotWidth = () => Math.max(1, (host?.clientWidth ?? 0) - PAD.left - PAD.right);

  let frame = 0;
  const draw = () => {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(() => paint());
  };
  // A width settles over a few frames as the layout does: the rows follow once it has.
  let settle: ReturnType<typeof setTimeout> | undefined;
  // In the screen's own pixels, so the bars and labels are drawn 1:1 at any scaling (see lib/pixel-size).
  let shown = { width: 0, height: 0, dpr: 1 };
  let unwatch = () => {};
  const watch = (el: HTMLElement) => (unwatch = watchPixels(el, (s) => {
    shown = s;
    clearTimeout(settle);
    settle = setTimeout(() => setRows(rowsFor(plotWidth())), 250);
    draw();
  }));
  onCleanup(() => clearTimeout(settle));
  onCleanup(() => {
    unwatch();
    cancelAnimationFrame(frame);
  });
  createEffect(() => {
    stacks();
    hover();
    decimals();
    draw();
  });

  function paint() {
    const { width, height, dpr } = shown;
    if (canvas.width !== Math.round(width * dpr) || canvas.height !== Math.round(height * dpr)) {
      canvas.width = Math.max(1, Math.round(width * dpr));
      canvas.height = Math.max(1, Math.round(height * dpr));
      canvas.style.width = `${width}px`;
      canvas.style.height = `${height}px`;
    }
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    const p = palette(host);
    ctx.fillStyle = p.bg;
    ctx.fillRect(0, 0, width, height);
    const m = map();
    const n = rowCount();
    if (!m || n === 0) return;
    const s = stacks();
    const c = sums();
    const plot = { x: PAD.left, y: PAD.top, w: width - PAD.left - PAD.right, h: height - PAD.top - PAD.bottom };
    if (plot.w < 40 || plot.h < 40) return;
    const x = (row: number) => plot.x + (row / n) * plot.w;
    const priceX = (price: number) => plot.x + ((price - m.low) / (m.step * n)) * plot.w;

    // The scales: the tallest row on the left, the larger running total on the right.
    let tallest = 0;
    for (let r = 0; r < n; r++) {
      let sum = 0;
      for (const st of s) sum += (st.long[r] ?? 0) + (st.short[r] ?? 0);
      tallest = Math.max(tallest, sum);
    }
    const rowTicks = niceTicks(tallest || 1, 4);
    const rowTop = rowTicks[rowTicks.length - 1]!;
    const cumTicks = niceTicks(Math.max(totals().long, totals().short) || 1, 4);
    const cumTop = cumTicks[cumTicks.length - 1]!;
    const yRow = (v: number) => plot.y + plot.h - (v / rowTop) * plot.h;
    const yCum = (v: number) => plot.y + plot.h - (v / cumTop) * plot.h;

    ctx.font = `10px ${p.font}`;
    ctx.lineWidth = 1;
    // Grid and the left axis.
    ctx.textBaseline = 'middle';
    for (const v of rowTicks) {
      const y = Math.round(yRow(v)) + 0.5;
      ctx.strokeStyle = p.border;
      ctx.globalAlpha = 0.6;
      ctx.beginPath();
      ctx.moveTo(plot.x, y);
      ctx.lineTo(plot.x + plot.w, y);
      ctx.stroke();
      ctx.globalAlpha = 0.7;
      ctx.fillStyle = p.text;
      ctx.textAlign = 'right';
      ctx.fillText(usd(v), plot.x - 6, y);
    }
    // The right axis: the running totals.
    ctx.textAlign = 'left';
    for (const v of cumTicks) ctx.fillText(usd(v), plot.x + plot.w + 6, yCum(v));
    // The price axis.
    ctx.textAlign = 'center';
    ctx.textBaseline = 'top';
    const labelWidth = ctx.measureText(formatPrice(m.price, decimals())).width + 16;
    const ticks = priceTicks(m.low, m.low + m.step * n, Math.max(2, Math.floor(plot.w / labelWidth)));
    // As many decimals as the marks' step needs: 38,000 rather than 38,000.00.
    const tickDecimals = ticks.length > 1 ? Math.min(decimals(), stepDecimals(ticks[1]! - ticks[0]!)) : decimals();
    for (const v of ticks) {
      const px = priceX(v);
      ctx.strokeStyle = p.border;
      ctx.globalAlpha = 0.35;
      ctx.beginPath();
      ctx.moveTo(Math.round(px) + 0.5, plot.y);
      ctx.lineTo(Math.round(px) + 0.5, plot.y + plot.h);
      ctx.stroke();
      ctx.globalAlpha = 0.7;
      ctx.fillText(formatPrice(v, tickDecimals), px, plot.y + plot.h + 6);
    }
    ctx.globalAlpha = 1;

    // The running totals, filled faintly under their curves.
    const curve = (values: (number | null)[], color: string) => {
      const points: [number, number][] = [];
      values.forEach((v, r) => v !== null && points.push([x(r + 0.5), yCum(v)]));
      if (points.length < 2) return;
      ctx.beginPath();
      ctx.moveTo(points[0]![0], plot.y + plot.h);
      for (const [px, py] of points) ctx.lineTo(px, py);
      ctx.lineTo(points[points.length - 1]![0], plot.y + plot.h);
      ctx.closePath();
      ctx.fillStyle = color;
      ctx.globalAlpha = 0.08;
      ctx.fill();
      ctx.globalAlpha = 0.9;
      ctx.beginPath();
      points.forEach(([px, py], i) => (i === 0 ? ctx.moveTo(px, py) : ctx.lineTo(px, py)));
      ctx.strokeStyle = color;
      ctx.lineWidth = 1.5;
      ctx.stroke();
      ctx.lineWidth = 1;
      ctx.globalAlpha = 1;
    };
    curve(c.long, p.bear);
    curve(c.short, p.bull);

    // The rows, each exchange stacked on the last.
    const bar = plot.w / n;
    const gap = bar > 3 ? 1 : 0;
    for (let r = 0; r < n; r++) {
      let base = 0;
      for (const st of s) {
        const v = (st.long[r] ?? 0) + (st.short[r] ?? 0);
        if (v <= 0) continue;
        const y0 = yRow(base);
        const y1 = yRow(base + v);
        ctx.fillStyle = st.color;
        ctx.fillRect(x(r), y1, Math.max(1, bar - gap), Math.max(0.5, y0 - y1));
        base += v;
      }
    }

    // The price now, dashed, its label above.
    const px = Math.round(priceX(m.price)) + 0.5;
    ctx.strokeStyle = p.primary;
    ctx.setLineDash([5, 4]);
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.moveTo(px, plot.y);
    ctx.lineTo(px, plot.y + plot.h);
    ctx.stroke();
    ctx.setLineDash([]);
    ctx.lineWidth = 1;
    ctx.fillStyle = p.primary;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'bottom';
    ctx.font = `bold 11px ${p.font}`;
    ctx.fillText(formatPrice(m.price, decimals()), px, plot.y - 5);

    // The row under the pointer.
    const h = hover();
    if (h && h.row >= 0 && h.row < n) {
      ctx.fillStyle = p.text;
      ctx.globalAlpha = 0.12;
      ctx.fillRect(x(h.row), plot.y, Math.max(1, bar), plot.h);
      ctx.globalAlpha = 1;
    }
  }

  const onMove = (e: MouseEvent) => {
    const r = host.getBoundingClientRect();
    const px = e.clientX - r.left;
    const n = rowCount();
    if (n === 0 || px < PAD.left || px > r.width - PAD.right) return setHover(null);
    setHover({ row: Math.floor(((px - PAD.left) / plotWidth()) * n), x: px, y: e.clientY - r.top });
  };

  /** The row under the pointer, spelled out. */
  const readout = createMemo(() => {
    const h = hover();
    const m = map();
    if (!h || !m) return null;
    const from = m.low + m.step * h.row;
    const below = h.row < at();
    const per = stacks()
      .map((st) => ({ st, v: below ? (st.long[h.row] ?? 0) : (st.short[h.row] ?? 0) }))
      .filter((e) => e.v > 0);
    const total = per.reduce((t, e) => t + e.v, 0);
    const run = below ? sums().long[h.row] : sums().short[h.row];
    return { from, to: from + m.step, below, per, total, run: run ?? 0, x: h.x, y: h.y };
  });

  const toggle = (exchange: string) => {
    const off = props.panel.off;
    patchPanel(id, { off: off.includes(exchange) ? off.filter((e) => e !== exchange) : [...off, exchange] });
  };
  /** Contracts recorded for part of the window only, by name: an exchange's other contract may cover it all. */
  const partial = () => {
    const m = map();
    return m ? m.venues.filter((v) => v.since !== null && v.since > m.from + 3_600_000) : [];
  };

  return (
    <div class="panelcol liqmap">
      <div class="toolbar">
        <MarketButton panelId={id} market={marketOf(props.panel)} venue={false} />
        <select data-tip="Positions opened over this window" onChange={(e) => patchPanel(id, { window: e.currentTarget.value as LiqMapPanelState['window'] })}>
          <For each={LIQMAP_WINDOWS}>
            {(w) => (
              <option value={w} selected={props.panel.window === w}>
                {w.toUpperCase()}
              </option>
            )}
          </For>
        </select>
        <select data-tip="How far either side of the price" onChange={(e) => patchPanel(id, { span: Number(e.currentTarget.value) })}>
          <For each={LIQMAP_SPANS}>
            {(s) => (
              <option value={s} selected={props.panel.span === s}>
                ±{s}%
              </option>
            )}
          </For>
        </select>
        <select data-tip={tlf('The leverage mix the map assumes: {0}×', LIQ_LEVERAGE.join('×, '))} onChange={(e) => patchPanel(id, { lev: Number(e.currentTarget.value) })}>
          <For each={LEV_CHOICES}>
            {(c) => (
              <option value={c.bits} selected={props.panel.lev === c.bits}>
                {c.bits === LEV_ALL ? tl(c.label) : c.label}
              </option>
            )}
          </For>
        </select>
        <span class="spacer" />
        <span class="liqmap-totals num">
          <span class="bear" data-tip="Longs on the map, all below the price">L {usd(totals().long)}</span>
          <span class="bull" data-tip="Shorts on the map, all above the price">S {usd(totals().short)}</span>
        </span>
      </div>
      <div class="liqmap-legend">
        <For each={allExchanges()}>
          {(st) => (
            <button class="liqmap-key" classList={{ off: props.panel.off.includes(st.exchange) }} onClick={() => toggle(st.exchange)} data-tip={props.panel.off.includes(st.exchange) ? 'Show this exchange' : 'Leave this exchange out'}>
              <i style={{ background: st.color }} />
              <ExchangeLogo exchange={exchangeOfVenue(st.exchange)} size={11} />
              {st.name}
            </button>
          )}
        </For>
        <span class="spacer" />
        <span class="liqmap-curves">
          <span class="bear">━ {tl('Cumulative longs')}</span>
          <span class="bull">━ {tl('Cumulative shorts')}</span>
          {/* What the map is, in a word: the how and the when on hover. */}
          <span class="dim" data-tip={`${tl('Estimated: each rise in open interest is spread over a leverage mix, and a level goes when price trades through it. Positions opened before the window are not on it.')}${map() ? ` ${tlf('Worked out {0}.', formatDateTime(map()!.at).slice(0, 16))}` : ''}`}>
            {tl('Estimate')} ⓘ
          </span>
          <Show when={partial().length > 0}>
            <span class="warn" data-tip={tlf('Recorded for part of the window: {0}.', partial().map((v) => `${v.label} ${tl('since')} ${formatDateTime(v.since!).slice(0, 16)}`).join(', '))}>
              ▲ {tl('Partial')}
            </span>
          </Show>
        </span>
      </div>
      <div
        class="liqmap-plot"
        ref={(el) => {
          host = el;
          watch(el);
        }}
        onMouseMove={onMove}
        onMouseLeave={() => setHover(null)}
      >
        <canvas ref={canvas} />
        <Show when={!map()}>
          <div class="empty">{error() ? `▲ ${error()}` : tl('Working out the map…')}</div>
        </Show>
        <Show when={readout()}>
          {(r) => (
            <div class="liqmap-tip" style={{ left: `${Math.min(r().x + 14, (host?.clientWidth ?? 0) - 220)}px`, top: `${Math.max(4, r().y - 40)}px` }}>
              <div class="num">
                {formatPrice(r().from, decimals())} – {formatPrice(r().to, decimals())}
              </div>
              <div class={r().below ? 'bear' : 'bull'}>
                {r().below ? tl('Longs liquidated here') : tl('Shorts liquidated here')} <span class="num">{usd(r().total)}</span>
              </div>
              <For each={r().per}>
                {(e) => (
                  <div class="row">
                    <i style={{ background: e.st.color }} />
                    {e.st.name}
                    <span class="num">{usd(e.v)}</span>
                  </div>
                )}
              </For>
              <div class="dim">
                {r().below ? tl('Down to here, in all') : tl('Up to here, in all')} <span class="num">{usd(r().run)}</span>
              </div>
            </div>
          )}
        </Show>
      </div>
    </div>
  );
}
