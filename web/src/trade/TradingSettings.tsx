/**
 * Settings' trading accounts: the accounts in this browser, each with its
 * exchange's mark, adding one in two steps (the exchange, then how its key is
 * made), how the keys are kept, and the guards every order passes.
 */
import { createSignal, For, onMount, Show } from 'solid-js';
import { EXCHANGES, ExchangeLogo } from '../lib/exchanges';
import { VenueLogo } from './venue-logo';
import { AccountRow, AddAccount, GuardsBox, Vault, type NetTag } from './AccountsView';
import { addAccountAsked, askAddAccount, chartPrefs, closePrefs, DEFAULT_PARTS, DEFAULT_PROTECT, protectPrefs, setChartPrefs, setClosePrefs, setJournalSync, setProtectPrefs, start, journalSync, trade, type FillMarks, type ProtectPrefs } from './client';
import { WheelNum } from './WheelNum';
import { Group, Line } from './rows';
import { Switch } from '../components/controls';
import { addable, VENUE_LIST, VENUE_NAME, type Venue } from './protocol';
import { everyExchange } from './present';
import { session } from '../lib/owner';
import { setSettingsSection } from '../app/ui';
import { tl, tlf } from '../lib/i18n';
import { toast } from '../lib/toasts';
import './trade.css';

const TABS = [
  { id: 'accounts', label: 'Accounts' },
  { id: 'keys', label: 'Keys' },
  { id: 'guards', label: 'Guards' },
  { id: 'closing', label: 'Closing' },
  { id: 'journal', label: 'Journal' },
  { id: 'chart', label: 'Chart' },
  { id: 'protect', label: 'Protection' },
] as const;

const ABOUT: Record<Venue, string> = {
  hyperliquid: 'Your wallet approves a trading key once. It places and cancels orders; it cannot withdraw.',
  lighter: 'An API key on your Lighter account, made here. Orders only, never a withdrawal.',
  bitget: 'An API key made on Bitget, with trading on and withdrawals off. Live only.',
  gate: 'An API key made on Gate, with perpetual futures trading on and withdrawals off. Live only.',
  paper: 'Training: paper money on Binance prices, kept by tradoor.',
};

export default function TradingSettings() {
  onMount(start);
  const [tab, setTab] = createSignal<(typeof TABS)[number]['id']>('accounts');
  /** Adding one: null shows the list, 'pick' the exchanges, an exchange its details. */
  const [adding, setAdding] = createSignal<null | 'pick' | Venue>(null);
  /** The network the account being added goes on, shown by its exchange's name. */
  const [net, setNet] = createSignal<NetTag | null>(null);
  /** An account just added while the keys have no passphrase: a word on the optional third layer, never turned on by itself. */
  const [remind, setRemind] = createSignal(false);
  const added = () => (setAdding(null), setRemind(trade.vault().kind !== 'passphrase'));
  // Opened from a Trade panel's "Add account": straight to the exchanges.
  onMount(() => addAccountAsked() && (setAdding('pick'), askAddAccount(false)));
  return (
    <div class="om-settings">
      <div class="om-tabs" role="tablist">
        <For each={TABS}>
          {(t) => (
            <button role="tab" classList={{ on: tab() === t.id }} aria-selected={tab() === t.id} onClick={() => (setTab(t.id), setAdding(null))}>
              {tl(t.label)}
            </button>
          )}
        </For>
      </div>

      <Show when={tab() === 'accounts'}>
        <Show
          when={adding()}
          fallback={
            <div class="om-set">
              <Show when={remind() && trade.vault().kind !== 'passphrase' && trade.accounts().some((a) => a.mode !== 'watch')}>
                <Group title="Optional">
                  <Line title="A lock password for this browser" desc="Your keys are already kept under two layers of encryption. An optional lock password adds a third and locks the keys after a while with no order: worth it on a shared or portable computer. It is not your exchange’s API passphrase.">
                    <div class="om-remind">
                      <button class="dbtn" onClick={() => setRemind(false)}>
                        <span>{tl('Not now')}</span>
                      </button>
                      <button class="dbtn primary" onClick={() => (setRemind(false), setTab('keys'))}>
                        <span>{tl('Set a lock password')}</span>
                      </button>
                    </div>
                  </Line>
                </Group>
              </Show>
              <Group
                title="Accounts"
                aside={
                  <button class="dbtn primary om-add-acc" onClick={() => setAdding('pick')}>
                    + {tl('Add account')}
                  </button>
                }
              >
                <Show when={trade.accounts().length} fallback={<Line title="No trading account yet" desc={everyExchange() ? 'Add one to trade from a Trade panel: Hyperliquid and Lighter by your wallet, Bitget and Gate by an API key.' : 'Add one to trade from a Trade panel: Bitget by an API key. Or learn the order system in Training first, on paper money.'} />}>
                  <For each={trade.accounts()}>{(a) => <AccountRow a={a} />}</For>
                </Show>
              </Group>
            </div>
          }
        >
          {(step) => (
            <Show
              when={step() !== 'pick' && (step() as Venue)}
              fallback={
                <div class="om-step">
                  <h3>{tl('Which exchange?')}</h3>
                  <div class="om-venues">
                    <For each={addable(everyExchange())}>
                      {(v) => (
                        <button class="om-venue" onClick={() => (session() || import.meta.env.DEV ? setAdding(v) : setSettingsSection('account'))}>
                          <VenueLogo venue={v} size={30} />
                          <span class="om-venue-name">{VENUE_NAME[v]}</span>
                          <span class="dim">{tl(ABOUT[v])}</span>
                        </button>
                      )}
                    </For>
                  </div>
                  <Show when={!session() && !import.meta.env.DEV}>
                    <p class="dim">{tl('Sign in with Telegram to add a trading account.')}</p>
                  </Show>
                  <button class="tb" onClick={() => setAdding(null)}>
                    ← {tl('Back')}
                  </button>
                </div>
              }
            >
              {(v) => (
                <div class="om-step">
                  <div class="om-step-head">
                    <VenueLogo venue={v()} size={26} />
                    <h3>{VENUE_NAME[v()]}</h3>
                    <Show when={net()}>{(n) => <span class={`om-nettag ${n().live ? 'live' : 'test'}`}><span>{n().name}</span></span>}</Show>
                    <span class="spacer" />
                    <button class="tb" onClick={() => setAdding('pick')}>
                      {tl('Change')}
                    </button>
                  </div>
                  <AddAccount venue={v()} onNetwork={setNet} onDone={added} />
                  <button class="tb" onClick={() => setAdding(null)}>
                    ← {tl('Back to the accounts')}
                  </button>
                </div>
              )}
            </Show>
          )}
        </Show>
      </Show>
      <Show when={tab() === 'keys'}>
        <Vault />
      </Show>
      <Show when={tab() === 'guards'}>
        <GuardsBox />
      </Show>
      <Show when={tab() === 'closing'}>
        <Closing />
      </Show>
      <Show when={tab() === 'journal'}>
        <JournalBox />
      </Show>
      <Show when={tab() === 'chart'}>
        <ChartLook />
      </Show>
      <Show when={tab() === 'protect'}>
        <Protection />
      </Show>
    </div>
  );
}

/** Liquidation protection: on or off, how near it warns and acts, and what it does. */
function Protection() {
  const o = protectPrefs;
  const ACTIONS: { id: ProtectPrefs['action']; label: string; tip: string }[] = [
    { id: 'reduce', label: 'Reduce', tip: 'Close part of the position at the market, again each time it comes back near' },
    { id: 'margin', label: 'Add margin', tip: 'Add margin from what is free to an isolated position (Hyperliquid); a reduce where it cannot' },
    { id: 'close', label: 'Close all', tip: 'Close the whole position at the market' },
    { id: 'none', label: 'Warn only', tip: 'Warn, and leave the rest to the guard stop' },
  ];
  return (
    <div class="om-set">
      <Group title="Liquidation">
        <Line title="Protect positions from liquidation" desc="A stop kept just before the liquidation price, on the exchange, so it works with tradoor closed; a warning when the price comes near; and, nearer still, the action below.">
          <Switch on={o().on} label={tl('Protect positions from liquidation')} onChange={(on) => setProtectPrefs({ on })} />
        </Line>
        <Line title="Distances" desc="How far from the liquidation price, as a share of the price." off={!o().on} stack>
          <div class="om-protect-grid">
            <WheelNum label="Guard stop" tip="How far before the liquidation price the guard stop sits" value={o().buffer} set={(v) => setProtectPrefs({ buffer: v })} step={0.1} min={0.2} max={10} digits={1} unit="%" disabled={!o().on} />
            <WheelNum label="Warn at" tip="Warn when the price is this near liquidation" value={o().warn} set={(v) => setProtectPrefs({ warn: v })} step={0.5} min={1} max={30} digits={1} unit="%" disabled={!o().on} />
            <WheelNum label="Act at" tip="Act when the price is this near liquidation" value={o().act} set={(v) => setProtectPrefs({ act: v })} step={0.1} min={0.5} max={20} digits={1} unit="%" disabled={!o().on} />
          </div>
        </Line>
        <Line title="Action" desc="What it does once the price is as near as Act at." off={!o().on} stack>
          <div class="om-seg">
            <For each={ACTIONS}>
              {(x) => (
                <button classList={{ on: o().action === x.id }} disabled={!o().on} data-tip={tl(x.tip)} onClick={() => setProtectPrefs({ action: x.id })}>
                  {tl(x.label)}
                </button>
              )}
            </For>
          </div>
        </Line>
        <Show when={o().action === 'reduce' || o().action === 'margin'}>
          <Line title={o().action === 'margin' ? 'Each step' : 'Each reduce'} desc="How much it does each time, and how many times while the price stays near." off={!o().on} stack>
            <div class="om-protect-grid">
              <Show when={o().action === 'margin'}>
                <WheelNum label="Add" tip="USD each step adds to the position's margin, from what is free" value={o().addUsd} set={(v) => setProtectPrefs({ addUsd: v })} step={10} min={1} max={100_000} digits={0} unit="$" disabled={!o().on} />
              </Show>
              <WheelNum label="Close" tip="The share of the position each reduce closes" value={o().part} set={(v) => setProtectPrefs({ part: v })} step={5} min={5} max={100} digits={0} unit="%" disabled={!o().on} />
              <WheelNum label="At most" tip="How many times it reduces while the price stays near" value={o().times} set={(v) => setProtectPrefs({ times: v })} step={1} min={1} max={10} digits={0} unit="×" disabled={!o().on} />
            </div>
          </Line>
        </Show>
      </Group>
      <div class="om-foot">
        <button class="tb" onClick={() => setProtectPrefs(DEFAULT_PROTECT)}>
          {tl('Back to the defaults')}
        </button>
      </div>
    </div>
  );
}

/** How the order system draws on the chart: its fills, its lines, the market preview, and whether amounts show. */
function ChartLook() {
  const FILLS: { id: FillMarks; label: string; tip: string }[] = [
    { id: 'arrows', label: '↑ ↓ Arrows', tip: 'A slim arrow under the bar for a buy, over it for a sell' },
    { id: 'triangles', label: '▲ ▼ Triangles', tip: 'A solid triangle under the bar for a buy, over it for a sell' },
    { id: 'badges', label: 'B  S', tip: 'A B or an S in a box of its colour' },
    { id: 'quote', label: 'Price', tip: 'The price it filled at, in a box of its colour' },
  ];
  const BANDS = [
    { id: 'full', label: 'Full width' },
    { id: 'half', label: '1/2' },
    { id: 'quarter', label: '1/4' },
  ] as const;
  const SIDES = [
    { id: 'left', label: 'Left' },
    { id: 'right', label: 'Right' },
  ] as const;
  return (
    <div class="om-set">
      <Group title="Fills">
        <Line title="Fills on the chart" desc="Arrows: one for each fill, stacked on a busy bar. B S and Price: fills in the same minute share one box with their count; click it to open." stack>
          <div class="om-seg">
            <For each={FILLS}>
              {(f) => (
                <button classList={{ on: chartPrefs().fills === f.id }} data-tip={tl(f.tip)} onClick={() => setChartPrefs({ fills: f.id })}>
                  {tl(f.label)}
                </button>
              )}
            </For>
          </div>
        </Line>
      </Group>
      <Group title="Lines">
        <Line title="Line width" desc="The position, orders and previews, and the band a dragged take profit or stop shades: across the chart, or half or a quarter of it.">
          <div class="om-seg">
            <For each={BANDS}>
              {(b) => (
                <button classList={{ on: chartPrefs().band === b.id }} onClick={() => setChartPrefs({ band: b.id })}>
                  {tl(b.label)}
                </button>
              )}
            </For>
          </div>
        </Line>
        <Line title="Side" desc="Left puts the position tag at the right end of the line, pointing left; Right at its left end.">
          <div class="om-seg">
            <For each={SIDES}>
              {(b) => (
                <button classList={{ on: chartPrefs().bandSide === b.id }} onClick={() => setChartPrefs({ bandSide: b.id })}>
                  {tl(b.label)}
                </button>
              )}
            </For>
          </div>
        </Line>
        <Line title="Market order preview" desc="Where a market long and a market short would fill, as two lines. Pressing the mouse wheel on a chart switches it too.">
          <Switch on={chartPrefs().marketLines} label={tl('Market order preview')} onChange={(on) => setChartPrefs({ marketLines: on })} />
        </Line>
      </Group>
      <Group title="Privacy">
        <Line title="Hide amounts" desc="Balances, sizes and P&L show as ★★★ on the chart and in the Trade and Positions panels: for a stream or a screenshot. Prices stay. The eye in those panels turns it on and off.">
          <Switch on={chartPrefs().hide} label={tl('Hide amounts')} onChange={(hide) => setChartPrefs({ hide })} />
        </Line>
      </Group>
    </div>
  );
}

/** The trades kept in the journal as they fill, or not; and taking all of them out. */
function JournalBox() {
  const [sure, setSure] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const wipe = async () => {
    if (!sure()) return void setSure(true);
    setBusy(true);
    try {
      const { journalApi } = await import('../journal/model');
      const r = await journalApi.removeSynced();
      toast({ tone: 'info', title: tl('Journal'), body: tlf('{0} exchange trades deleted', r.deleted) });
    } catch (e) {
      toast({ tone: 'warn', title: tl('Not deleted'), body: e instanceof Error ? e.message : String(e) });
    }
    setBusy(false);
    setSure(false);
  };
  return (
    <div class="om-set">
      <Group title="Journal">
        <Line title="Keep my trades in the journal" desc="Each position from open to close becomes a journal trade, from the exchange fills. Needs a signed-in account. Off, nothing new is written; what is there stays. A trade deleted in the journal is not written again.">
          <Switch on={journalSync()} label={tl('Keep my trades in the journal')} onChange={setJournalSync} />
        </Line>
        <Line title="Delete the exchange trades" desc="Every trade written from the exchange fills. Trades written by hand stay.">
          <button class="tb" classList={{ danger: sure() }} disabled={busy()} onClick={() => void wipe()} onPointerLeave={() => setSure(false)}>
            {sure() ? tl('Delete them all for good') : tl('Delete')}
          </button>
        </Line>
      </Group>
    </div>
  );
}

/** How the positions list closes one: ask first or not, and the parts it offers. */
function Closing() {
  const set = (i: number, v: string) => {
    const list = [...closePrefs().parts];
    list[i] = Number(v);
    setClosePrefs({ parts: list });
  };
  return (
    <div class="om-set">
      <Group title="Closing">
        <Line title="Ask before a position closes" desc="Off, Close and each part close at the market on the first click.">
          <Switch on={closePrefs().confirm} label={tl('Ask before a position closes')} onChange={(confirm) => setClosePrefs({ confirm })} />
        </Line>
        <Line title="Circuit breaker in the top bar" desc="One click and a confirm cancel an account's orders and close all its positions at the market.">
          <Switch on={closePrefs().breaker} label={tl('Circuit breaker in the top bar')} onChange={(breaker) => setClosePrefs({ breaker })} />
        </Line>
        <Line title="Parts to close" desc="The percentages Close % offers, of what the position holds; 100% is the Close button.">
          <div class="om-pcts">
            <For each={closePrefs().parts}>
              {(x, i) => <input class="box num" inputmode="numeric" value={x} onChange={(e) => set(i(), e.currentTarget.value)} />}
            </For>
            <span class="unit">%</span>
          </div>
        </Line>
      </Group>
      <div class="om-foot">
        <button class="tb" onClick={() => setClosePrefs({ parts: DEFAULT_PARTS, confirm: true })}>
          {tl('Back to 10, 25, 50, 75, 100% and asking')}
        </button>
      </div>
    </div>
  );
}
