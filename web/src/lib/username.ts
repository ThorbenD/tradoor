/**
 * The account's username: what it goes by where others see it — the chat and
 * the Frost Scripts it shares — in place of its Telegram name, which it need
 * not give away. A new account gets one of tradoor's making (`tradoor-k3x`)
 * and changes it in Settings; a name it leaves stays its own (bins/server
 * username). One that is the Telegram name is asked, in a notice, to change.
 */
import { createSignal } from 'solid-js';
import { api } from './api';
import { identity, session } from './owner';
import { readJson, writePref } from './prefs';
import { toast } from './toasts';
import { setOverlay, setSettingsSection } from '../app/ui';

const KEY = 'username';

/** Pictures of a chart carry the username, in this browser: Settings, Chart. */
export const CAPTURE_NAME = 'captureName';

function held(): string | null {
  const raw = readJson(KEY) as { who?: unknown; name?: unknown } | null;
  return session() && raw?.who === identity() && typeof raw.name === 'string' ? raw.name : null;
}

const [name, setName] = createSignal<string | null>(held());
/** The account's username, without its @; null until it has one, or signed out. */
export const username = name;

/** What the server says it is, kept for the next load. */
export function noteUsername(next: string | null): void {
  setName(next);
  writePref(KEY, JSON.stringify({ who: identity(), name: next }));
}

/** When the notice was last shown, in days: once a day is enough. */
const ASKED = 'usernameAsked';

const [telegramNamed, setTelegramNamed] = createSignal(false);
/** Whether the username is the account's Telegram name, giving it away. */
export { telegramNamed };

/** The account as `/api/account` tells it: its name, and a notice, once a day, while it is the Telegram name. */
export function noteAccount(a: { username?: string | null; asTelegram?: boolean } | null): void {
  if (!a) return;
  noteUsername(a.username ?? null);
  setTelegramNamed(a.asTelegram === true);
  const day = Math.floor(Date.now() / 86_400_000);
  if (!a.asTelegram || Number(readJson(ASKED)) === day) return;
  writePref(ASKED, String(day));
  toast(
    {
      tone: 'info',
      title: 'Your chat name is your Telegram name',
      body: 'Others see it in the chat. Choose another in Settings, Account: click here.',
      action: () => {
        setSettingsSection('account');
        setOverlay({ kind: 'settings' });
      },
    },
    30_000,
  );
}

/** Chosen or changed. Throws what the server said: taken, or tradoor's own. */
export async function claimUsername(raw: string): Promise<string> {
  const r = await api.claimUsername(raw);
  noteUsername(r.username);
  setTelegramNamed(false);
  return r.username;
}

/** What is wrong with it before the server is asked, as the server's rule has it; null for nothing. */
export function usernameProblem(raw: string): string | null {
  const n = raw.trim().replace(/^@/, '');
  if (n.length < 3 || n.length > 20) return 'a username is 3 to 20 characters';
  if (!/^[A-Za-z0-9_]+$/.test(n)) return 'a username is letters a to z, digits and _ only';
  if (!/^[A-Za-z]/.test(n)) return 'a username starts with a letter';
  return null;
}
