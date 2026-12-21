/**
 * Whether the order system is open to this browser, and whether it has a
 * trading account to follow: read by panels and menus that trade only then
 * (the DOM, the panel menus, Settings), without loading the order system to
 * find out. The client sets the account count as sessions come and go.
 *
 * Open to everyone, its one switch kept here. Its exchanges are not all open:
 * Bitget to every account, the others to the admin's alone for now, as the
 * server says in `/api/account` (`trader`); a dev build signed out has them all. The last
 * answer is kept so the page shows it at once, then asked again. Hiding them
 * here is not what keeps anyone out: the server's routes for an exchange
 * refuse an account it is not open to.
 */
import { createSignal } from 'solid-js';
import { api } from '../lib/api';
import { session } from '../lib/owner';
import { readJson, writePref } from '../lib/prefs';
import type { PanelType } from '../workspace/model';

export const tradingOpen = (): boolean => true;

const ALL_KEY = 'tradingAll';
const [everyExchange, setEveryExchange] = createSignal(session() ? readJson(ALL_KEY) === true : import.meta.env.DEV);
if (session()) {
  api.account().then(
    (s) => {
      setEveryExchange(s.trader === true);
      writePref(ALL_KEY, JSON.stringify(s.trader === true));
    },
    () => {},
  );
}
/** Every exchange offered to this account, not Bitget alone. */
export { everyExchange };

/** The order system's own panels. */
export const isTradingPanel = (type: PanelType): boolean => type === 'trade' || type === 'positions';

/** A panel type this browser may add: the order system's only while it is open. */
export const mayAdd = (type: PanelType): boolean => !isTradingPanel(type) || tradingOpen();

// How many accounts the client last counted in this browser.
const [accounts, setTradeOn] = createSignal(Number(readJson('tradeAccounts')) > 0);
/** A trading account to follow, with the order system open. */
const tradeOn = (): boolean => accounts() && tradingOpen();
export { setTradeOn, tradeOn };
