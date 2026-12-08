/**
 * WOOFi Pro: perpetuals on Orderly's order book (`PERP_BTC_USDC`, sized in
 * coins), read from Orderly's public API.
 *
 * Here: its socket (`woofiSocket`), described once for the chart and the DOM
 * (kit-trades).
 */
import { num, relay, type Json } from '../kit';
import { book } from '../kit-frames';
import type { TradeSocket } from '../kit-trades';

/**
 * Orderly: its address names an account, and any name serves for public data.
 * One trade a frame, `side` the taker's; the book comes whole every second.
 * It pings, and closes a socket that does not answer.
 */
export function woofiSocket(): TradeSocket {
  return {
    urls: ['wss://ws-evm.orderly.org/ws/stream/tradoor', ...relay('woofi-perp')],
    books: true,
    frames: (op, what, symbol) => [{ id: `${what}-${symbol}`, event: op, topic: `${symbol}@${what === 'book' ? 'orderbook' : 'trade'}` }],
    read(m) {
      const d = m.data as Json | undefined;
      const topic = typeof m.topic === 'string' ? m.topic : '';
      if (!d) return null;
      if (topic.endsWith('@trade')) return { symbol: String(d.symbol), fills: [{ time: num(m.ts), price: num(d.price), qty: num(d.size), buy: d.side === 'BUY' }] };
      if (topic.endsWith('@orderbook')) return { symbol: String(d.symbol), book: book(true, d.bids, d.asks) };
      return null;
    },
    reply: (m) => (m.event === 'ping' ? { event: 'pong' } : undefined),
  };
}
