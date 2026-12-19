/**
 * Trading from the DOM: what the DOM panel asks of an account (the order
 * system's, trade/dom-live — Training's too). A click on a bid rests a buy
 * there, on an ask a sell; a click on an order of yours cancels it, and
 * dragging it moves it. With a position open, Shift-click a row for its stop
 * loss and Ctrl-click for its take profit. The bar under the DOM's toolbar
 * sizes those orders and trades at the market.
 */
import type { Accessor, JSX } from 'solid-js';
import type { Order, Position } from '../training/model';

export interface DomTrade {
  /** The account read. */
  live: Accessor<boolean>;
  orders(): Order[];
  position(): Position | undefined;
  limit(buy: boolean, price: number): void;
  cancel(order: Order): void;
  move(order: Order, price: number): void;
  exit(kind: 'tp' | 'sl', price: number): void;
  /** Size, market orders, and the position: under the DOM's toolbar. */
  bar(): JSX.Element;
}
