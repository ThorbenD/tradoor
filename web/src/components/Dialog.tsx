/**
 * A dialog over the page: the backdrop closes it, so does Escape, and its
 * header carries the title and the close button. Focused as it opens, so
 * Escape reaches it at once, unless it says what to focus (a search box) or
 * focuses its own.
 */
import { Show, type JSX } from 'solid-js';
import { tl } from '../lib/i18n';

export function Dialog(props: {
  class: string;
  title?: string;
  /** In the header after the title, where the space would be: a search box. */
  head?: JSX.Element;
  /** Keys besides Escape. */
  onKey?(e: KeyboardEvent): void;
  /** What takes the focus as it opens; false: the dialog's own content does. */
  focus?: (() => HTMLElement | undefined) | false;
  onClose(): void;
  children: JSX.Element;
}) {
  return (
    <div class="backdrop" onPointerDown={() => props.onClose()}>
      <div
        class={`dialog ${props.class}`}
        tabIndex={-1}
        ref={(el) => {
          if (props.focus !== false) queueMicrotask(() => (props.focus ? props.focus() : el)?.focus());
        }}
        onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key !== 'Escape') return props.onKey?.(e);
          e.stopPropagation();
          props.onClose();
        }}
      >
        <header>
          <Show when={props.title}>
            <span class="title caps">{props.title}</span>
          </Show>
          {props.head ?? <span class="spacer" />}
          <button class="x" onClick={() => props.onClose()}>
            {tl('esc ✕')}
          </button>
        </header>
        {props.children}
      </div>
    </div>
  );
}
