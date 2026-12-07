/**
 * Signing in to a server in local mode (bins/server local): it keeps one
 * account, its owner's, and gives a browser a session of it — at once on the
 * machine it runs on, for its password anywhere else. Loaded only when such a
 * server turned this browser away; a public server never sends it here.
 */
import { createSignal, Show } from 'solid-js';
import { render } from 'solid-js/web';
import { holdSession } from '../lib/owner';
import { tl } from '../lib/i18n';

type Answer = { session?: string; error?: string; password?: boolean };

async function ask(password?: string): Promise<{ status: number; body: Answer }> {
  try {
    const res = await fetch('/api/account/local', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(password === undefined ? {} : { password }) });
    return { status: res.status, body: ((await res.json().catch(() => null)) ?? {}) as Answer };
  } catch {
    return { status: 0, body: { error: tl('the tradoor server is not reachable') } };
  }
}

export async function signInLocally(): Promise<void> {
  const first = await ask();
  if (first.body.session) return holdSession(first.body.session);
  const host = document.createElement('div');
  document.body.append(host);
  render(() => <Screen first={first.body} />, host);
}

function Screen(props: { first: Answer }) {
  const [error, setError] = createSignal<string | null>(props.first.password ? null : (props.first.error ?? null));
  const [busy, setBusy] = createSignal(false);
  let input: HTMLInputElement | undefined;
  const submit = async (e: Event) => {
    e.preventDefault();
    const password = input?.value ?? '';
    if (!password || busy()) return;
    setBusy(true);
    const got = await ask(password);
    setBusy(false);
    if (got.body.session) return holdSession(got.body.session);
    setError(got.body.error ?? tl('Not signed in: try again.'));
    input?.select();
  };
  return (
    <div class="backdrop local-signin">
      <form class="dialog narrow" onSubmit={(e) => void submit(e)}>
        <header>
          <span class="title caps">{tl('This tradoor server')}</span>
        </header>
        <div style={{ display: 'flex', 'flex-direction': 'column', gap: '10px', padding: '14px' }}>
          <Show
            when={props.first.password}
            fallback={<p class="note">{tl('It lets in the machine it runs on only. To open it from this device, set TRADOOR_LOCAL_PASSWORD on the server, restart it, and load this page again.')}</p>}
          >
            <p class="note">{tl('Enter the server’s password once: this browser then stays signed in to its account, with the same journal, layouts, scripts and alerts as every other device.')}</p>
            <input ref={(el) => queueMicrotask(() => (input = el).focus())} type="password" autocomplete="current-password" placeholder={tl('Password')} aria-label={tl('Password')} />
            <button class="btn primary" type="submit" disabled={busy()}>
              {busy() ? tl('Signing in…') : tl('Sign in')}
            </button>
          </Show>
          <Show when={error()}>{(e) => <div class="warn">▲ {e()}</div>}</Show>
        </div>
      </form>
    </div>
  );
}
