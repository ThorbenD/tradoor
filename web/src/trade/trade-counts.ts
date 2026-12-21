/**
 * The order system's use, sent to tradoor's server for the owner's status
 * page: the trading accounts connected, and the fills of orders tradoor
 * placed (not the account's other trades). The exchange's account is hashed
 * there; no key, price or coin is sent.
 */
import { createEffect, createRoot } from 'solid-js';
import { json } from '../lib/api';
import { accountKey, fillRows } from './counted';
import { trade } from './client';

let started = false;

export function startTradeCounts(): void {
  if (started) return;
  started = true;
  const sent = new Set<string>();
  let accountsSent = '';
  // After a failed send (server down, or one without the count), a minute before the next try.
  let restUntil = 0;
  createRoot(() => {
    let pending: ReturnType<typeof setTimeout> | undefined;
    // Sent 10 s after the first change, not after 10 s without one: an open position changes the
    // account every few seconds, and a quiet spell never came while one was open.
    createEffect(() => {
      void [trade.accounts(), trade.states()];
      pending ??= setTimeout(() => {
        pending = undefined;
        void push();
      }, 10_000);
    });
  });

  async function push(): Promise<void> {
    if (Date.now() < restUntil) return;
    // Real money alone: training's paper account, testnets and demo accounts are not counted.
    const list = trade.accounts().filter((a) => a.venue !== 'paper' && a.network === 'mainnet');
    const accounts = list.map((a) => ({ venue: a.venue, network: a.network, account: accountKey(a) })).slice(0, 50);
    const fills = list.flatMap((a) => fillRows(a, trade.states()[a.id]?.fills ?? [])).filter((f) => !sent.has(`${f.venue}:${f.network}:${f.account}:${f.tid}`));
    const shown = JSON.stringify(accounts);
    if (!fills.length && shown === accountsSent) return;
    try {
      for (let i = 0; i < Math.max(fills.length, 1); i += 2000) {
        const part = fills.slice(i, i + 2000);
        await json('/api/trade/counts', { method: 'POST', body: i ? { accounts: [], fills: part } : { accounts, all: true, fills: part } });
        for (const f of part) sent.add(`${f.venue}:${f.network}:${f.account}:${f.tid}`);
      }
      accountsSent = shown;
    } catch {
      // Not now (offline, not the order system's account): a change after a minute tries again.
      restUntil = Date.now() + 60_000;
    }
  }
}
