/**
 * Whether the order system is open to this browser, and whether it has a
 * trading account to follow: read by panels and menus that trade only then
 * (the DOM, the panel menus, Settings), without loading the order system to
 * find out. The client sets the account count as sessions come and go.
 *
 * Open, for now, only to the admin's account: the server says so in
 * `/api/account` (`trader`). A dev build, with no bot to sign in through, is
 * open as is. The last answer is kept so the page shows it at once, then asked
 * again. Hiding it here is not what keeps anyone out: trading goes from the
 * browser to the exchange with the reader's own keys, and the server routes
 * the order system uses refuse any other account.
 */
import { createSignal } from 'solid-js';
import { api } from '../lib/api';
import { session } from '../lib/owner';
import { readJson, writePref } from '../lib/prefs';
import type { PanelType } from '../workspace/model';

const OPEN_KEY = 'tradingOpen';
const [tradingOpen, setTradingOpen] = createSignal(import.meta.env.DEV || (!!session() && readJson(OPEN_KEY) === true));
if (!import.meta.env.DEV && session()) {
  api.account().then(
    (s) => {
      setTradingOpen(s.trader === true);
      writePref(OPEN_KEY, JSON.stringify(s.trader === true));
    },
    () => {},
  );
}
export { tradingOpen };

/** The order system's own panels. */
export const isTradingPanel = (type: PanelType): boolean => type === 'trade' || type === 'positions';

/** A panel type this browser may add: the order system's only while it is open. */
export const mayAdd = (type: PanelType): boolean => !isTradingPanel(type) || tradingOpen();

// How many accounts the client last counted in this browser.
const [accounts, setTradeOn] = createSignal(Number(readJson('tradeAccounts')) > 0);
/** A trading account to follow, with the order system open. */
const tradeOn = (): boolean => accounts() && tradingOpen();
export { setTradeOn, tradeOn };
