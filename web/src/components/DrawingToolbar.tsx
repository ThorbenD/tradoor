/** The strip over the chart while a drawing is selected: its colour and width
 *  at hand, its saved styles, its lock, its settings, and delete. A locked one
 *  keeps only the lock and delete: it is not moved or edited until unlocked. */
import { createSignal, For, Show } from 'solid-js';
import { useDismiss } from '../lib/dismiss';
import { StyleMenu } from './StyleMenu';
import type { Drawing } from '../lib/api';
import { KIND_NAMES } from '../lib/drawing-options';
import { defaultStyle, type Style } from '../lib/drawing-style';
import { Icon } from '../lib/icons';
import { ColorField } from './ColorField';
import { tl } from '../lib/i18n';

export function DrawingToolbar(props: { drawing: Drawing; onRestyle(patch: Style): void; onSettings(): void; onDelete(): void }) {
  const d = () => props.drawing;
  const locked = () => d().style.locked === true;
  const [styles, setStyles] = createSignal(false);
  useDismiss(styles, () => setStyles(false));
  return (
    <div class="dtoolbar" onPointerDown={(e) => e.stopPropagation()} onDblClick={(e) => e.stopPropagation()} onContextMenu={(e) => e.stopPropagation()}>
      <span class="name">{tl(KIND_NAMES[d().kind] ?? d().kind)}</span>
      <Show when={!locked() && !['long', 'short', 'text', 'measure'].includes(d().kind)}>
        <ColorField value={String(d().style.color ?? defaultStyle(d().kind).color ?? '#2962ff')} onChange={(v) => props.onRestyle({ color: v })} title={tl('Line colour')} />
        <select class="dinput narrow" data-tip="Thickness" value={String(d().style.width ?? defaultStyle(d().kind).width ?? 1.5)} onChange={(e) => props.onRestyle({ width: Number(e.currentTarget.value) })}>
          <For each={[1, 1.5, 2, 3, 4, 6, 8]}>{(w) => <option value={w}>{w}{tl('px')}</option>}</For>
        </select>
      </Show>
      <Show when={!locked() && d().id >= 0}>
        <span class="dstyles">
          <button classList={{ on: styles() }} data-tip="Saved styles — apply one, or save this look" aria-expanded={styles()} onClick={() => setStyles((v) => !v)}>
            <Icon name="droplet" size={13} />
          </button>
          <Show when={styles()}>
            <div class="menu" onPointerDown={(e) => e.stopPropagation()}>
              <StyleMenu kind={d().kind} style={d().style} onApply={(s) => props.onRestyle(s)} onDone={() => setStyles(false)} />
            </div>
          </Show>
        </span>
      </Show>
      <Show when={d().id >= 0}>
        <button class="lock" classList={{ on: locked() }} aria-pressed={locked()} aria-label={tl(locked() ? 'Unlock' : 'Lock')} data-tip={locked() ? 'Unlock' : 'Lock'} onClick={() => props.onRestyle({ locked: !locked() })}>
          <Icon name={locked() ? 'lock' : 'unlock'} size={13} />
        </button>
      </Show>
      <button data-tip="Settings (double-click the drawing)" disabled={d().id < 0 || locked()} onClick={() => props.onSettings()}>
        <Icon name="settings" size={13} />
      </button>
      <button class="del" data-tip="Delete (Delete)" onClick={() => props.onDelete()}>
        <Icon name="trash" size={13} />
      </button>
    </div>
  );
}
