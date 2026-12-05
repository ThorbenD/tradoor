/**
 * A dialog over the page: the backdrop closes it, so does Escape, and its
 * header carries the title and the close button. Focused as it opens, so
 * Escape reaches it at once.
 */
import type { JSX } from 'solid-js';
import { tl } from '../lib/i18n';

export function Dialog(props: { class: string; title: string; onClose(): void; children: JSX.Element }) {
  return (
    <div class="backdrop" onPointerDown={() => props.onClose()}>
      <div
        class={`dialog ${props.class}`}
        tabIndex={-1}
        ref={(el) => queueMicrotask(() => el.focus())}
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key !== 'Escape') return;
          e.stopPropagation();
          props.onClose();
        }}
      >
        <header>
          <span class="title caps">{props.title}</span>
          <span class="spacer" />
          <button class="x" onClick={() => props.onClose()}>
            {tl('esc ✕')}
          </button>
        </header>
        {props.children}
      </div>
    </div>
  );
}
