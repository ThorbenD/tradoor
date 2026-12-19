/**
 * The order system's panels, behind one lazy import: each the layout makes
 * carries its own list of what to preload into what loads first, and
 * Positions already loads the Trade panel's account picker.
 */
import type { JSXElement } from 'solid-js';
import type { PositionsPanelState, TradePanelState } from '../workspace/model';
import PositionsPanel from './PositionsPanel';
import TradePanel from './TradePanel';

/** `extra`: a tab of the page's own in Positions (Training's statistics). */
export default function Trading(props: { panel: TradePanelState | PositionsPanelState; extra?: { label: string; view: () => JSXElement } }) {
  return props.panel.type === 'trade' ? <TradePanel panel={props.panel} /> : <PositionsPanel panel={props.panel} extra={props.extra} />;
}
