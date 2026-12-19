import { Show } from 'solid-js';
import { EXCHANGES, ExchangeLogo, type ExchangeId } from '../lib/exchanges';

/** A trading account's mark: its exchange's own; training's, tradoor's owl (it is no exchange's account). */
export function VenueLogo(props: { venue: string; size?: number }) {
  return (
    <Show when={props.venue !== 'paper'} fallback={<img class="venue-owl" src="/logo.svg" width={props.size ?? 16} height={props.size ?? 16} alt="" />}>
      <ExchangeLogo exchange={EXCHANGES[props.venue as ExchangeId]} size={props.size} />
    </Show>
  );
}
