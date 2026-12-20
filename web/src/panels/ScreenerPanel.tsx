/**
 * The screener: the thousand busiest perpetuals on five exchanges, sorted and
 * filtered by the server (bins/server/src/screener.rs), which sends a page of
 * fifty at a time. Only the pages under the scrolled window are asked for,
 * and only the rows in view are drawn, so a thousand rows cost what thirty do.
 *
 * While the panel is on screen the pages in view are asked for again every
 * 15 s, the server's own pace; a page from an older read is dropped rather
 * than shown beside a newer one, as the order may have moved between them.
 */
import { batch, createEffect, createMemo, createSignal, For, on, onCleanup, Show } from 'solid-js';
import { WatchlistToggle } from '../components/WatchlistToggle';
import { catalog, json, type Catalog } from '../lib/api';
import { ExchangeLogo, exchangeOfVenue } from '../lib/exchanges';
import { formatPct, formatPrice, formatTurnover, priceDecimals } from '../lib/format';
import { tl } from '../lib/i18n';
import { Icon } from '../lib/icons';
import { symbolOf, venueLabel } from '../lib/markets';
import { linePoints, PAGE, pagePath, pagesFor, readPage, SCREENER_VENUES, type ScreenerQuery, type ScreenerRow } from '../lib/screener';
import type { ScreenerPanelState, ScreenerSort } from '../workspace/model';
import { doc, patchPanel, setLinkMarket, setPanelMarket, targetChart } from '../workspace/store';
import './screener.css';

const ROW_H = 24;
/** Rows drawn above and below the window, so a short scroll shows no gap. */
const OVERSCAN = 8;
const REFRESH_MS = 15_000;
/** How long a changed price stays lit before it fades back. */
const MOVE_MS = 1_200;
const LINE_W = 56;
const LINE_H = 14;

interface Column {
  sort: ScreenerSort;
  label: string;
  tip: string;
}

const COLUMNS: Column[] = [
  { sort: 'last', label: 'Price', tip: 'Last price' },
  { sort: 'c5', label: '5m', tip: 'Change over the last 5 minutes' },
  { sort: 'c60', label: '1h', tip: 'Change over the last hour' },
  { sort: 'c24', label: '24h', tip: 'Change over the last 24 hours' },
  { sort: 'vol', label: 'Vol 24h', tip: 'Turnover over the last 24 hours, in dollars' },
  { sort: 'oi', label: 'OI', tip: 'Open interest, in dollars' },
  { sort: 'oic', label: 'OI 1h', tip: 'Change in open interest over the last hour, in coins' },
  { sort: 'fund', label: 'Funding', tip: 'Funding rate of the period now running, per 8 hours' },
];

const PRESETS: { label: string; tip: string; sort: ScreenerSort; abs: boolean }[] = [
  { label: 'Volume', tip: 'The busiest by the day’s turnover', sort: 'vol', abs: false },
  { label: 'Movers', tip: 'The biggest moves over the last 5 minutes, up or down', sort: 'c5', abs: true },
  { label: 'OI spike', tip: 'The most open interest added over the hour', sort: 'oic', abs: false },
  { label: 'Funding', tip: 'The highest funding, paid either way', sort: 'fund', abs: true },
];

const usd = (v: number | null): string => (v === null ? '—' : `$${formatTurnover(v)}`);
const sign = (v: number | null) => ({ bull: (v ?? 0) > 0, bear: (v ?? 0) < 0, dim: v === null || v === 0 });

export function ScreenerPanel(props: { panel: ScreenerPanelState }) {
  const id = props.panel.id;
  const [q, setQ] = createSignal('');
  const [typed, setTyped] = createSignal('');
  const [total, setTotal] = createSignal(0);
  const [at, setAt] = createSignal(0);
  const [pages, setPages] = createSignal(new Map<number, ScreenerRow[]>());
  const [scroll, setScroll] = createSignal(0);
  const [height, setHeight] = createSignal(400);
  const [error, setError] = createSignal<string | null>(null);
  const [loaded, setLoaded] = createSignal(false);
  /** Prices that changed on the last refresh: 1 up, -1 down, by market. */
  const [moves, setMoves] = createSignal(new Map<string, 1 | -1>());
  let moveTimer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(moveTimer));
  const [products, setProducts] = createSignal<Catalog | null>(null);
  catalog().then(setProducts, () => {});
  /** The market's own tick, where the catalogue has it. */
  const digits = (market: string, last: number) => products()?.byMarket.get(market)?.priceDecimals ?? priceDecimals(last);
  let body!: HTMLDivElement;

  const view = (): ScreenerQuery => ({ sort: props.panel.sort, asc: props.panel.asc, abs: props.panel.abs, off: props.panel.off, q: q() });
  /** Rows in view, with the overscan. */
  const span = createMemo(() => {
    const first = Math.max(0, Math.floor(scroll() / ROW_H) - OVERSCAN);
    return { first, last: Math.ceil((scroll() + height()) / ROW_H) + OVERSCAN };
  });

  // Typing waits for a pause before it asks.
  let typing: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    on(typed, (t) => {
      clearTimeout(typing);
      typing = setTimeout(() => setQ(t), 250);
    }),
  );
  onCleanup(() => clearTimeout(typing));

  let asking = 0;
  /** Pages asked for and not answered yet: not asked again meanwhile. */
  const waiting = new Set<number>();
  /** The pages in view: those not held yet, or all of them again when `fresh`.
   *  `reordered`: a new sort, filter or search, whose prices are not moves. */
  async function load(fresh: boolean, reordered = false) {
    const v = view();
    const want = total() || loaded() ? pagesFor(span().first, span().last, Math.max(total(), PAGE)) : [0];
    const held = pages();
    const missing = fresh ? want : want.filter((p) => !held.has(p) && !waiting.has(p));
    if (!missing.length) return;
    const ask = ++asking;
    for (const p of missing) waiting.add(p);
    try {
      const got = await Promise.all(missing.map(async (p) => [p, readPage(await json(pagePath(v, p)))] as const));
      if (ask !== asking) return;
      const newest = Math.max(...got.map(([, g]) => g.at));
      // Each price against the one shown before it, for a moment's colour.
      const before = new Map<string, number>();
      for (const rows of held.values()) for (const r of rows) before.set(r.market, r.last);
      const moved = new Map<string, 1 | -1>();
      for (const [, g] of got) {
        if (g.at !== newest || reordered) continue;
        for (const r of g.rows) {
          const was = before.get(r.market);
          if (was !== undefined && was !== r.last) moved.set(r.market, r.last > was ? 1 : -1);
        }
      }
      batch(() => {
        if (moved.size) {
          setMoves(moved);
          clearTimeout(moveTimer);
          moveTimer = setTimeout(() => setMoves(new Map()), MOVE_MS);
        }
        // Pages from an older read go: the order may have moved since.
        const keep = newest === at() && !fresh ? new Map(held) : new Map<number, ScreenerRow[]>();
        for (const [p, g] of got) if (g.at === newest) keep.set(p, g.rows);
        setPages(keep);
        setAt(newest);
        setTotal(got.find(([, g]) => g.at === newest)![1].total);
        setError(null);
        setLoaded(true);
      });
    } catch (e) {
      if (ask === asking) setError(e instanceof Error ? e.message : String(e));
    } finally {
      for (const p of missing) waiting.delete(p);
    }
  }

  // A new sort, filter or search starts from the top.
  createEffect(
    on(
      () => pagePath(view(), 0),
      () => {
        // The rows shown stay until the new order comes, then go in one step: no empty blink.
        if (body) body.scrollTop = 0;
        setScroll(0);
        void load(true, true);
      },
    ),
  );
  // Scrolled to rows not held: their pages, once the scroll rests.
  let resting: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    on(
      span,
      () => {
        clearTimeout(resting);
        resting = setTimeout(() => void load(false), 120);
      },
      { defer: true },
    ),
  );
  onCleanup(() => clearTimeout(resting));
  // Fresh rows while the panel is on screen; none behind another tab or a hidden page.
  const timer = setInterval(() => {
    if (!document.hidden && body?.offsetParent !== null && body.clientHeight > 0) void load(true);
  }, REFRESH_MS);
  onCleanup(() => clearInterval(timer));

  const resize = new ResizeObserver(() => setHeight(body.clientHeight));
  onCleanup(() => resize.disconnect());

  const shown = createMemo(() => {
    const out: { i: number; row: ScreenerRow | undefined }[] = [];
    const { first, last } = span();
    const held = pages();
    for (let i = first; i <= Math.min(last, total() - 1); i++) out.push({ i, row: held.get(Math.floor(i / PAGE))?.[i % PAGE] });
    return out;
  });

  const current = (): string | null => (props.panel.link ? doc.links[props.panel.link].market : null);
  const open = (market: string) => {
    if (props.panel.link) return setLinkMarket(props.panel.link, market);
    const chart = targetChart();
    if (chart) setPanelMarket(chart.id, market);
  };

  const sortBy = (sort: ScreenerSort) => {
    const p = props.panel;
    // The same column again turns it round; a new one starts highest first (symbols A to Z).
    if (p.sort === sort && !p.abs) patchPanel(id, { asc: !p.asc });
    else patchPanel(id, { sort, asc: sort === 'sym', abs: false });
  };
  const toggleVenue = (v: string) => {
    const off = props.panel.off;
    const next = off.includes(v) ? off.filter((o) => o !== v) : [...off, v];
    // Never all five off: a list of nothing helps no one.
    if (next.length < SCREENER_VENUES.length) patchPanel(id, { off: next });
  };
  const arrow = (sort: ScreenerSort) => (props.panel.sort === sort ? (props.panel.abs ? '±' : props.panel.asc ? '▲' : '▼') : '');

  return (
    <div class="panelcol scr">
      <div class="toolbar scr-bar">
        <label class="scr-search">
          <Icon name="search" size={11} />
          <input placeholder={tl('Search')} value={typed()} onInput={(e) => setTyped(e.currentTarget.value)} spellcheck={false} />
        </label>
        <div class="scr-venues">
          <For each={SCREENER_VENUES}>
            {(v) => (
              <button class="tb" classList={{ off: props.panel.off.includes(v) }} data-tip={props.panel.off.includes(v) ? `${tl('Show')} ${exchangeOfVenue(v).name}` : `${tl('Hide')} ${exchangeOfVenue(v).name}`} onClick={() => toggleVenue(v)}>
                <ExchangeLogo exchange={exchangeOfVenue(v)} size={13} />
              </button>
            )}
          </For>
        </div>
        <div class="scr-presets">
          <For each={PRESETS}>
            {(p) => (
              <button classList={{ on: props.panel.sort === p.sort && props.panel.abs === p.abs && !props.panel.asc }} data-tip={tl(p.tip)} onClick={() => patchPanel(id, { sort: p.sort, abs: p.abs, asc: false })}>
                <span>{tl(p.label)}</span>
              </button>
            )}
          </For>
        </div>
        <span class="spacer" />
        <span class="scr-count dim">
          <span>{loaded() ? `${total()} ${tl('markets')}` : ''}</span>
        </span>
      </div>
      <div class="scr-table">
        <div class="scr-head">
          <button class="sym" onClick={() => sortBy('sym')} data-tip={tl('Market, by symbol')}>
            <span>{tl('Symbol')}</span>
            <i>{arrow('sym')}</i>
          </button>
          <span class="line">{tl('24h')}</span>
          <For each={COLUMNS}>
            {(c) => (
              <button class="r" classList={{ on: props.panel.sort === c.sort }} onClick={() => sortBy(c.sort)} data-tip={tl(c.tip)}>
                <i>{arrow(c.sort)}</i>
                <span>{tl(c.label)}</span>
              </button>
            )}
          </For>
        </div>
        <div
          class="scr-body"
          ref={(el) => {
            body = el;
            resize.observe(el);
          }}
          onScroll={(e) => setScroll(e.currentTarget.scrollTop)}
        >
          <div class="scr-space" style={{ height: `${total() * ROW_H}px` }}>
            <For each={shown()}>
              {(s) => (
                <Show
                  when={s.row}
                  fallback={
                    <div class="scr-row wait" style={{ transform: `translateY(${s.i * ROW_H}px)` }}>
                      <span class="dim">{s.i + 1}</span>
                    </div>
                  }
                >
                  {(r) => {
                    const line = createMemo(() => linePoints(r().line, LINE_W, LINE_H));
                    return (
                      <div class="scr-row" classList={{ active: r().market === current() }} style={{ transform: `translateY(${s.i * ROW_H}px)` }} data-tip={`${symbolOf(r().market)} · ${venueLabel(r().market)}`} onClick={() => open(r().market)}>
                        <span class="sym">
                          {/* Into the watchlist without opening the chart; shown on hover, and kept lit once in. */}
                          <span class="star" onClick={(e) => e.stopPropagation()}>
                            <WatchlistToggle market={r().market} />
                          </span>
                          <ExchangeLogo exchange={exchangeOfVenue(r().market.split(':')[0]!)} size={13} />
                          <span class="name">{symbolOf(r().market)}</span>
                        </span>
                        <span class="line">
                          <Show when={line()} fallback={<span class="dim">—</span>}>
                            {(l) => (
                              <svg width={LINE_W} height={LINE_H} viewBox={`0 0 ${LINE_W} ${LINE_H}`}>
                                <polyline points={l().points} classList={{ up: l().up, down: !l().up }} />
                              </svg>
                            )}
                          </Show>
                        </span>
                        <span class="num r last" classList={{ up: moves().get(r().market) === 1, down: moves().get(r().market) === -1 }}>
                          {formatPrice(r().last, digits(r().market, r().last))}
                        </span>
                        <span class="num r" classList={sign(r().c5)}>{formatPct(r().c5)}</span>
                        <span class="num r" classList={sign(r().c60)}>{formatPct(r().c60)}</span>
                        <span class="num r" classList={sign(r().c24)}>{formatPct(r().c24)}</span>
                        <span class="num r muted">{usd(r().vol)}</span>
                        <span class="num r muted">{usd(r().oi)}</span>
                        <span class="num r" classList={sign(r().oic)}>{formatPct(r().oic)}</span>
                        <span class="num r" classList={sign(r().fund)}>{r().fund === null ? '—' : `${r().fund! > 0 ? '+' : ''}${r().fund!.toFixed(4)}%`}</span>
                      </div>
                    );
                  }}
                </Show>
              )}
            </For>
          </div>
          <Show when={error() && !total()}>
            <div class="empty">{error()}</div>
          </Show>
          <Show when={loaded() && !total() && !error()}>
            <div class="empty">{tl('No market matches.')}</div>
          </Show>
        </div>
      </div>
    </div>
  );
}
