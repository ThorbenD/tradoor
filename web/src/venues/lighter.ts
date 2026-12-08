/**
 * Lighter: perpetuals, each market a number. Its chart sockets and candle pages are still with the engine's own (streams-more, history-venues).
 */
import { num, list, toMs, type Protocol, type LiquidationEmit } from './kit';

/** Liquidations, every one as it happens, by socket name (lib/liquidation-direct): sizes as the exchange sends them, made coins there. */
export const LIQUIDATIONS: Record<string, () => Protocol> = {
  // Topic: the market's number. Its trades carry the liquidations among them.
  'lighter-perp': () => ({
    urls: ['wss://mainnet.zklighter.elliot.ai/stream'],
    quiet: true,
    heartbeat: { type: 'ping' },
    topic: (spec) => spec.symbol,
    frames: (op, topics) => (op === 'subscribe' ? topics.map((id) => ({ type: 'subscribe', channel: `trade/${id}` })) : topics.map((id) => ({ type: 'unsubscribe', channel: `trade/${id}` }))),
    read(m, emit: LiquidationEmit) {
      if (m.type !== 'update/trade') return;
      for (const t of list(m.liquidation_trades)) {
        emit(String(t.market_id), { kind: 'liquidation', time: toMs(num(t.timestamp)), price: num(t.price), qty: num(t.size), long: num(t.taker_position_size_before) > 0 });
      }
    },
  }),
};
