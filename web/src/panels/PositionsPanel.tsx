/**
 * Every account's positions, open orders, order history, trades and what
 * tradoor did, a tab each — all accounts together, with a column saying
 * whose, or one chosen in the toolbar. A position closes at the market or
 * halves; its take profit and stop are set in place; an order is cancelled
 * with a click; and the kill switch cancels every order and closes every
 * position of every account that trades.
 */
import { createEffect, createMemo, createResource, createSignal, For, type JSXElement, lazy, on, onCleanup, onMount, Show } from 'solid-js';
import { Portal } from 'solid-js/web';
import { formatClock, formatDateTime } from '../lib/timezone';
import { readJson, writePref } from '../lib/prefs';
import { toast } from '../lib/toasts';
import { Slider } from '../trade/Slider';
import { cancel, closePrefs, exits, liqOf, flatten, history, order, placeOf, protectPrefs, start, trade } from '../trade/client';
import { distance, exitPnl, markOf } from '../trade/liq';
import { coins, pct, price, usd } from '../trade/format';
import { isExit, type AccountRef, type Fill, type OpenOrder, type PastOrder, type Position } from '../trade/protocol';
import '../trade/trade.css';
import type { PositionsPanelState } from '../workspace/model';
import { AlgoList } from '../trade/AlgoForm';
import { AccountPicker, useAccount, venueMarket } from './TradePanel';
import { setPanelMarket, targetChart } from '../workspace/store';
import { fillFocus, pickPrice, setFillOnChart, setPositionsPanels } from '../app/ui';
import { tl, tlf, tlx } from '../lib/i18n';

/** A coin in a row: a click shows it on the chart last used, as the account's own exchange lists it. */
function Coin(props: { a: AccountRef; coin: string; children?: JSXElement; /** A position's side: a bar before the coin, green long, red short. */ long?: boolean }) {
  const show = async () => {
    const chart = targetChart();
    const m = await venueMarket(props.a, props.coin);
    if (!chart) return toast({ tone: 'warn', title: 'No chart to show it on', body: 'Open a chart panel first' });
    if (!m) return toast({ tone: 'warn', title: tlf('No {0} chart', props.coin), body: tlf('tradoor has no market for {0} on this exchange', props.coin) });
    setPanelMarket(chart.id, m);
  };
  return (
    <td class="om-coin" classList={{ 'om-long': props.long === true, 'om-short': props.long === false }} title={props.long === undefined ? undefined : tl(props.long ? 'Long' : 'Short')}>
      <button class="om-coinlink" data-tip={tlf('Show {0} on the chart', props.coin)} onClick={() => void show()}>
        {props.coin}
      </button>
      {props.children}
    </td>
  );
}

type Tab = 'positions' | 'orders' | 'history' | 'fills' | 'algos' | 'activity';
const PnlCard = lazy(() => import('../trade/PnlCard').then((m) => ({ default: m.PnlCard })));
const TABS: { id: Tab; label: string }[] = [
  { id: 'positions', label: 'Positions' },
  { id: 'orders', label: 'Orders' },
  { id: 'history', label: 'Order history' },
  { id: 'fills', label: 'Trades' },
  { id: 'algos', label: 'Algos' },
  { id: 'activity', label: 'Activity' },
];

export default function PositionsPanel(props: { panel: PositionsPanelState }) {
  onMount(start);
  // Kept in this browser: what loads first carries none of the order system.
  const tabKey = `positionsTab:${props.panel.id}`;
  const stored = readJson(tabKey) as Tab;
  const [tab, setTab] = createSignal<Tab>(TABS.some((t) => t.id === stored) ? stored : 'positions');
  const pickTab = (t: Tab) => (setTab(t), writePref(tabKey, JSON.stringify(t)));
  const { chosen, pick } = useAccount(props.panel.id);
  const shown = createMemo(() => trade.accounts().filter((a) => !chosen() || a.id === chosen()));
  const many = () => !chosen() && trade.accounts().length > 1;
  const rows = <T,>(get: (a: AccountRef) => T[]) => shown().flatMap((a) => get(a).map((item) => ({ a, item })));
  const positions = createMemo(() => rows((a) => (trade.states()[a.id]?.positions ?? []).filter((p) => p.size !== 0)));
  const orders = createMemo(() => rows((a) => trade.states()[a.id]?.orders ?? []).sort((x, y) => y.item.time - x.item.time));
  const fills = createMemo(() => rows((a) => trade.states()[a.id]?.fills ?? []).sort((x, y) => y.item.time - x.item.time).slice(0, 500));
  // A fill's mark clicked on a chart: its trades, here, lit up a moment and brought into view.
  setPositionsPanels((n) => n + 1);
  onCleanup(() => setPositionsPanels((n) => n - 1));
  const [lit, setLit] = createSignal<Set<string>>(new Set());
  let unlight: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    on(fillFocus, (f) => {
      if (!f) return;
      if (chosen() && chosen() !== f.account) pick(f.account);
      pickTab('fills');
      setLit(new Set(f.tids.map((t) => `${f.account}|${t}`)));
      clearTimeout(unlight);
      unlight = setTimeout(() => setLit(new Set<string>()), 4_000);
      requestAnimationFrame(() => document.querySelector(`[data-panel="${props.panel.id}"] tr.om-lit, .om-fills tr.om-lit`)?.scrollIntoView({ block: 'center', behavior: 'smooth' }));
    }, { defer: true }),
  );
  onCleanup(() => clearTimeout(unlight));
  const [confirm, setConfirm] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const trading = () => shown().some((a) => a.mode === 'trade');
  createEffect(() => !trading() && setConfirm(false));
  const total = () => shown().reduce((s, a) => s + (trade.states()[a.id]?.value ?? 0), 0);
  const running = () => trade.algos().filter((x) => (x.status === 'running' || x.status === 'paused') && shown().some((a) => a.id === x.spec.account)).length;
  return (
    <div class="panelcol tradepanel">
      <div class="toolbar">
        <For each={TABS}>
          {(t) => (
            <button class="tb" classList={{ on: tab() === t.id }} onClick={() => pickTab(t.id)}>
              {tl(t.label)}
              <Show when={t.id === 'positions' && positions().length > 0}>
                <span class="om-n">{positions().length}</span>
              </Show>
              <Show when={t.id === 'orders' && orders().length > 0}>
                <span class="om-n">{orders().length}</span>
              </Show>
              <Show when={t.id === 'algos' && running() > 0}>
                <span class="om-n">{running()}</span>
              </Show>
            </button>
          )}
        </For>
        <span class="spacer" />
        <Show when={trade.accounts().length}>
          <span class="num dim om-total" data-tip="What the accounts shown are worth together">
            {usd(total())}
          </span>
          <AccountPicker all value={chosen()} onPick={pick} />
        </Show>
        <Show when={trading() && (positions().length > 0 || orders().length > 0)}>
          <Show
            when={confirm()}
            fallback={
              <button class="tb om-kill" data-tip={chosen() ? "Cancel this account's orders and close its positions at the market" : 'Cancel every order and close every position, in every account that trades'} onClick={() => setConfirm(true)}>
                {tl('Kill switch')}
              </button>
            }
          >
            <button
              class="tb om-kill on"
              disabled={busy()}
              onClick={async () => {
                setBusy(true);
                const no = await flatten(chosen() || null, null);
                setBusy(false);
                setConfirm(false);
                toast(no ? { tone: 'warn', title: 'Not all closed', body: no } : { tone: 'info', title: 'Kill switch', body: 'Every order cancelled, every position closed' }, no ? 12_000 : 5_000);
              }}
            >
              {chosen() ? tl('Cancel all and close all?') : tl('Every account: cancel all and close all?')}
            </button>
            <button class="tb" onClick={() => setConfirm(false)}>
              {tl('No')}
            </button>
          </Show>
        </Show>
      </div>
      <Show when={trade.ready()} fallback={<p class="empty">{tl('Opening the accounts…')}</p>}>
        <Show when={trade.accounts().length} fallback={<p class="empty">{tl('Add an account in a Trade panel (its Accounts button) to see its positions here.')}</p>}>
          <div class="om-table">
            <Show when={tab() === 'positions'}>
              <Positions list={positions()} many={many()} />
            </Show>
            <Show when={tab() === 'orders'}>
              <Orders list={orders()} many={many()} />
            </Show>
            <Show when={tab() === 'history'}>
              <History accounts={shown()} many={many()} />
            </Show>
            <Show when={tab() === 'fills'}>
              <Fills list={fills()} many={many()} lit={lit()} />
            </Show>
            <Show when={tab() === 'activity'}>
              <Activity accounts={shown()} many={many()} />
            </Show>
            <Show when={tab() === 'algos'}>
              <Show when={trade.algos().some((x) => shown().some((a) => a.id === x.spec.account))} fallback={<p class="empty">{tl('Chases, TWAPs, scales and swarms started from a Trade panel show here while they run.')}</p>}>
                <div class="om-algos-tab">
                  <AlgoList account={chosen() || undefined} all />
                </div>
              </Show>
            </Show>
          </div>
        </Show>
      </Show>
    </div>
  );
}

const marketOf = (a: AccountRef, coin: string) => trade.markets()[placeOf(a)]?.get(coin);
const dec = (a: AccountRef, coin: string) => marketOf(a, coin)?.szDecimals ?? 4;
const mark = (a: AccountRef, coin: string) => {
  const b = trade.books()[placeOf(a)]?.[coin];
  return b && b.bid > 0 && b.ask > 0 ? (b.bid + b.ask) / 2 : null;
};

function Who(props: { a: AccountRef; many: boolean }) {
  return (
    <Show when={props.many}>
      <td class="om-who" data-tip={`${props.a.venue} · ${props.a.owner}`}>
        {props.a.label}
      </td>
    </Show>
  );
}

function Positions(props: { list: { a: AccountRef; item: Position }[]; many: boolean }) {
  const byKey = createMemo(() => new Map(props.list.map((r) => [`${r.a.id}|${r.item.coin}`, r])));
  const keys = createMemo(() => [...byKey().keys()]);
  return (
    <Show when={props.list.length} fallback={<p class="empty">{tl('No open positions.')}</p>}>
      <table class="om-positions">
        <thead>
          <tr>
            <Show when={props.many}>
              <th>{tl('Account')}</th>
            </Show>
            <th>{tl('Position')}</th>
            <th class="num">{tl('PnL')}</th>
            <th class="num">{tl('Entry')} · {tl('Mark')}</th>
            <th class="num">{tl('Liquidation')}</th>
            <th class="num">TP / SL</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {/* By account and coin, so a new price updates a row in place: an open TP/SL field or Share card stays open. */}
          <For each={keys()}>{(k) => <Show when={byKey().get(k)}>{(r) => <PositionRow a={r().a} p={r().item} many={props.many} />}</Show>}</For>
        </tbody>
      </table>
    </Show>
  );
}

function PositionRow(props: { a: AccountRef; p: Position; many: boolean }) {
  const p = () => props.p;
  const a = () => props.a;
  const trading = () => a().mode === 'trade';
  const exitOrders = () => (trade.states()[a().id]?.orders ?? []).filter((o) => o.coin === p().coin && isExit(o));
  /** A closing order for less than the position: one of several take profits or stops. */
  const partial = (o: OpenOrder) => !o.positionTpsl && o.size < Math.abs(p().size) * 0.999;
  const tpNow = () => exitOrders().find((o) => /take profit/i.test(o.kind) && !partial(o))?.trigger ?? null;
  const slNow = () => exitOrders().find((o) => /stop/i.test(o.kind) && !partial(o))?.trigger ?? null;
  /** The partial ones, each its own small line in the card with its share. */
  const partials = (side: 'tp' | 'sl') => exitOrders().filter((o) => partial(o) && (side === 'tp') === /take profit/i.test(o.kind));
  /** How much of the position each box closes: a quarter, half, three quarters or all of it. */
  const [share, setShare] = createSignal(1);
  /** The TP / SL card, open under its cell: where it goes on the screen. */
  const [editing, setEditing] = createSignal<{ top?: number; bottom?: number; right: number } | null>(null);
  const [tp, setTp] = createSignal('');
  const [sl, setSl] = createSignal('');
  /** The box a chart click fills. */
  const [focused, setFocused] = createSignal<'tp' | 'sl' | null>(null);
  const openEditor = (el: HTMLElement) => {
    const r = el.getBoundingClientRect();
    setTp(tpNow() ? String(tpNow()) : '');
    setSl(slNow() ? String(slNow()) : '');
    setFocused(null);
    setShare(1);
    // Under the cell where it fits, else over it: near the screen's foot its buttons fell off the bottom.
    const right = Math.max(8, innerWidth - r.right);
    setEditing(innerHeight - r.bottom >= 360 ? { top: r.bottom + 4, right } : { bottom: Math.max(8, innerHeight - r.top + 4), right });
  };
  /** What the position makes or loses closed at a price, after the taker fee (Hyperliquid's base tier). */
  const at = (px: number) => exitPnl({ entry: p().entry, size: p().size, margin: p().margin, price: px, fee: a().venue === 'hyperliquid' ? 0.00045 : 0 });
  /** The mark on the side the position gains (true) or loses (false); null at the entry or unknown. */
  const gaining = () => {
    const m = mark(a(), p().coin);
    return m === null || m === p().entry ? null : m > p().entry === p().size > 0;
  };
  const exitAt = at;
  /** Where closing makes nothing: the entry moved by the taker fee paid in and again out. */
  const breakEven = () => {
    const f = a().venue === 'hyperliquid' ? 0.00045 : 0;
    return p().size > 0 ? (p().entry * (1 + f)) / (1 - f) : (p().entry * (1 - f)) / (1 + f);
  };
  /** An estimate, in the colour of what it does. */
  const Est = (q: { at: number }) => {
    const e = () => at(q.at);
    return (
      <span class="num" classList={{ bull: e().pnl >= 0, bear: e().pnl < 0 }}>
        {usd(e().pnl, true)}
      </span>
    );
  };
  /** Against the price now, as the exchange takes them: a long's TP over it and its stop under it, a short's
   *  the other way. A stop past the entry, locking in a gain, is a stop all the same. The wrong way is said, not sent. */
  const wrong = (side: 'tp' | 'sl', px: number) => {
    const now = mark(a(), p().coin) ?? 0;
    return px > 0 && now > 0 && ((side === 'tp') === (p().size > 0)) === px < now;
  };
  const wrongSide = () => wrong('tp', Number(tp())) || wrong('sl', Number(sl()));
  const guess = (side: 'tp' | 'sl', px: number, share = 1) => {
    if (!(px > 0)) return side === 'tp' ? tl('No take profit') : tl('No stop');
    if (wrong(side, px)) return tlf(side === 'tp' ? "A {0}'s take profit goes {1} the price now ({2})" : "A {0}'s stop goes {1} the price now ({2})", tl(p().size > 0 ? 'long' : 'short'), tl((side === 'tp') === (p().size > 0) ? 'above' : 'below'), price(mark(a(), p().coin) ?? 0));
    const e = at(px);
    return `${usd(e.pnl * share, true)}${e.roe !== null ? ` (${pct(e.roe * share)})` : ''}`;
  };
  const [busy, setBusy] = createSignal(false);
  const [card, setCard] = createSignal(false);
  /** The part of it a click asks to close, waiting on a yes; the menu of parts open. */
  const [asking, setAsking] = createSignal<number | null>(null);
  const [parts, setParts] = createSignal(false);
  const want = (f: number) => {
    setParts(false);
    if (closePrefs().confirm) setAsking(f);
    else void close(f);
  };
  const close = async (f: number) => {
    setAsking(null);
    setBusy(true);
    const no = f >= 1 ? await flatten(a().id, p().coin) : await order(a().id, { coin: p().coin, buy: p().size < 0, size: Math.abs(p().size) * f, kind: 'market', reduceOnly: true });
    setBusy(false);
    // Refused, it says so where it was asked: the row alone would look as if nothing happened.
    if (no) toast({ tone: 'warn', title: tlf('{0} not closed', p().coin), body: no }, 10_000);
  };
  return (
    <tr>
      <Who a={a()} many={props.many} />
      {/* Two lines a cell: what matters on top, what explains it under. */}
      <Coin a={a()} coin={p().coin} long={p().size > 0}>
        <span class="om-side-pill">{tl(p().size > 0 ? 'Long' : 'Short')}</span>
        <span class="dim">{p().leverage}×</span>
        <span class="om-sub num">
          {coins(Math.abs(p().size), dec(a(), p().coin))} {p().coin} · {usd(p().value)} · {usd(p().margin)} {p().cross ? tl('cross') : tl('iso')}
        </span>
      </Coin>
      <td class="num om-pnl" classList={{ bull: p().pnl > 0, bear: p().pnl < 0 }}>
        <b>{usd(p().pnl, true)}</b>
        <span class="om-sub">{pct(p().roe)}</span>
      </td>
      <td class="num">
        {price(p().entry)}
        <span class="om-sub" classList={{ bull: gaining() === true, bear: gaining() === false }}>
          {price(mark(a(), p().coin))}
        </span>
      </td>
      <td class="num om-liq" data-tip={p().liquidation ? 'Liquidation, as the exchange gives it' : 'Liquidation, estimated from the leverage'}>
        {p().liquidation ? '' : '≈ '}
        {price(liqOf(a(), p()))}
        <Show when={liqOf(a(), p())}>
          {(liq) => {
            const d = () => distance(markOf(p()), liq());
            const guarded = () => protectPrefs().on && a().mode === 'trade';
            return (
              <span class="om-sub" classList={{ 'om-shield': guarded(), warn: guarded() && d() < protectPrefs().warn / 100, bad: guarded() && d() < protectPrefs().act / 100 }} data-tip={guarded() ? tlf('Protected from liquidation: a guard stop {0}% before it, a warning at {1}%, action at {2}% (Settings › Trading › Protection)', protectPrefs().buffer, protectPrefs().warn, protectPrefs().act) : undefined}>
                <Show when={guarded()}>
                  <svg viewBox="0 0 24 24" width="10" height="10" aria-hidden="true">
                    <path d="M12 3l7 3v5c0 4.5-3 8-7 10-4-2-7-5.5-7-10V6z" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round" />
                  </svg>
                </Show>
                {tlf('{0}% away', (d() * 100).toFixed(1))}
              </span>
            );
          }}
        </Show>
      </td>
      <td class="om-tpsl-cell">
        {/* What is set, each with what it makes or loses: clicked, a card to set them. */}
        <button class="om-tpsl" disabled={!trading()} data-tip="Set the position's take profit and stop" onClick={(e) => openEditor(e.currentTarget)}>
          {/* A grid of three columns (name, price, estimate): TP and SL line up even when one is not set. */}
          <b class="bull">TP</b>
          <span class="num">
            {tpNow() ? price(tpNow()) : '—'}
            <Show when={partials('tp').length}>{(n) => <span class="dim"> +{n()}</span>}</Show>
          </span>
          <Show when={tpNow()} fallback={<span />}>
            {(x) => <Est at={x()} />}
          </Show>
          <b class="bear">SL</b>
          <span class="num">
            {slNow() ? price(slNow()) : '—'}
            <Show when={partials('sl').length}>{(n) => <span class="dim"> +{n()}</span>}</Show>
          </span>
          <Show when={slNow()} fallback={<span />}>
            {(x) => <Est at={x()} />}
          </Show>
        </button>
        <Show when={editing()}>
          {(at) => (
            <Portal>
              <div class="om-tpsl-card" style={{ top: at().top !== undefined ? `${at().top}px` : undefined, bottom: at().bottom !== undefined ? `${at().bottom}px` : undefined, right: `${at().right}px` }} onKeyDown={(e) => e.key === 'Escape' && setEditing(null)}>
                <div class="om-tpsl-head">
                  <b>
                    {p().coin} {tl(p().size > 0 ? 'long' : 'short')}
                  </b>
                  <span class="dim num">
                    {price(p().entry)} → {price(mark(a(), p().coin))}
                  </span>
                </div>
                {/* How much of the position both close: all of it replaces the ones for all of it, a part is added beside the others. */}
                <div class="om-tpsl-size">
                  <span class="dim">{tl('Size')}</span>
                  <span class="num">
                    <b>{share() === 1 ? tl('All') : `${Math.round(share() * 100)}%`}</b> · {coins(Math.abs(p().size) * share(), dec(a(), p().coin))} {p().coin}
                  </span>
                  <div class="om-tpsl-slider">
                    <Slider value={share()} set={(f) => setShare(Math.max(0.01, f))} marks always tip="Of the position: drag, click, or the mouse wheel (Shift 5%)" />
                  </div>
                </div>
                <For each={[['tp', 'TP', tp, setTp], ['sl', 'SL', sl, setSl]] as const}>
                  {([side, name, value, set]) => (
                    <div class="om-tpsl-field" classList={{ [side]: true, picking: focused() === side }}>
                      <b>{name}</b>
                      <input
                        class="box num"
                        inputmode="decimal"
                        placeholder={tl('Price or click the chart')}
                        value={value()}
                        onInput={(e) => set(e.currentTarget.value)}
                        {...pickPrice((v) => set(String(Number(v.toPrecision(6)))))}
                        onFocus={() => (setFocused(side), pickPrice((v) => set(String(Number(v.toPrecision(6))))).onFocus())}
                      />
                      <span class="om-tpsl-line">
                        {/* The stop moved to where the position came in: at the entry, or where closing makes nothing after fees. */}
                        <Show when={side === 'sl'}>
                          <button class="om-tpsl-quick" data-tip="Stop at the entry price" onClick={() => set(String(p().entry))}>
                            {tl('Entry')}
                          </button>
                          <button class="om-tpsl-quick" data-tip="Stop where closing makes nothing, after the fees in and out" onClick={() => set(String(Number(breakEven().toPrecision(6))))}>
                            B/E
                          </button>
                        </Show>
                        <span class="om-tpsl-est num">{value() ? guess(side, Number(value()), share()) : ''}</span>
                      </span>
                      <For each={partials(side)}>
                        {(o) => (
                          <span class="om-tpsl-part num">
                            {name} {Math.round((o.size / Math.abs(p().size)) * 100)}% · {price(o.trigger)}
                            <span classList={{ bull: exitAt(o.trigger ?? 0).pnl >= 0, bear: exitAt(o.trigger ?? 0).pnl < 0 }}>{usd(exitAt(o.trigger ?? 0).pnl * (o.size / Math.abs(p().size)), true)}</span>
                            <button class="tb" data-tip="Cancel it" onClick={() => void cancel(a().id, [{ coin: o.coin, oid: o.oid }]).then((no) => no && toast({ tone: 'warn', title: tlf('{0} not changed', p().coin), body: no }, 10_000))}>
                              ✕
                            </button>
                          </span>
                        )}
                      </For>
                    </div>
                  )}
                </For>
                <div class="om-tpsl-acts">
                  <button class="tb" onClick={() => setEditing(null)}>
                    {tl('Cancel')}
                  </button>
                  <button
                    class="om-tpsl-save"
                    disabled={busy() || wrongSide()}
                    onClick={async () => {
                      setBusy(true);
                      const t = Number(tp()) > 0 ? Number(tp()) : null;
                      const s = Number(sl()) > 0 ? Number(sl()) : null;
                      // Both for all of it go together; a part goes on its own, and a part placed clears its box for the next.
                      const no = share() === 1 ? await exits(a().id, p().coin, t, s) : ((t !== null ? await exits(a().id, p().coin, t, null, share()) : null) ?? (s !== null ? await exits(a().id, p().coin, null, s, share()) : null));
                      setBusy(false);
                      if (no) return void toast({ tone: 'warn', title: tlf('{0} not changed', p().coin), body: no }, 10_000);
                      setEditing(null);
                    }}
                  >
                    {tlx('button', 'Set')}
                  </button>
                </div>
              </div>
            </Portal>
          )}
        </Show>
      </td>
      <td class="om-acts">
        <button class="tb" data-tip="A picture of the position, to share" onClick={() => setCard(true)}>
          {tl('Share')}
        </button>
        <Show when={card()}>
          <Portal>
            <PnlCard account={a()} position={p()} mark={mark(a(), p().coin)} onClose={() => setCard(false)} />
          </Portal>
        </Show>
        <Show when={trading()}>
          <Show
            when={asking()}
            fallback={
              <span class="om-parts-wrap">
                <button class="tb om-part-btn" classList={{ on: parts() }} disabled={busy()} data-tip="Close part of it at the market" onClick={() => setParts(!parts())}>
                  {tl('Close %')}
                </button>
                <Show when={parts()}>
                  <div class="om-parts" onPointerLeave={() => setParts(false)}>
                    <For each={closePrefs().parts.filter((x) => x < 100)}>{(x) => <button onClick={() => want(x / 100)}>{x}%</button>}</For>
                  </div>
                </Show>
                <button class="tb om-close-btn" disabled={busy()} data-tip="Close at the market, and cancel this coin's orders" onClick={() => want(1)}>
                  {tlx('position', 'Close')}
                </button>
              </span>
            }
          >
            {(f) => (
              <span class="om-ask">
                <span>
                  {f() >= 1 ? tlf('Close all of {0}?', p().coin) : tlf('Close {0}% of {1}?', Math.round(f() * 100), p().coin)}
                </span>
                <button class="tb om-yes" disabled={busy()} onClick={() => void close(f())}>
                  {tl('Yes')}
                </button>
                <button class="tb" onClick={() => setAsking(null)}>
                  {tl('No')}
                </button>
              </span>
            )}
          </Show>
        </Show>
      </td>
    </tr>
  );
}

function OrderCells(props: { a: AccountRef; o: OpenOrder }) {
  const o = () => props.o;
  return (
    <>
      <Coin a={props.a} coin={o().coin} />
      <td>
        {o().kind}
        {o().reduceOnly ? <span class="dim"> · {tl('reduce')}</span> : ''}
        {o().tif === 'Alo' ? <span class="dim"> · {tl('post')}</span> : ''}
      </td>
      <td classList={{ bull: o().buy, bear: !o().buy }}>{o().buy ? tl('Buy') : tl('Sell')}</td>
      <td class="num">{/market/i.test(o().kind) ? tl('Market') : price(o().price)}</td>
      <td class="num">{o().trigger ? `${/above/i.test(o().triggerCondition) ? '≥ ' : /below/i.test(o().triggerCondition) ? '≤ ' : ''}${price(o().trigger)}` : '—'}</td>
      <td class="num">{coins(o().origSize || o().size, dec(props.a, o().coin))}</td>
    </>
  );
}

function Orders(props: { list: { a: AccountRef; item: OpenOrder }[]; many: boolean }) {
  const [busy, setBusy] = createSignal(false);
  const cancelAll = async () => {
    setBusy(true);
    const by = new Map<string, { coin: string; oid: number }[]>();
    for (const r of props.list) if (r.a.mode === 'trade') by.set(r.a.id, [...(by.get(r.a.id) ?? []), { coin: r.item.coin, oid: r.item.oid }]);
    const no = (await Promise.all([...by].map(([id, list]) => cancel(id, list)))).filter(Boolean);
    if (no.length) toast({ tone: 'warn', title: 'Not all cancelled', body: no.join('; ') }, 10_000);
    setBusy(false);
  };
  return (
    <Show when={props.list.length} fallback={<p class="empty">{tl('No open orders.')}</p>}>
      <table>
        <thead>
          <tr>
            <th class="num">{tl('Time')}</th>
            <Show when={props.many}>
              <th>{tl('Account')}</th>
            </Show>
            <th>{tl('Coin')}</th>
            <th>{tl('Kind')}</th>
            <th>{tl('Side')}</th>
            <th class="num">{tl('Price')}</th>
            <th class="num">{tlx('order', 'Trigger')}</th>
            <th class="num">{tl('Size')}</th>
            <th class="num">{tl('Filled')}</th>
            <th class="num">
              <Show when={props.list.some((r) => r.a.mode === 'trade')}>
                <button class="tb" disabled={busy()} data-tip="Cancel every open order shown" onClick={() => void cancelAll()}>
                  {tl('Cancel all')}
                </button>
              </Show>
            </th>
          </tr>
        </thead>
        <tbody>
          <For each={props.list}>
            {(r) => (
              <tr>
                <td class="num dim">{formatClock(r.item.time)}</td>
                <Who a={r.a} many={props.many} />
                <OrderCells a={r.a} o={r.item} />
                <td class="num dim">{r.item.origSize > 0 ? pct((r.item.origSize - r.item.size) / r.item.origSize, false) : '—'}</td>
                <td class="om-acts">
                  <Show when={r.a.mode === 'trade'}>
                    <button class="tb" data-tip="Cancel this order" onClick={() => void cancel(r.a.id, [{ coin: r.item.coin, oid: r.item.oid }]).then((no) => no && toast({ tone: 'warn', title: 'Not cancelled', body: no }, 10_000))}>
                      {tl('Cancel')}
                    </button>
                  </Show>
                </td>
              </tr>
            )}
          </For>
        </tbody>
      </table>
    </Show>
  );
}

/** Orders no longer open, read from each exchange when the tab opens. */
function History(props: { accounts: AccountRef[]; many: boolean }) {
  const [list, { refetch }] = createResource(
    () => props.accounts.map((a) => a.id).join() || ' ',
    async () => {
      const all = await Promise.all(props.accounts.map(async (a) => (await history(a.id)).map((item) => ({ a, item }))));
      return all.flat().sort((x, y) => y.item.statusTime - x.item.statusTime).slice(0, 1000);
    },
  );
  const statusText = (s: string) => s.replace(/([A-Z])/g, ' $1').replace(/-/g, ' ').toLowerCase();
  return (
    <>
      <div class="om-refresh">
        <button class="tb" onClick={() => void refetch()}>
          {tl('Refresh')}
        </button>
        <span class="dim">{list.loading ? tl('Reading…') : tlf('{0} orders', list()?.length ?? 0)}</span>
        <Show when={props.accounts.some((a) => a.venue === 'lighter' && a.mode === 'watch')}>
          <span class="dim">· {tl('a watched Lighter account shows no orders: Lighter shows them to its key only')}</span>
        </Show>
      </div>
      <Show when={list()?.length} fallback={<p class="empty">{list.loading ? '' : tl('No past orders.')}</p>}>
        <table>
          <thead>
            <tr>
              <th class="num">{tl('Time')}</th>
              <Show when={props.many}>
                <th>{tl('Account')}</th>
              </Show>
              <th>{tl('Coin')}</th>
              <th>{tl('Kind')}</th>
              <th>{tl('Side')}</th>
              <th class="num">{tl('Price')}</th>
              <th class="num">{tlx('order', 'Trigger')}</th>
              <th class="num">{tl('Size')}</th>
              <th>{tl('Status')}</th>
            </tr>
          </thead>
          <tbody>
            <For each={list()}>
              {(r: { a: AccountRef; item: PastOrder }) => (
                <tr>
                  <td class="num dim">{formatDateTime(r.item.statusTime)}</td>
                  <Who a={r.a} many={props.many} />
                  <OrderCells a={r.a} o={r.item} />
                  <td classList={{ bull: r.item.status === 'filled', warn: /reject|margin|canceled-/i.test(r.item.status) }}>{statusText(r.item.status)}</td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </Show>
    </>
  );
}

/** A trade's fill on the chart: its market on the chart last used, its bar brought into view and marked. */
async function showFill(a: AccountRef, f: Fill): Promise<void> {
  const chart = targetChart();
  const m = await venueMarket(a, f.coin);
  if (!chart) return void toast({ tone: 'warn', title: 'No chart to show it on', body: 'Open a chart panel first' });
  if (!m) return void toast({ tone: 'warn', title: tlf('No {0} chart', f.coin), body: tlf('tradoor has no market for {0} on this exchange', f.coin) });
  setPanelMarket(chart.id, m);
  setFillOnChart({ chart: chart.id, market: m, time: f.time, tid: String(f.tid) });
}

function Fills(props: { list: { a: AccountRef; item: Fill }[]; many: boolean; lit: Set<string> }) {
  return (
    <Show when={props.list.length} fallback={<p class="empty">{tl('No trades yet.')}</p>}>
      <table class="om-fills">
        <thead>
          <tr>
            <th class="num">{tl('Time')}</th>
            <Show when={props.many}>
              <th>{tl('Account')}</th>
            </Show>
            <th>{tl('Coin')}</th>
            <th>{tl('Direction')}</th>
            <th class="num">{tl('Price')}</th>
            <th class="num">{tl('Size')}</th>
            <th class="num">{tl('Value')}</th>
            <th class="num">{tl('Fee')}</th>
            <th class="num">{tl('Closed PnL')}</th>
          </tr>
        </thead>
        <tbody>
          <For each={props.list}>
            {(r) => (
              <tr class="om-fillrow" classList={{ 'om-lit': props.lit.has(`${r.a.id}|${r.item.tid}`) }} data-tip={tl('Show it on the chart')} onClick={(e) => !(e.target as HTMLElement).closest('button') && void showFill(r.a, r.item)}>
                <td class="num dim">{formatDateTime(r.item.time)}</td>
                <Who a={r.a} many={props.many} />
                <Coin a={r.a} coin={r.item.coin} />
                <td classList={{ bull: r.item.buy, bear: !r.item.buy }}>
                  {r.item.dir} <span class="dim">{r.item.crossed ? tl('taker') : tl('maker')}</span>
                </td>
                <td class="num">{price(r.item.price)}</td>
                <td class="num">{coins(r.item.size, dec(r.a, r.item.coin))}</td>
                <td class="num">{usd(r.item.size * r.item.price)}</td>
                <td class="num dim">{usd(r.item.fee)}</td>
                <td class="num" classList={{ bull: r.item.pnl > 0, bear: r.item.pnl < 0 }}>
                  {r.item.pnl ? usd(r.item.pnl, true) : '—'}
                </td>
              </tr>
            )}
          </For>
        </tbody>
      </table>
    </Show>
  );
}

function Activity(props: { accounts: AccountRef[]; many: boolean }) {
  const ids = () => new Set(props.accounts.map((a) => a.id));
  const byId = () => new Map(trade.accounts().map((a) => [a.id, a]));
  const list = () => trade.activity().filter((x) => ids().has(x.account));
  return (
    <Show when={list().length} fallback={<p class="empty">{tl('Orders sent from tradoor show here, with how long the exchange took to answer.')}</p>}>
      <table>
        <thead>
          <tr>
            <th class="num">{tl('Time')}</th>
            <Show when={props.many}>
              <th>{tl('Account')}</th>
            </Show>
            <th>{tl('What')}</th>
            <th>{tl('Result')}</th>
            <th class="num">{tl('Took')}</th>
          </tr>
        </thead>
        <tbody>
          <For each={list()}>
            {(x) => (
              <tr>
                <td class="num dim">{formatClock(x.at)}</td>
                <Show when={props.many}>
                  <td class="om-who">{byId().get(x.account)?.label ?? ''}</td>
                </Show>
                <td>{x.what}</td>
                <td classList={{ warn: x.state === 'refused', dim: x.state === 'sent' }}>{x.state === 'sent' ? tl('Sent…') : x.state === 'ok' ? x.detail || tl('Done') : x.detail}</td>
                <td class="num dim">{x.state === 'sent' || x.late ? '' : `${x.ms} ms`}</td>
              </tr>
            )}
          </For>
        </tbody>
      </table>
    </Show>
  );
}
