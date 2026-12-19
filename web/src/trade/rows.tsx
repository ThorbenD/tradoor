/**
 * The trading settings' one layout: groups under a small title, each a card of
 * rows; a row says what it is and why at its left, its control at its right
 * (`stack`: under the words, for a wide one). Every tab is built of these.
 */
import { type JSX, Show } from 'solid-js';
import { tl } from '../lib/i18n';

export function Group(props: { title: string; aside?: JSX.Element; children: JSX.Element }) {
  return (
    <section class="om-grp">
      <div class="om-grp-h">
        <h4>{tl(props.title)}</h4>
        {props.aside}
      </div>
      <div class="om-card">{props.children}</div>
    </section>
  );
}

export function Line(props: { title: string; desc?: string; off?: boolean; stack?: boolean; children?: JSX.Element }) {
  return (
    <div class="om-line" classList={{ off: props.off, stack: props.stack }}>
      <div class="om-line-t">
        <b>{tl(props.title)}</b>
        <Show when={props.desc}>
          <span>{tl(props.desc!)}</span>
        </Show>
      </div>
      <Show when={props.children}>
        <div class="om-line-c">{props.children}</div>
      </Show>
    </div>
  );
}
