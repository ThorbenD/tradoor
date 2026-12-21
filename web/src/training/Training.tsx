/**
 * Training, over the workspace: paper trading on Binance's USDT perpetuals,
 * perpetuals at their live prices, through the order system itself — its
 * Trade panel, its positions, orders, history and fills, its lines on the
 * chart — on Training's account, which tradoor's server keeps
 * (trade/venues/paper.ts, bins/server/src/training.rs). So every order sent
 * here tests the order system the real accounts use.
 *
 * The layout is set: the chart — one minute, or longer to read the trend —
 * with indicators and drawings as anywhere and the run's closed trades marked
 * on it; the ticket beside it; the positions and the run's statistics under
 * it. The DOM, closed at first, opens beside the chart and trades too.
 * Kept for an account: until the browser signs in with Telegram, it shows how.
 */
import { createEffect, createMemo, createRoot, createSignal, For, onCleanup, onMount, Show } from 'solid-js';
import { lazy } from '../lib/lazy';
import { createStore } from 'solid-js/store';
import { Portal } from 'solid-js/web';
import { setTrainingOpen, TRAINING_CHART } from '../app/ui';
import { AccountCard } from '../components/Account';
import { api, errorText, type AccountStatus } from '../lib/api';
import { Icon } from '../lib/icons';
import { readJson, writePref } from '../lib/prefs';
import { toast } from '../lib/toasts';
import { equityCurve, groupBy, money, stamp, stats, type Group } from '../journal/model';
import type { ChartPanel } from '../panels/ChartPanel';
import type { DomTrade } from '../panels/DomTrade';
import { DEFAULT_STUDIES, type ChartPanelState, type DomPanelState, type PositionsPanelState, type TradePanelState } from '../workspace/model';
import { readStyles } from '../lib/study-style';
import { detached, holdDetached, setPanelMarket } from '../workspace/store';
import { isChartTimeframe, isTradeBars, tfMs } from '../lib/timeframes';
import { asJournal, candleOf, coinOf, coins, marked, percent, price as fmt, REASON_LABEL, shapes, isTrainingMarket, symbolOfMarket, TRAINING_MARKETS, trainingApi, usd, type History } from './model';
import { tl } from '../lib/i18n';
import { priceDecimals } from '../lib/format';

/** The chart's own settings, kept in this browser: its coin, indicators and view. */
const PANEL_KEY = 'trainingChart';
/** The DOM's settings; the DOM itself is hidden each time Training opens, shown by the toolbar's DOM button. */
const DOM_KEY = 'trainingDom';

// Fetched when Training shows them, not with Training itself.
const DomPanel = lazy(() => import('../panels/DomPanel').then((m) => ({ default: m.DomPanel })));
const SymbolSearch = lazy(() => import('../components/SymbolSearch').then((m) => ({ default: m.SymbolSearch })));
// The order system's panels by the one module the workspace loads them by: no chunk of their own to list at start-up.
const Trading = lazy(() => import('../panels/trading'));
type PhoneView = 'chart' | 'trade' | 'positions';
const PHONE_VIEWS: { id: PhoneView; label: string }[] = [
  { id: 'chart', label: 'Chart' },
  { id: 'trade', label: 'Trade' },
  { id: 'positions', label: 'Positions' },
];
/** Training's account in the order system (trade/protocol's PAPER_ID): not imported, which would split protocol off as a chunk of its own. */
const PAPER_ID = 'paper';
/** Price decimals per coin, as Binance quotes them; another coin's, by its price. */
const DECIMALS: Record<string, number> = { BTCUSDT: 1, ETHUSDT: 2, SOLUSDT: 3 };
const decimals = (symbol: string, price: number) => DECIMALS[symbol] ?? priceDecimals(price);

function startPanel(): ChartPanelState {
  const saved = (readJson(PANEL_KEY) ?? {}) as Partial<ChartPanelState>;
  const market = typeof saved.market === 'string' && isTrainingMarket(saved.market) ? saved.market : TRAINING_MARKETS[0];
  return {
    id: TRAINING_CHART,
    type: 'chart',
    link: null,
    market,
    timeframe: isChartTimeframe(saved.timeframe) ? saved.timeframe : '1m',
    studies: typeof saved.studies === 'string' ? saved.studies : DEFAULT_STUDIES,
    hidden: typeof saved.hidden === 'string' ? saved.hidden : '',
    removed: typeof saved.removed === 'string' ? saved.removed : '',
    studyStyles: readStyles(saved.studyStyles),
    log: saved.log === true,
    paneWeights: typeof saved.paneWeights === 'string' ? saved.paneWeights : '',
    tpo: '',
    footprint: false,
    footprintMode: 'delta',
    footprintUnit: 'coins',
    footprintTicks: 0,
    footprintValueArea: true,
    footprintStats: true,
    footprintProfile: true,
    tpoSettings: {},
    tpoEdits: '',
    legendShut: saved.legendShut === true,
  };
}

function startDom(market: string): DomPanelState {
  const saved = (readJson(DOM_KEY) ?? {}) as Partial<DomPanelState>;
  const ticks = Number(saved.ticks);
  const minUsd = Number(saved.minUsd);
  return {
    id: 'training-dom',
    type: 'dom',
    link: null,
    market,
    timeframe: '1m',
    ticks: Number.isInteger(ticks) && ticks >= 0 ? ticks : 0,
    minUsd: Number.isFinite(minUsd) && minUsd >= 0 ? minUsd : 0,
    unit: saved.unit === 'coins' ? 'coins' : 'usd',
    hidden: typeof saved.hidden === 'string' ? saved.hidden : '',
    resetTrades: Number.isInteger(saved.resetTrades) ? saved.resetTrades! : 0,
    resetProfile: Number.isInteger(saved.resetProfile) ? saved.resetProfile! : 0,
  };
}

/**
 * `chart`: the chart panel, handed in by the page that has it already —
 * imported here, it would pull the whole chart into this lazily loaded view,
 * and the bundler would split the page's own modules apart to share them.
 */
export function Training(props: { chart: typeof ChartPanel }) {
  const [account, setAccount] = createSignal<AccountStatus | null>(null);
  const signedIn = () => !!account()?.account;
  const [history, setHistory] = createSignal<History | null>(null);
  const [error, setError] = createSignal<string | null>(null);

  holdDetached(startPanel());
  const panel = () => detached[TRAINING_CHART]!;
  createEffect(() => {
    const p = panel();
    writePref(PANEL_KEY, JSON.stringify({ market: p.market, timeframe: p.timeframe, studies: p.studies, hidden: p.hidden, removed: p.removed, studyStyles: p.studyStyles, log: p.log, paneWeights: p.paneWeights, legendShut: p.legendShut }));
  });
  const symbol = () => symbolOfMarket(panel().market);

  // The order system's panels on Training's account and the chart's coin; their settings are this browser's.
  const [ticket, setTicket] = createStore<TradePanelState>({ id: 'training-trade', type: 'trade', link: null, market: panel().market, timeframe: '1m' });
  const [below] = createStore<PositionsPanelState>({ id: 'training-positions', type: 'positions', link: null, market: panel().market, timeframe: '1m' });
  createEffect(() => setTicket('market', panel().market));

  // The DOM follows the chart's coin; hidden whenever Training opens, so it opens light.
  const [dom, setDom] = createStore<DomPanelState>(startDom(panel().market));
  createEffect(() => setDom('market', panel().market));
  createEffect(() => writePref(DOM_KEY, JSON.stringify({ ticks: dom.ticks, minUsd: dom.minUsd, unit: dom.unit, hidden: dom.hidden, resetTrades: dom.resetTrades, resetProfile: dom.resetProfile })));
  const [domShown, setDomShown] = createSignal(false);
  /** On a phone, one thing at a time under the chart: the ticket, or the positions and orders; or the chart alone. */
  const [view, setView] = createSignal<PhoneView>('trade');

  // ---------------------------------------------------------------- the order system

  /** The order system, loaded once signed in, with Training's account on. */
  const [os, setOs] = createSignal<typeof import('../trade/client') | null>(null);
  createEffect(() => {
    if (!signedIn() || os()) return;
    void import('../trade/client').then((m) => {
      m.start();
      m.setPaper(true);
      setOs(() => m);
    });
  });
  const paper = () => os()?.trade.states()[PAPER_ID];

  /** The DOM's trading: the order system's, on Training's account, loaded when the DOM opens. */
  const [domTrade, setDomTrade] = createSignal<DomTrade | undefined>(undefined);
  createEffect(() => {
    if (!domShown() || !os()) return;
    let alive = true;
    let dispose: (() => void) | undefined;
    void import('../trade/dom-live').then((m) => alive && createRoot((d) => ((dispose = d), setDomTrade(() => m.liveDomTrade(() => dom.market, 'training-dom', { account: PAPER_ID, testnet: false })))));
    onCleanup(() => {
      alive = false;
      dispose?.();
      setDomTrade(undefined);
    });
  });

  // ---------------------------------------------------------------- the run's closed trades

  /** What closed since the trades were last read, told in a notice each; null before the first read. */
  let seen: number | null = null;
  let loading = false;
  const loadHistory = async (announce: boolean) => {
    if (loading) return;
    loading = true;
    try {
      const h = await trainingApi.history();
      const last = seen;
      if (announce && last !== null) {
        for (const t of h.trades.filter((x) => x.id > last).reverse()) {
          toast({ title: `${coinOf(t.symbol)} ${tl(t.side)} — ${tl(REASON_LABEL[t.reason]).toLowerCase()}`, body: `${money(t.net)} at ${fmt(t.exit, decimals(t.symbol, t.exit))}`, tone: t.net >= 0 ? 'info' : 'warn', way: t.net >= 0 }, 6_000);
        }
      }
      seen = Math.max(seen ?? 0, ...h.trades.map((t) => t.id));
      setHistory(h);
      setError(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      loading = false;
    }
  };
  // Read again when the account's fills change: a close, a stop, a liquidation.
  const lastFill = () => paper()?.fills[0]?.tid ?? 0;
  createEffect(() => {
    lastFill();
    if (signedIn()) void loadHistory(true);
  });

  let asking = false;
  const readAccount = async () => {
    if (asking) return;
    asking = true;
    try {
      setAccount(await api.account());
      setError(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      asking = false;
    }
  };
  onMount(() => {
    void readAccount();
    // Not signed in yet: asked again now and then, for a sign-in in another tab.
    const reader = setInterval(() => !document.hidden && !signedIn() && void readAccount(), 15_000);
    onCleanup(() => {
      clearInterval(reader);
    });
  });

  // ---------------------------------------------------------------- the chart

  const [searching, setSearching] = createSignal(false);
  const other = () => !(TRAINING_MARKETS as readonly string[]).includes(panel().market);
  const toolbar = (
    <>
      <For each={TRAINING_MARKETS}>
        {(m) => (
          <button class="tb" classList={{ on: panel().market === m }} onClick={() => setPanelMarket(TRAINING_CHART, m)}>
            <span>{coinOf(symbolOfMarket(m))}</span>
          </button>
        )}
      </For>
      <Show when={other()}>
        <button class="tb on" onClick={() => setSearching(true)}>
          <span>{coinOf(symbol())}</span>
        </button>
      </Show>
      <button class="tb tr-coins" aria-label={tl('Other coins')} data-tip="Any of Binance's USDT perpetuals" onClick={() => setSearching(true)}>
        <Icon name="search" size={13} />
      </button>
      <span class="dim tr-venue">{tl('Binance perp')}</span>
      <span class="sep" />
      <Show when={searching()}>
        <Portal>
          <SymbolSearch
            initial=""
            title={tl('Training coin')}
            current={panel().market}
            timeframe={panel().timeframe}
            exchange="binance"
            perp
            only={(p) => isTrainingMarket(p.market)}
            onClose={() => setSearching(false)}
            onSelect={(m) => {
              setSearching(false);
              if (isTrainingMarket(m)) setPanelMarket(TRAINING_CHART, m);
            }}
          />
        </Portal>
      </Show>
    </>
  );
  const tools = (
    <>
      <button class="tb tr-dom-toggle" classList={{ on: domShown() }} data-tip="The order book beside the chart: click a bid or an ask to rest an order there" onClick={() => setDomShown((v) => !v)}>
        <span>DOM</span>
      </button>
    </>
  );
  const runTrades = () => (history()?.run === history()?.current ? (history()?.trades ?? []) : []);
  // The run's closed trades only: the position, its exits and the orders are the order system's lines.
  // Drawn again only when they change.
  // Ticks and ranges cut no clock: a trade is marked at its own second.
  const step = () => (isTradeBars(panel().timeframe) ? 1_000 : tfMs(panel().timeframe));
  const overlay = createMemo(() => shapes(runTrades(), symbol(), step()), [], { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) });
  /** The details over a marked candle: the trades entered or closed there. */
  const hover = (time: number) => {
    const list = marked(runTrades(), symbol(), candleOf(time, step()), step());
    if (list.length === 0) return null;
    const d = decimals(symbol(), list[0]!.entry);
    return (
      <For each={list}>
        {(t) => (
          <div class="tc">
            <div class="tc-head">
              <b class={t.side === 'long' ? 'bull' : 'bear'}>
                {t.side === 'long' ? '▲' : '▼'} {coinOf(t.symbol)} {t.side} {t.leverage}×
              </b>
              <span class="dim">{tl(REASON_LABEL[t.reason])}</span>
            </div>
            <div>
              <span class="dim">{tl('Entry')}</span> {fmt(t.entry, d)} <span class="dim">{stamp(t.openedAt)}</span>
            </div>
            <div>
              <span class="dim">{tl('Exit')}</span> {fmt(t.exit, d)} <span class="dim">{stamp(t.closedAt)}</span>
            </div>
            <div>
              <span class="dim">{tl('Size')}</span> {coins(t.qty)} {coinOf(t.symbol)} · <span class="dim">{tl('margin')}</span> {usd(t.margin)}
            </div>
            <div>
              <span class="dim">{tl('Net')}</span> <b classList={{ bull: t.net > 0, bear: t.net < 0 }}>{money(t.net)}</b> ({percent(t.margin > 0 ? t.net / t.margin : 0)}) ·{' '}
              <span class="dim">{tl('fees')}</span> {usd(t.fees)}
            </div>
          </div>
        )}
      </For>
    );
  };

  // ---------------------------------------------------------------- reset

  const [sure, setSure] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  let sureTimer: ReturnType<typeof setTimeout> | undefined;
  const reset = async () => {
    if (!sure()) {
      setSure(true);
      sureTimer = setTimeout(() => setSure(false), 4_000);
      return;
    }
    clearTimeout(sureTimer);
    setSure(false);
    setBusy(true);
    try {
      await trainingApi.reset();
      seen = null;
      setHistory(null);
      await loadHistory(false);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  onCleanup(() => clearTimeout(sureTimer));

  const unrealized = () => paper()?.positions.reduce((n, p) => n + p.pnl, 0) ?? 0;
  /** Positions open, for the phone's Positions tab. */
  const held = () => paper()?.positions.filter((p) => p.size !== 0).length ?? 0;

  return (
    <section class="journal training">
      <header class="jr-head">
        <span class="jr-title">{tl('Training')}</span>
        <Show when={signedIn() && paper()}>
          {(s) => (
            <span class="tr-worth num">
              <span>
                <span class="dim">{tl('Equity')}</span> {usd(s().value)}
              </span>
              <span classList={{ bull: unrealized() > 0, bear: unrealized() < 0 }}>
                <span class="dim">{tl('Unrealized')}</span> {money(unrealized())}
              </span>
              <span>
                <span class="dim">{tl('Available')}</span> {usd(s().withdrawable)}
              </span>
              <Show when={history()}>{(h) => <span class="dim">{tl('Run')} {h().current}</span>}</Show>
            </span>
          )}
        </Show>
        <span class="grow" />
        <Show when={signedIn()}>
          <button class="tb" classList={{ 'jr-delete': true, sure: sure() }} disabled={busy()} data-tip="Start again at 100,000: open positions and orders go, this run's trades stay in the statistics" onClick={() => void reset()}>
            <Icon name="reset" size={12} />
            <span>{sure() ? tl('Reset to 100,000?') : tl('Reset')}</span>
          </button>
        </Show>
        <button class="iconbtn" aria-label={tl('Close training')} data-tip="Back to the charts" onClick={() => setTrainingOpen(false)}>
          <Icon name="close" size={15} />
        </button>
      </header>
      {/* Over the top of Training, not in its flow: coming and going, it moved the chart and ticket 28 px each time. */}
      <div class="tr-fail-host">
        <Show when={error()}>
          {(e) => (
            <div class="banner jr-fail" role="alert">
              <span class="tr-fail-text">▲ {e()}</span>
              <button class="tb" onClick={() => void (signedIn() ? loadHistory(false) : readAccount())}>
                <span>{tl('Try again')}</span>
              </button>
            </div>
          )}
        </Show>
      </div>
      <Show when={account()} fallback={<p class="jr-empty muted">{error() ? tl('Not read yet. Asking again shortly…') : tl('Reading…')}</p>}>
        <Show
          when={signedIn()}
          fallback={
            <div class="jr-body">
              <div class="jr-gate">
                <h2>{tl('Sign in with Telegram to train')}</h2>
                <p class="muted">
                  {tl("Training trades any of Binance's USDT perpetuals at their live prices, with 100,000 USDT to start and up to 100x, on tradoor's own order system: market, limit and stop orders, TWAP, chase and scale, a take profit and stop loss, liquidation, fees and funding as Binance has them. Every trade is kept with your account, to look back on.")}
                </p>
                <AccountCard onSignedIn={() => void readAccount()} />
              </div>
            </div>
          }
        >
          <div class="tr-body" classList={{ 'with-dom': domShown(), 'phone-chart': view() === 'chart', 'phone-trade': view() === 'trade', 'phone-positions': view() === 'positions' }}>
            <div class="tr-chart">
              <props.chart panel={panel()} training={{ toolbar, tools, overlay, hover }} />
            </div>
            <Show when={domShown()}>
              <div class="tr-dom">
                <DomPanel panel={dom} trade={domTrade()} patch={(p) => setDom(p)} />
              </div>
            </Show>
            <div class="tr-ticket">
              <Show when={os()}>
                <Trading panel={ticket} />
              </Show>
            </div>
            <div class="tr-tabs">
              <Show when={os()}>
                <Trading panel={below} extra={{ label: 'Statistics', view: () => <Statistics history={history()} onRun={(run) => void trainingApi.history(run).then(setHistory, (e) => setError(errorText(e)))} /> }} />
              </Show>
            </div>
          </div>
          <nav class="tr-views" role="tablist" aria-label={tl('Training')}>
            <For each={PHONE_VIEWS}>
              {(v) => (
                <button role="tab" aria-selected={view() === v.id} classList={{ on: view() === v.id }} onClick={() => setView(v.id)}>
                  <span>{tl(v.label)}</span>
                  <Show when={v.id === 'positions' && held()}>
                    <span class="tr-count num">
                      <span>{held()}</span>
                    </span>
                  </Show>
                </button>
              )}
            </For>
          </nav>
        </Show>
      </Show>
    </section>
  );
}

// ---------------------------------------------------------------- the statistics

function Statistics(props: { history: History | null; onRun: (run: number) => void }) {
  const trades = () => (props.history?.trades ?? []).map(asJournal);
  const s = createMemo(() => stats(trades()));
  const curve = createMemo(() => equityCurve(trades()));
  const raw = () => props.history?.trades ?? [];
  const fees = () => raw().reduce((a, t) => a + t.fees, 0);
  const funding = () => raw().reduce((a, t) => a + t.funding, 0);
  const runs = () => {
    const h = props.history;
    if (!h) return [];
    const listed = h.runs.map((r) => r.run);
    return listed.includes(h.current) ? listed : [h.current, ...listed];
  };
  const cards = (): [string, string, string?][] => [
    ['Net P&L', money(s().totalPnl), s().totalPnl > 0 ? 'bull' : s().totalPnl < 0 ? 'bear' : ''],
    ['Win rate', `${s().winRate.toFixed(1)}%`, ''],
    ['Wins / losses', `${s().wins} / ${s().losses}`],
    ['Trades', String(s().closed)],
    ['Profit factor', s().profitFactor === null ? '—' : s().profitFactor!.toFixed(2)],
    ['Avg win', money(s().avgWin), 'bull'],
    ['Avg loss', money(-s().avgLoss), 'bear'],
    ['Best', money(s().best), 'bull'],
    ['Worst', money(s().worst), 'bear'],
    ['Max drawdown', money(-s().maxDrawdown), 'bear'],
    ['Streak', s().streak ? `${s().streak} ${s().streakKind === 'win' ? 'wins' : 'losses'}` : '—'],
    ['Avg hold', s().avgHoldHours === null ? '—' : s().avgHoldHours! < 1 ? `${Math.round(s().avgHoldHours! * 60)} min` : `${s().avgHoldHours!.toFixed(1)} h`],
    ['Fees paid', money(-fees()), 'bear'],
    ['Funding', money(funding())],
  ];
  const groups = (): [string, Group[]][] => [
    ['By coin', groupBy(trades(), (t) => coinOf(symbolOfMarket(t.market)))],
    ['By side', groupBy(trades(), (t) => t.side)],
    ['By how it ended', groupBy(trades(), (t) => t.strategy)],
  ];
  const path = () => {
    const pts = [{ at: 0, total: 0 }, ...curve()];
    const lo = Math.min(0, ...pts.map((p) => p.total));
    const hi = Math.max(0, ...pts.map((p) => p.total));
    const span = hi - lo || 1;
    return {
      line: pts.map((p, i) => `${((i / Math.max(1, pts.length - 1)) * 600).toFixed(1)},${(150 - ((p.total - lo) / span) * 140 - 5).toFixed(1)}`).join(' '),
      zero: (150 - ((0 - lo) / span) * 140 - 5).toFixed(1),
      up: (pts[pts.length - 1]?.total ?? 0) >= 0,
    };
  };
  return (
    <div class="tr-stats">
      <div class="tr-runs">
        <span class="dim">{tl('Run')}</span>
        <select class="dinput" value={props.history?.run ?? ''} onChange={(e) => props.onRun(Number(e.currentTarget.value))}>
          <For each={runs()}>
            {(r) => (
              <option value={r}>
                #{r}
                {r === props.history?.current ? tl(' (now)') : ''}
              </option>
            )}
          </For>
        </select>
      </div>
      <Show when={s().closed > 0} fallback={<p class="jr-empty muted">{tl('No trade closed in this run yet: the statistics fill in as trades close.')}</p>}>
        <div class="tr-cards num">
          <For each={cards()}>
            {([label, v, tone]) => (
              <div class="tr-card">
                <span class="dim">{label}</span>
                <b class={tone ?? ''}>{v}</b>
              </div>
            )}
          </For>
        </div>
        <svg class="tr-curve" viewBox="0 0 600 150" preserveAspectRatio="none" aria-label={tl('Equity curve')}>
          <line x1="0" x2="600" y1={path().zero} y2={path().zero} class="tr-zero" />
          <polyline points={path().line} class={path().up ? 'bull' : 'bear'} fill="none" vector-effect="non-scaling-stroke" />
        </svg>
        <div class="tr-groups">
          <For each={groups()}>
            {([title, rows]) => (
              <table class="jr-table num">
                <thead>
                  <tr>
                    <th>{title}</th>
                    <th>{tl('Trades')}</th>
                    <th>{tl('Win rate')}</th>
                    <th>{tl('Net')}</th>
                  </tr>
                </thead>
                <tbody>
                  <For each={rows}>
                    {(g) => (
                      <tr>
                        <td>{g.key}</td>
                        <td>{g.trades}</td>
                        <td>{g.winRate.toFixed(0)}%</td>
                        <td classList={{ bull: g.pnl > 0, bear: g.pnl < 0 }}>{money(g.pnl)}</td>
                      </tr>
                    )}
                  </For>
                </tbody>
              </table>
            )}
          </For>
        </div>
      </Show>
    </div>
  );
}
