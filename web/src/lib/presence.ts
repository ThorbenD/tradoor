/**
 * While the page is on screen it tells the tradoor server so, once a minute:
 * the server's owner reads how many are here now on a status page of their own
 * (bins/server presence). The call carries the browser's id and nothing else,
 * does no database work there, and is not sent from a tab out of sight. Its
 * answer says when tradoor's developer last wrote in the messenger, for a dot
 * on its button: no other request for that.
 */
import { createSignal } from 'solid-js';
import { api } from './api';
import { readPref, writePref } from './prefs';

/** How many have tradoor on screen now, as the server last said: 0 until it has. */
const [online, setOnline] = createSignal(0);
export { online };
export const noteOnline = (n: number) => Number.isFinite(n) && n > 0 && setOnline(Math.round(n));

/** When tradoor's developer last wrote in the messenger, as the server last said, and the newest of theirs
 *  this browser has seen: the messenger's button has a dot while one is newer. Other readers' talk raises none. */
const [devAt, setDevAt] = createSignal(0);
const SEEN = 'messenger-dev-seen';
const [devSeen, setDevSeen] = createSignal(Number(readPref(SEEN)) || 0);
/** A message older than this raises no dot in a browser that has not seen it: it is no longer news. */
const NEWS_MS = 7 * 86_400_000;
export const devUnread = () => devAt() > devSeen() && Date.now() - devAt() < NEWS_MS;
/** The messenger is open: what the developer wrote, up to `at`, is seen. */
export function seeDev(at = 0): void {
  const seen = Math.max(at, devAt());
  if (seen <= devSeen()) return;
  setDevSeen(seen);
  writePref(SEEN, String(seen));
}

const EVERY_MS = 60_000;
/** A tab flicked back and forth says so once in this long. */
const LEAST_MS = 30_000;
let last = 0;

function here(): void {
  if (document.visibilityState !== 'visible' || Date.now() - last < LEAST_MS) return;
  last = Date.now();
  void api.here().then((r) => {
    noteOnline(r.online);
    if (Number.isFinite(r.dev)) setDevAt(r.dev!);
  }, () => undefined);
}

export function tellPresence(): void {
  here();
  setInterval(here, EVERY_MS);
  document.addEventListener('visibilitychange', here);
  // Seen in another tab is seen here too.
  window.addEventListener('storage', (e: StorageEvent) => e.key === `tradoor:${SEEN}` && setDevSeen(Number(e.newValue) || 0));
}
