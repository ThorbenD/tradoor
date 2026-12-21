/** A phone's workspace: one chart, or two one over the other, and the menu the rest waits behind. Loaded on a phone alone. */
import { createEffect, createSignal, For, on, onCleanup, Show } from 'solid-js';
import { setJournalOpen, setMobileMenu, setOverlay, setTrainingOpen, mobileMenu } from '../app/ui';
import { unread } from '../lib/alerts';
import { Icon } from '../lib/icons';
import { tl } from '../lib/i18n';
import { readPref, writePref } from '../lib/prefs';
import { ChartPanel } from '../panels/ChartPanel';
import { PanelView, panelTitle } from './Layout';
import { addPanel, bareChart, newPanel, PANEL_TITLE, PANEL_TYPES, tabsOf, type ChartPanelState, type Panel, type PanelType } from './model';
import { activeDesktop, doc, focusedPanelId, focusPanel, marketOf, setPanelLink, setSync, targetChart, timeframeOf, update } from './store';
import { SYNCS } from '../components/LayoutPicker';
import { mayAdd } from '../trade/present';

/** The panels a phone docks under its chart, not over it. */
type Dock = 'trade' | 'positions';
const DOCKS: Dock[] = ['trade', 'positions'];
/** Where the sheet settles, open: a third (the ticket's price and its buttons), half, nearly all. */
const SHARES = [0.34, 0.5, 0.86];
/** The most the sheet is dragged to. */
const MAX_SHARE = 0.9;
/** Folded: only its handle and tabs show, the chart all but whole; a tap on a tab or the handle opens it. */
const FOLDED = 0;
/** The folded sheet's height, px: the handle and the tab row. */
const FOLD_PX = 58;
/** A drag let go downward faster than this, px/ms, folds the sheet; slower, it stays where it was let go. */
const FLICK = 1.2;
/** Let go this near a usual size (a share), it takes it; a share of the screen. */
const SNAP = 0.03;
/** Let go this near its folded size, it folds: a share of the screen. */
const FOLD_NEAR = 0.06;
/** How far a press on the tabs moves before it is the sheet's drag rather than a tap, px. */
const SLOP = 8;
/** A phone on its side: the sheet stands beside the chart, a share of the width, not under it. */
const SIDE_QUERY = '(orientation: landscape) and (max-height: 500px)';
const SIDE_SHARES = [0.42, 0.5, 0.6];
const MAX_SIDE = 0.66;
/** Folded beside the chart: its edge alone, a strip to tap or drag open, px. */
const FOLD_SIDE_PX = 22;

/**
 * A phone shows one chart and nothing else. The panels a wide screen keeps
 * beside it wait behind the menu button in the chart's toolbar, and open over
 * the chart until they are closed — the shape every phone charting app has,
 * for the reason all of them have it: splits and tab strips want a mouse and
 * a wide screen, and on a phone they leave no chart to read.
 *
 * The saved layout is untouched: turn the phone or widen the window and the
 * splits are back as they were. A panel the layout never had is added as a tab
 * beside the chart the first time it is asked for, which is where it belongs
 * when that window is wide again.
 */
export function MobileShell() {
  const [sheet, setSheet] = createSignal<string | null>(null);
  const charts = (): Panel[] => Object.values(doc.panels).filter((p) => p.type === 'chart');
  const chart = (): Panel | null => targetChart() ?? charts()[0] ?? null;

  // Two charts, one over the other: each desktop's own choice on this phone,
  // with which two, kept in this browser (a wide screen has its own layout).
  const pairKey = () => `phonePair:${activeDesktop()}`;
  const [pairPref, setPairPref] = createSignal<string | null>(null);
  createEffect(() => setPairPref(readPref(pairKey())));
  const savePair = (ids: string[] | null) => {
    const v = ids ? ids.join(',') : '';
    writePref(pairKey(), v);
    setPairPref(v);
  };
  const isChart = (id: string | undefined): id is string => !!id && doc.panels[id]?.type === 'chart';
  // The chart shown is the one this phone last went to, each desktop's own,
  // kept in this browser: the layout's open tab is the wide screen's (its
  // chart and footprint side by side in one group), not where the phone was.
  const chartKey = (desk: string) => `phoneChart:${desk}`;
  let restored = '';
  createEffect(() => {
    const desk = activeDesktop();
    if (restored === desk) return;
    const id = readPref(chartKey(desk)) ?? undefined;
    if (isChart(id)) focusPanel(id);
    // Until the workspace has its charts, the one kept may still be on its way.
    if (isChart(id) || charts().length) restored = desk;
  });
  createEffect(() => {
    const id = chart()?.id;
    if (id && restored === activeDesktop()) writePref(chartKey(restored), id);
  });
  /** The two shown, top first; none when the phone shows one. */
  const pair = (): string[] => {
    const v = pairPref();
    if (!v) return [];
    const [top, bottom] = v.split(',');
    const ids = charts().map((c) => c.id);
    const t = isChart(top) ? top : ids[0];
    const b = isChart(bottom) && bottom !== t ? bottom : ids.find((id) => id !== t);
    return t && b ? [t, b] : [];
  };
  const setTwo = (on: boolean) => {
    setMobileMenu(false);
    if (!on) return savePair(null);
    const top = chart();
    if (!top) return;
    let other = charts().find((c) => c.id !== top.id);
    if (!other) {
      // One chart only: a second beside it, on its market, to have something under it.
      const fresh = bareChart({ market: marketOf(top), timeframe: timeframeOf(top) });
      update((d) => addPanel(d, fresh, tabsOf(d.root, top.id)?.id ?? null, 'center'));
      other = fresh;
    }
    savePair([top.id, other.id]);
    focusPanel(top.id);
  };
  // Two in one link group would take each other's ticker: the lower leaves it, keeping its market.
  createEffect(() => {
    const [top, bottom] = pair();
    const link = top && doc.panels[top]?.link;
    if (bottom && link && doc.panels[bottom]?.link === link) setPanelLink(bottom, null);
  });
  /** Of the two, the one a tap last went to: it alone has the bottom bar. */
  const inUse = () => {
    const p = pair();
    const f = focusedPanelId();
    return f && p.includes(f) ? f : p[0];
  };
  /** Another chart, on the market in use, beside it in the layout and on screen at once. */
  const newChart = () => {
    const from = chart();
    const fresh = newPanel('chart', from ? { market: marketOf(from), timeframe: timeframeOf(from) } : undefined);
    update((d) => addPanel(d, fresh, from ? (tabsOf(d.root, from.id)?.id ?? null) : null, 'center'));
    choose(fresh.id);
  };
  /** A chart chosen from the menu: with two on screen, into the half last touched. */
  const choose = (id: string) => {
    setMobileMenu(false);
    const p = pair();
    if (p.length === 2 && !p.includes(id)) {
      const lower = focusedPanelId() === p[1];
      savePair(lower ? [p[0]!, id] : [id, p[1]!]);
    }
    focusPanel(id);
  };
  const open = () => {
    const id = sheet();
    return id ? doc.panels[id] : undefined;
  };

  // Choosing a market in the watchlist is what the sheet was opened for, so it
  // closes itself rather than leaving the chart behind it unseen.
  createEffect(on(() => { const c = chart(); return c && marketOf(c); }, () => setSheet(null), { defer: true }));

  /** The panel of a type, the one the layout has or a new one beside the chart. */
  const panelOf = (type: PanelType): string => {
    const held = Object.values(doc.panels).find((p) => p.type === type);
    if (held) return held.id;
    const from = chart();
    const panel = newPanel(type, from ? { link: from.link, market: marketOf(from), timeframe: timeframeOf(from) } : undefined);
    update((d) => addPanel(d, panel, from ? (tabsOf(d.root, from.id)?.id ?? null) : null, 'center'));
    return panel.id;
  };

  // Trading on a phone: the chart stays on screen, the ticket and the positions in a sheet under it,
  // so a tap on the chart still gives a price (a limit's, a stop's, the Scale tab's ends). Kept in this browser.
  const [dock, setDockSignal] = createSignal<Dock | null>(DOCKS.includes(readPref('phoneDock') as Dock) ? (readPref('phoneDock') as Dock) : null);
  const setDock = (d: Dock | null) => (setDockSignal(d), writePref('phoneDock', d ?? ''));
  const docked = (): Panel | undefined => {
    const d = dock();
    return d ? Object.values(doc.panels).find((p) => p.type === d) : undefined;
  };
  // A layout without the panel (another desktop, one removed): the sheet closes rather than stand empty.
  createEffect(() => dock() && Object.keys(doc.panels).length && !docked() && setDock(null));
  // On its side the phone keeps the sheet beside the chart, with a size of its own (a share of the width).
  const sideMedia = matchMedia(SIDE_QUERY);
  const [side, setSide] = createSignal(sideMedia.matches);
  const turned = () => setSide(sideMedia.matches);
  sideMedia.addEventListener('change', turned);
  onCleanup(() => sideMedia.removeEventListener('change', turned));
  const shares = () => (side() ? SIDE_SHARES : SHARES);
  const prefKey = () => (side() ? 'phoneDockSide' : 'phoneDockShare');
  // Any size it was left at, within what a drag can give; else half.
  const stored = () => ((v) => (v === FOLDED || (v >= 0.15 && v <= (side() ? MAX_SIDE : MAX_SHARE)) ? v : 0.5))(Number(readPref(prefKey()) || 0.5));
  /** The sheet's size, a share of the screen's height (its width, on its side; FOLDED for its tabs or edge alone). */
  const [share, setShare] = createSignal(stored());
  /** The last open size, for a tap that opens the folded sheet again. */
  let opened = share() === FOLDED ? 0.5 : share();
  createEffect(on(side, () => (setShare(stored()), (opened = share() === FOLDED ? 0.5 : share())), { defer: true }));
  /** The folded sheet in px: its tabs' height, or on its side its edge's width. */
  const foldPx = () => (side() ? FOLD_SIDE_PX : FOLD_PX);
  let shell!: HTMLDivElement;
  const folded = () => share() === FOLDED && !sliding();
  // While dragged the sheet only slides (a transform, no layout): the chart under it keeps its size and is
  // resized once, where the sheet settles. Resized on every move, the chart was laid out and drawn again each time.
  const [sliding, setSliding] = createSignal<{ share: number; chart: number; shell: number; side: boolean; settling?: boolean } | null>(null);
  /** A share as the sheet's height in px, and back: the folded sheet is its tabs' height, whatever the screen. */
  const settle = (to: number) => {
    const s = sliding();
    if (to !== FOLDED) opened = to;
    writePref(prefKey(), String(to));
    // It glides to its stop (a transform), then takes that height once: the chart resizes a single time.
    if (!s) return void setShare(to);
    setSliding({ ...s, share: to === FOLDED ? foldPx() / s.shell : to, settling: true });
    setTimeout(() => (setSliding(null), setShare(to)), 170);
  };
  const toggle = () => settle(share() === FOLDED ? opened : FOLDED);
  /** Where a pointer is along the sheet's axis: down the screen, or across it on its side. */
  const along = (p: { clientX: number; clientY: number }) => (side() ? p.clientX : p.clientY);
  /**
   * A drag of the sheet from `from`: `move` follows it (past a few pixels it is a drag, and true), `end` lets it
   * go where it is (near a usual size, that size; near the bottom or flicked down, folded); true if it was a drag. The handle's pointer
   * and a finger pulling the content down both drive it.
   */
  const begin = (from: number, t0: number, started?: () => void) => {
    const h = shell.getBoundingClientRect();
    const across = side();
    const size = across ? h.width : h.height;
    const box = (shell.firstElementChild as HTMLElement | null)?.getBoundingClientRect();
    const chartH = (across ? box?.width : box?.height) ?? 0;
    const fold = foldPx() / size;
    const at = (y: number) => Math.min(across ? MAX_SIDE : MAX_SHARE, Math.max(fold, ((across ? h.right : h.bottom) - y) / size));
    let frame = 0, y = from, dragging = false;
    // The last tenth of a second of moves, for the speed it is let go at: one move alone jitters on a phone.
    let trail = [{ y: from, t: t0 }], speed = 0;
    return {
      move(to: number, t: number): boolean {
        y = to;
        trail = [...trail.filter((p) => t - p.t <= 100), { y, t }];
        const first = trail[0]!;
        speed = t > first.t ? (y - first.y) / (t - first.t) : 0;
        if (!dragging) {
          if (Math.abs(y - from) < SLOP) return false;
          dragging = true;
          started?.();
          setSliding({ share: share() === FOLDED ? fold : share(), chart: chartH, shell: size, side: across });
        }
        frame ||= requestAnimationFrame(() => ((frame = 0), setSliding((s) => s && !s.settling ? { ...s, share: at(y) } : s)));
        return true;
      },
      end(): boolean {
        cancelAnimationFrame(frame);
        if (!dragging) return false;
        const now = at(y);
        // Where the finger let it go: the split follows the finger, not a few set sizes it jumped between. Near a
        // usual size it takes that; near the bottom, or flicked down hard, it folds. (Down is a positive speed;
        // on its side the sheet is at the right, so a drag to the right is the fold's way.)
        const snap = shares().find((v) => Math.abs(v - now) < SNAP);
        if (speed > FLICK || now < fold + FOLD_NEAR) settle(FOLDED);
        else settle(snap ?? Math.round(now * 1000) / 1000);
        return true;
      },
    };
  };
  /** The click a drag ends in (on a tab, the grip, the chart) is not a tap. */
  const swallowClick = () => {
    const stop = (c: Event) => (c.stopPropagation(), c.preventDefault());
    addEventListener('click', stop, { capture: true, once: true });
    setTimeout(() => removeEventListener('click', stop, true), 0);
  };
  /**
   * A press on the handle or the tab row: moved up or down past a few pixels it drags the sheet, let go where it
   * is; a tap on a tab is the tab's, a tap on the handle folds or opens it.
   */
  const grip = (e: PointerEvent) => {
    if (e.button !== 0 || sliding()) return;
    const el = e.currentTarget as HTMLElement;
    const d = begin(along(e), e.timeStamp, () => {
      try {
        el.setPointerCapture(e.pointerId);
      } catch {
        // A pointer already gone: the drag still follows it on the window.
      }
    });
    // Followed on the window: a quick mouse is off the grip before the drag starts (a finger is held to it).
    const move = (ev: PointerEvent) => ev.pointerId === e.pointerId && d.move(along(ev), ev.timeStamp);
    const end = (ev: PointerEvent) => {
      if (ev.pointerId !== e.pointerId) return;
      removeEventListener('pointermove', move);
      removeEventListener('pointerup', end);
      removeEventListener('pointercancel', end);
      if (d.end()) swallowClick();
    };
    addEventListener('pointermove', move);
    addEventListener('pointerup', end);
    addEventListener('pointercancel', end);
  };
  /**
   * A finger pulling the sheet's content down, the content at its top: the sheet comes down with it, as a phone's
   * own sheets do, not only by its handle. Sideways, up, in a field, or with the list scrolled, it is the content's.
   */
  const pullable = (body: HTMLElement) => {
    let pull: { x: number; y: number; t: number; d?: ReturnType<typeof begin>; decided?: boolean } | null = null;
    const atTop = (from: EventTarget | null) => {
      for (let el = from instanceof Element ? from : null; el && el !== body; el = el.parentElement) {
        const o = getComputedStyle(el).overflowY;
        if ((o === 'auto' || o === 'scroll') && el.scrollHeight > el.clientHeight + 1 && el.scrollTop > 0) return false;
      }
      return true;
    };
    body.addEventListener('touchstart', (e) => {
      const t = e.touches[0];
      const field = e.target instanceof Element && e.target.closest('input, textarea, select, [contenteditable="true"], [role="slider"]');
      pull = e.touches.length === 1 && t && !side() && !sliding() && !field ? { x: t.clientX, y: t.clientY, t: e.timeStamp } : null;
    }, { passive: true });
    body.addEventListener('touchmove', (e) => {
      const t = e.touches[0];
      if (!pull || !t) return;
      const dx = t.clientX - pull.x, dy = t.clientY - pull.y;
      if (!pull.decided) {
        if (Math.abs(dx) < SLOP && Math.abs(dy) < SLOP) return;
        pull.decided = true;
        if (!(dy > 0 && dy > Math.abs(dx) * 1.5 && e.cancelable && atTop(e.target))) return void (pull = null);
        pull.d = begin(pull.y, pull.t);
      }
      e.preventDefault();
      pull.d!.move(t.clientY, e.timeStamp);
    }, { passive: false });
    const done = () => {
      if (pull?.d?.end()) swallowClick();
      pull = null;
    };
    body.addEventListener('touchend', done);
    body.addEventListener('touchcancel', done);
  };
  // The order system loads with the sheet, not with the phone's page.
  const [client, setClient] = createSignal<typeof import('../trade/client') | null>(null);
  createEffect(() => docked() && !client() && void import('../trade/client').then((m) => setClient(() => m)));
  const counts = (): { positions: number; orders: number } => {
    let positions = 0, orders = 0;
    const trade = client()?.trade;
    if (!trade) return { positions, orders };
    for (const a of trade.accounts()) {
      const st = trade.states()[a.id];
      positions += st?.positions.filter((p) => p.size !== 0).length ?? 0;
      orders += st?.orders.length ?? 0;
    }
    return { positions, orders };
  };

  const show = (type: PanelType) => {
    setMobileMenu(false);
    if (DOCKS.includes(type as Dock)) {
      panelOf(type);
      setSheet(null);
      setDock(type as Dock);
      return;
    }
    const held = Object.values(doc.panels).find((p) => p.type === type);
    if (held) {
      setSheet(held.id);
      return;
    }
    const from = chart();
    const panel = newPanel(type, from ? { link: from.link, market: marketOf(from), timeframe: timeframeOf(from) } : undefined);
    update((d) => addPanel(d, panel, from ? (tabsOf(d.root, from.id)?.id ?? null) : null, 'center'));
    setSheet(panel.id);
  };

  // A workspace with no chart has nowhere to put the menu button, which the
  // chart's toolbar carries: it gets a chart, and the phone its top row back.
  const addChart = () => {
    const panel = newPanel('chart');
    update((d) => addPanel(d, panel, null, 'center'));
    focusPanel(panel.id);
  };

  const overlay = (kind: 'palette' | 'settings' | 'help' | 'referrals') => () => {
    setMobileMenu(false);
    setOverlay({ kind });
  };

  return (
    <>
      <div class="mshell" classList={{ sliding: !!sliding(), side: side() && !!docked() }} ref={shell} style={sliding() ? { '--chart-h': `${sliding()!.chart}px` } : undefined}>
      <Show when={pair().length === 2 && !docked()}>
        <div class="mstack">
          <For each={pair()}>
            {(id, i) => (
              <div class="panelbody" onPointerDown={() => focusPanel(id)}>
                <ChartPanel panel={doc.panels[id] as ChartPanelState} lower={i() === 1} barless={id !== inUse()} paired />
              </div>
            )}
          </For>
        </div>
      </Show>
      <Show when={pair().length < 2 || docked()}>
        {/* Keyed by id: a chart chosen from the menu is that chart, mounted afresh;
            the one left keeps its bars and lets go of its pictures (engine/worker). */}
        <Show
          when={docked() && pair().length === 2 ? inUse() : chart()?.id}
          keyed
          fallback={
            <div class="mempty">
              <p>{tl('This workspace has no chart.')}</p>
              <button class="tb" onClick={addChart}>{tl('Open one')}</button>
            </div>
          }
        >
          {(id) => (
            <div class="panelbody" onPointerDown={() => focusPanel(id)}>
              <PanelView panel={doc.panels[id]!} />
            </div>
          )}
        </Show>
      </Show>

      <Show when={docked()}>
        {(panel) => (
          <section
            class="mdock"
            classList={{ settling: !!sliding()?.settling, folded: folded() }}
            style={((dim: 'height' | 'width', most: number) =>
              sliding()
                ? { [dim]: `${most * 100}%`, transform: `${dim === 'width' ? 'translateX' : 'translateY'}(${Math.round((most - sliding()!.share) * sliding()!.shell)}px)` }
                : share() === FOLDED
                  ? { [dim]: `${foldPx()}px` }
                  : { [dim]: `${Math.round(share() * 100)}%` })(side() ? 'width' : 'height', side() ? MAX_SIDE : MAX_SHARE)
            }
          >
            {/* On its side the grip is the sheet's left edge, and the tabs are tapped, not dragged. */}
            <Show when={side()}>
              <button class="mdock-grip" aria-label={tl(folded() ? 'Open' : 'Fold')} data-tip="Drag to resize, tap to fold or open" onPointerDown={grip} onClick={toggle}>
                <i />
              </button>
            </Show>
            <div class="mdock-head" onPointerDown={(e) => !side() && grip(e)}>
              <Show when={!side()}>
                <button class="mdock-grip" aria-label={tl(folded() ? 'Open' : 'Fold')} data-tip="Drag to resize, tap to fold or open" onClick={toggle}>
                  <i />
                </button>
              </Show>
              <header class="mdock-tabs" role="tablist">
                <For each={DOCKS}>
                  {(d) => (
                    <button role="tab" classList={{ on: dock() === d }} aria-selected={dock() === d} onClick={() => (panelOf(d), setDock(d), folded() && toggle())}>
                      <span>{tl(d === 'trade' ? 'Trade' : 'Positions')}</span>
                      <Show when={d === 'positions' && counts().positions + counts().orders > 0}>
                        <span class="mdock-n">
                          <span>{counts().positions}</span>
                          <Show when={counts().orders}>
                            <span class="dim">· {counts().orders}</span>
                          </Show>
                        </span>
                      </Show>
                    </button>
                  )}
                </For>
                <span class="grow" />
                <button class="iconbtn" aria-label={tl('Close')} onClick={() => setDock(null)}>
                  <Icon name="close" size={15} />
                </button>
              </header>
            </div>
            <Show when={panel().id} keyed>
              {(id) => (
                <div class="panelbody" ref={pullable}>
                  <PanelView panel={doc.panels[id]!} />
                </div>
              )}
            </Show>
          </section>
        )}
      </Show>
      </div>

      <Show when={open()}>
        {(panel) => (
          <section class="msheet">
            <header class="mhead">
              <span class="grow">{panelTitle(panel())}</span>
              <button class="iconbtn" aria-label={tl('Close')} onClick={() => setSheet(null)}>
                <Icon name="close" size={15} />
              </button>
            </header>
            <div class="panelbody">
              <PanelView panel={panel()} />
            </div>
          </section>
        )}
      </Show>

      <Show when={mobileMenu()}>
        <div class="mscrim" onClick={() => setMobileMenu(false)} />
        <nav class="mdrawer">
          {/* Charts have their own section below: `tpo` is one of them, and
              asking for it here would make a new one every time. */}
          <For each={PANEL_TYPES.filter((t) => t !== 'chart' && t !== 'tpo' && mayAdd(t))}>
            {(type) => (
              <button onClick={() => show(type)}>
                <span class="grow">{tl(PANEL_TITLE[type])}</span>
                <Show when={type === 'alerts' && unread() > 0}>
                  <span class="al-badge">{unread()}</span>
                </Show>
              </button>
            )}
          </For>
          <hr />
          <div class="cap">{tl('Charts')}</div>
          <button onClick={newChart}>
            <span class="grow">+ {tl('New chart')}</span>
          </button>
          <button onClick={() => setTwo(pair().length < 2)}>
            <span class="grow">{pair().length === 2 ? tl('One chart on screen') : tl('Two charts, one over the other')}</span>
          </button>
          <Show when={charts().length > 1}>
            <For each={charts()}>
              {(c) => (
                <button classList={{ cur: pair().length === 2 ? pair().includes(c.id) : c.id === chart()?.id }} onClick={() => choose(c.id)}>
                  {panelTitle(c)}
                </button>
              )}
            </For>
            {/* The same switches as a wide screen's Charts on screen menu: all off, each chart is its own. */}
            <div class="cap">{tl('Keep in step')}</div>
            <For each={SYNCS}>
              {(sync) => (
                <button class="msync" role="switch" aria-checked={doc.sync[sync.key]} onClick={() => setSync(sync.key, !doc.sync[sync.key])}>
                  <span class="grow">{tl(sync.label)}</span>
                  <span class="mswitch" classList={{ on: doc.sync[sync.key] }} />
                </button>
              )}
            </For>
          </Show>
          <hr />
          <button
            onClick={() => {
              setTrainingOpen(false);
              setJournalOpen(true);
              setMobileMenu(false);
            }}
          >
            {tl('Journal')}
          </button>
          <button
            onClick={() => {
              setJournalOpen(false);
              setTrainingOpen(true);
              setMobileMenu(false);
            }}
          >
            {tl('Training')}
          </button>
          <button onClick={overlay('palette')}>{tl('Commands')}</button>
          <button onClick={overlay('settings')}>{tl('Settings')}</button>
          <button onClick={overlay('help')}>{tl('Shortcuts')}</button>
          <hr />
          <button class="ref-item" onClick={overlay('referrals')}>
            <Icon name="gift" size={15} />
            <span class="grow">{tl('Support tradoor')}</span>
          </button>
        </nav>
      </Show>
    </>
  );
}
