/**
 * Settings' trading accounts: the accounts in this browser, each with its
 * exchange's mark, adding one in two steps (the exchange, then how its key is
 * made), how the keys are kept, and the guards every order passes.
 */
import { createSignal, For, onMount, Show } from 'solid-js';
import { EXCHANGES, ExchangeLogo } from '../lib/exchanges';
import { AccountRow, AddAccount, GuardsBox, Vault } from './AccountsView';
import { addAccountAsked, askAddAccount, chartPrefs, closePrefs, DEFAULT_PARTS, DEFAULT_PROTECT, protectPrefs, setChartPrefs, setClosePrefs, setJournalSync, setProtectPrefs, start, journalSync, trade, type FillMarks, type ProtectPrefs } from './client';
import { WheelNum } from './WheelNum';
import { VENUE_LIST, VENUE_NAME, type Venue } from './protocol';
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
  bitget: 'An API key made on Bitget, with trading on and withdrawals off. Demo or real.',
  gate: 'An API key made on Gate, with perpetual futures trading on and withdrawals off. Testnet or real.',
};

export default function TradingSettings() {
  onMount(start);
  const [tab, setTab] = createSignal<(typeof TABS)[number]['id']>('accounts');
  /** Adding one: null shows the list, 'pick' the exchanges, an exchange its details. */
  const [adding, setAdding] = createSignal<null | 'pick' | Venue>(null);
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
        <span class="om-testnet">Testnet</span>
      </div>

      <Show when={tab() === 'accounts'}>
        <Show
          when={adding()}
          fallback={
            <>
              <button class="om-addbtn" onClick={() => setAdding('pick')}>
                + {tl('Add account')}
              </button>
              <Show when={trade.accounts().length} fallback={<p class="om-none">{tl('No trading account yet. Add one to trade from a Trade panel.')}</p>}>
                <div class="om-acc-head">
                  <span>{tl('Account')}</span>
                  <span>{tl('Value')}</span>
                </div>
                <div class="om-accounts">
                  <For each={trade.accounts()}>{(a) => <AccountRow a={a} />}</For>
                </div>
              </Show>
            </>
          }
        >
          {(step) => (
            <Show
              when={step() !== 'pick' && (step() as Venue)}
              fallback={
                <div class="om-step">
                  <h3>{tl('Which exchange?')}</h3>
                  <div class="om-venues">
                    <For each={VENUE_LIST}>
                      {(v) => (
                        <button class="om-venue" onClick={() => setAdding(v)}>
                          <ExchangeLogo exchange={EXCHANGES[v]} size={30} />
                          <span class="om-venue-name">{VENUE_NAME[v]}</span>
                          <span class="dim">{tl(ABOUT[v])}</span>
                        </button>
                      )}
                    </For>
                  </div>
                  <button class="tb" onClick={() => setAdding(null)}>
                    ← {tl('Back')}
                  </button>
                </div>
              }
            >
              {(v) => (
                <div class="om-step">
                  <div class="om-step-head">
                    <ExchangeLogo exchange={EXCHANGES[v()]} size={26} />
                    <h3>{VENUE_NAME[v()]}</h3>
                    <span class="spacer" />
                    <button class="tb" onClick={() => setAdding('pick')}>
                      {tl('Change')}
                    </button>
                  </div>
                  <AddAccount venue={v()} />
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
    <div class="om-closing om-protect">
      <label class="om-check">
        <input type="checkbox" checked={o().on} onChange={(e) => setProtectPrefs({ on: e.currentTarget.checked })} />
        {tl('Protect positions from liquidation')}
      </label>
      <p class="dim">{tl('A stop kept just before the liquidation price, on the exchange, so it works with tradoor closed; a warning when the price comes near; and, nearer still, part of the position closed at the market.')}</p>
      <div class="om-protect-grid" classList={{ off: !o().on }}>
        <WheelNum label="Guard stop" tip="How far before the liquidation price the guard stop sits" value={o().buffer} set={(v) => setProtectPrefs({ buffer: v })} step={0.1} min={0.2} max={10} digits={1} unit="%" disabled={!o().on} />
        <WheelNum label="Warn at" tip="Warn when the price is this near liquidation" value={o().warn} set={(v) => setProtectPrefs({ warn: v })} step={0.5} min={1} max={30} digits={1} unit="%" disabled={!o().on} />
        <WheelNum label="Act at" tip="Act when the price is this near liquidation" value={o().act} set={(v) => setProtectPrefs({ act: v })} step={0.1} min={0.5} max={20} digits={1} unit="%" disabled={!o().on} />
      </div>
      <div class="om-seg om-fillmarks" classList={{ off: !o().on }}>
        <For each={ACTIONS}>
          {(x) => (
            <button classList={{ on: o().action === x.id }} disabled={!o().on} data-tip={tl(x.tip)} onClick={() => setProtectPrefs({ action: x.id })}>
              {tl(x.label)}
            </button>
          )}
        </For>
      </div>
      <Show when={o().action === 'reduce' || o().action === 'margin'}>
        <div class="om-protect-grid" classList={{ off: !o().on }}>
          <Show when={o().action === 'margin'}>
            <WheelNum label="Add" tip="USD each step adds to the position's margin, from what is free" value={o().addUsd} set={(v) => setProtectPrefs({ addUsd: v })} step={10} min={1} max={100_000} digits={0} unit="$" disabled={!o().on} />
          </Show>
          <WheelNum label="Close" tip="The share of the position each reduce closes" value={o().part} set={(v) => setProtectPrefs({ part: v })} step={5} min={5} max={100} digits={0} unit="%" disabled={!o().on} />
          <WheelNum label="At most" tip="How many times it reduces while the price stays near" value={o().times} set={(v) => setProtectPrefs({ times: v })} step={1} min={1} max={10} digits={0} unit="×" disabled={!o().on} />
        </div>
      </Show>
      <button class="tb" onClick={() => setProtectPrefs(DEFAULT_PROTECT)}>
        {tl('Back to the defaults')}
      </button>
    </div>
  );
}

/** How the order system draws on the chart: its fills, and whether amounts show. */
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
    <div class="om-closing">
      <div>
        <h3>{tl('Fills on the chart')}</h3>
        <p class="dim">{tl('Arrows: one for each fill, stacked on a busy bar. B S and Price: fills in the same minute share one box with their count; click it to open.')}</p>
        <div class="om-seg om-fillmarks">
          <For each={FILLS}>
            {(f) => (
              <button classList={{ on: chartPrefs().fills === f.id }} data-tip={tl(f.tip)} onClick={() => setChartPrefs({ fills: f.id })}>
                {tl(f.label)}
              </button>
            )}
          </For>
        </div>
      </div>
      <div>
        <h3>{tl('Order lines')}</h3>
        <p class="dim">{tl('The position, orders, previews and the band a dragged take profit or stop shades: across the chart, or half or a quarter of it at one side; Left puts the position tag at the right end of the line, pointing left; Right at its left end.')}</p>
        <div class="om-seg om-fillmarks">
          <For each={BANDS}>
            {(b) => (
              <button classList={{ on: chartPrefs().band === b.id }} onClick={() => setChartPrefs({ band: b.id })}>
                {tl(b.label)}
              </button>
            )}
          </For>
        </div>
        <div class="om-seg om-fillmarks" style={{ 'margin-top': '6px' }}>
          <For each={SIDES}>
            {(b) => (
              <button classList={{ on: chartPrefs().bandSide === b.id }} onClick={() => setChartPrefs({ bandSide: b.id })}>
                {tl(b.label)}
              </button>
            )}
          </For>
        </div>
      </div>
      <label class="om-check">
        <input type="checkbox" checked={chartPrefs().hide} onChange={(e) => setChartPrefs({ hide: e.currentTarget.checked })} />
        {tl('Hide amounts')}
      </label>
      <p class="dim">{tl('Balances, sizes and P&L show as ★★★ on the chart and in the Trade and Positions panels: for a stream or a screenshot. Prices stay. The eye in those panels turns it on and off.')}</p>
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
    <div class="om-closing">
      <label class="om-check">
        <input type="checkbox" checked={journalSync()} onChange={(e) => setJournalSync(e.currentTarget.checked)} />
        {tl('Keep my trades in the journal')}
      </label>
      <p class="dim">{tl('Each position from open to close becomes a journal trade, from the exchange fills. Needs a signed-in account. Off, nothing new is written; what is there stays.')}</p>
      <p class="dim">{tl('A trade deleted in the journal stays deleted: it is not written again.')}</p>
      <button class="tb" classList={{ danger: sure() }} disabled={busy()} onClick={() => void wipe()} onPointerLeave={() => setSure(false)}>
        {sure() ? tl('Delete them all for good') : tl('Delete every exchange trade from the journal')}
      </button>
      <p class="dim">{tl('Trades written by hand stay.')}</p>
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
    <div class="om-closing">
      <label class="om-check">
        <input type="checkbox" checked={closePrefs().confirm} onChange={(e) => setClosePrefs({ confirm: e.currentTarget.checked })} />
        {tl('Ask before a position closes')}
      </label>
      <p class="dim">{tl('Off, Close and each part close at the market on the first click.')}</p>
      <label class="om-check">
        <input type="checkbox" checked={closePrefs().breaker} onChange={(e) => setClosePrefs({ breaker: e.currentTarget.checked })} />
        {tl('Circuit breaker in the top bar')}
      </label>
      <p class="dim">{tl("One click and a confirm cancel an account's orders and close all its positions at the market.")}</p>
      <div>
        <h3>{tl('Parts to close')}</h3>
        <p class="dim">{tl('The percentages Close % offers, of what the position holds; 100% is the Close button.')}</p>
        <div class="om-pcts">
          <For each={closePrefs().parts}>
            {(x, i) => <input class="box num" inputmode="numeric" value={x} onChange={(e) => set(i(), e.currentTarget.value)} />}
          </For>
          <span class="dim">%</span>
        </div>
      </div>
      <button class="tb" onClick={() => setClosePrefs({ parts: DEFAULT_PARTS, confirm: true })}>
        {tl('Back to 10, 25, 50, 75, 100% and asking')}
      </button>
    </div>
  );
}
