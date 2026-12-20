/**
 * Choosing or changing the account's username: a field and a button. Settings
 * shows it, and the Frost Script editor when a script is first shared. A name
 * left stays the account's (bins/server username), so no word that it is final.
 */
import { createSignal, Show } from 'solid-js';
import { errorText } from '../lib/api';
import { claimUsername, usernameProblem } from '../lib/username';
import { tl } from '../lib/i18n';

export function UsernameClaim(props: { button?: string; current?: string | null }) {
  const [draft, setDraft] = createSignal('');
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);
  const [done, setDone] = createSignal<string | null>(null);
  const name = () => draft().trim().replace(/^@/, '');
  const problem = () => (name() ? usernameProblem(name()) : null);
  const button = () => props.button ?? 'btn';
  const ready = () => !!name() && !problem() && name() !== props.current && !busy();

  const keep = async () => {
    if (!ready()) return;
    setBusy(true);
    try {
      setDone(await claimUsername(name()));
      setDraft('');
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="uname">
      <div class="uname-row">
        <span class="uname-at">@</span>
        <input
          class="uname-input"
          value={draft()}
          maxLength={21}
          placeholder={props.current ? tl('a new username') : tl('your_username')}
          aria-label={tl('Username')}
          spellcheck={false}
          autocomplete="off"
          autocapitalize="off"
          onInput={(e) => {
            setDraft(e.currentTarget.value);
            setError(null);
            setDone(null);
          }}
          onKeyDown={(e) => {
            if (e.key === 'Enter') void keep();
          }}
        />
        <button class={button()} disabled={!ready()} onClick={() => void keep()}>
          <span>{props.current ? tl('Change') : tl('Choose')}</span>
        </button>
      </div>
      <Show when={problem() ?? error()}>{(m) => <span class="warn">▲ {m()}</span>}</Show>
      <Show when={done()}>{(n) => <span class="uname-done">{tl('You go by')} @{n()} {tl('from now on.')}</span>}</Show>
    </div>
  );
}
