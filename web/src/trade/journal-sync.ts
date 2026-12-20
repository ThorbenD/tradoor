/**
 * The trading accounts' trades kept in the journal: each account's fills
 * worked into round trips — a position from flat back to flat, or still
 * open — and written to the journal, by where each came from, whenever they
 * change: their fills, and an open one's take profit and stop. Only for a
 * browser signed in with Telegram: the journal is an account's. Fills,
 * prices and sizes go to tradoor's server for the journal; no key ever does.
 */
import { createEffect, createMemo, createRoot } from 'solid-js';
import { catalog, json } from '../lib/api';
import { session } from '../lib/owner';
import { journalSync, trade } from './client';
import { type AccountRef, isExit } from './protocol';
import { type Trip, tripsOf } from './trips';

let started = false;

export function startJournalSync(): void {
  if (started || !session()) return;
  started = true;
  const markets = catalog().then((c) => c.products);
  const sent = new Map<string, string>();
  createRoot(() => {
    let pending: ReturnType<typeof setTimeout> | undefined;
    // What a trip is made of: each account's fills, the size it holds of each coin, and its take profits and
    // stops. Not its PnL, which moves with every tick of the price and would hold the push off for ever.
    const made = createMemo(() =>
      trade
        .accounts()
        .map((a) => {
          const s = trade.states()[a.id];
          return `${a.id}:${s?.fills.length ?? 0}:${s?.fills[0]?.tid ?? ''}:${s?.positions.map((p) => `${p.coin}${p.size}`).join() ?? ''}:${s?.orders.filter(isExit).map((o) => `${o.oid}${o.trigger}`).join() ?? ''}`;
        })
        .join('|'),
    );
    createEffect(() => {
      // Read here so the effect runs again when any of them changes.
      void [made(), journalSync()];
      clearTimeout(pending);
      pending = setTimeout(() => void push(), 5_000);
    });
  });

  async function push(): Promise<void> {
    if (!session() || !journalSync()) return;
    const products = await markets;
    const marketOf = (a: AccountRef, coin: string) => {
      const list = products.filter((p) => p.venue === `${a.venue}-perp`);
      const plain = coin.replace(/^k(?=[A-Z])/, '');
      return (list.find((p) => p.base === coin) ?? list.find((p) => p.base.toUpperCase() === plain.toUpperCase()))?.market ?? null;
    };
    // Training's trades are its own statistics, never the journal's.
    for (const a of trade.accounts().filter((x) => x.venue !== 'paper')) {
      const s = trade.states()[a.id];
      if (!s) continue;
      const coins = new Set([...s.fills.map((f) => f.coin), ...s.positions.filter((p) => p.size !== 0).map((p) => p.coin)]);
      const trips: Trip[] = [];
      for (const coin of coins) {
        const market = marketOf(a, coin);
        if (!market) continue;
        const p = s.positions.find((x) => x.coin === coin);
        const coinTrips = tripsOf(s.fills.filter((f) => f.coin === coin), p?.size ?? 0, `${a.venue}:${a.network}:${a.owner.toLowerCase()}${a.accountIndex ? `#${a.accountIndex}` : ''}:${coin}`, market, p?.leverage || 1);
        // The one still open carries the take profit and stop set on it now; the server keeps the last once it closes.
        const live = coinTrips.find((t) => t.closedAt === undefined);
        if (live) {
          const exits = s.orders.filter((o) => o.coin === coin && isExit(o) && o.trigger !== null);
          live.target = exits.find((o) => /take profit/i.test(o.kind))?.trigger ?? undefined;
          live.stop = exits.find((o) => /stop/i.test(o.kind))?.trigger ?? undefined;
        }
        trips.push(...coinTrips);
      }
      // Sent again only when they changed.
      const body = JSON.stringify(trips);
      if (!trips.length || sent.get(a.id) === body) continue;
      try {
        await json('/api/journal/sync', { method: 'POST', body: { trades: trips.slice(-2000) } });
        sent.set(a.id, body);
      } catch {
        // Not now (offline, signed out): the next change tries again.
      }
    }
  }
}
