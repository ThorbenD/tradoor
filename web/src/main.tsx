import { render } from 'solid-js/web';
import { App } from './app/App';
import { warmEngine } from './engine/client';
import { loadOtherStreams } from './engine/streams';
import './styles.css';
import { installTooltips } from './lib/tooltip';
import { startLang } from './lib/i18n';
import { collectDiscord, keepSessionInCookie, LOCAL_SIGN_IN } from './lib/owner';

// On the old address public/moved.js, read before this, is already sending the visitor on: nothing to start.
const leaving = ['tradoor.rsalianto.com', 'www.tradoorterminal.com'].includes(location.hostname);
if (!leaving) start();

function start(): void {
  // The language first: its words load while the page does.
  startLang();
  installTooltips();
  // A click leaves no focus ring: after any shortcut key the browser takes the keyboard to be in use and rings
  // the next button clicked. Tab brings the rings back for whoever moves by keyboard.
  const root = document.documentElement.classList;
  addEventListener('pointerdown', () => root.add('by-pointer'), true);
  addEventListener('keydown', (e: KeyboardEvent) => e.key === 'Tab' && root.remove('by-pointer'), true);
  // A server in local mode turned this browser away: its sign-in loads only then.
  addEventListener(LOCAL_SIGN_IN, () => void import('./components/LocalSignIn').then((m) => m.signInLocally()), { once: true });
  render(() => <App />, document.getElementById('root')!);
  void collectDiscord();
  void keepSessionInCookie();

  // What every first screen needs, begun before the layout has loaded to ask for
  // it — once the page is up, so a failure here costs the head start and not the
  // page: a broken lazy import once threw here and left every new visitor blank.
  for (const warm of [warmEngine, loadOtherStreams]) {
    try {
      warm();
    } catch (e) {
      console.warn('tradoor: could not start early', e);
    }
  }
}
