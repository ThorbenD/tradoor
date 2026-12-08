/**
 * Kraken: spot, and perpetuals on Kraken Futures. Its chart sockets and candle pages are still with the engine's own (streams-more, history-venues).
 */
import { num, type Protocol, type LiquidationEmit } from './kit';

/** Liquidations, every one as it happens, by socket name (lib/liquidation-direct): sizes as the exchange sends them, made coins there. */
export const LIQUIDATIONS: Record<string, () => Protocol> = {
  // Its trade feed marks a liquidation by its type; `PF_SOLUSD`.
  'kraken-perp': () => ({
    urls: ['wss://futures.kraken.com/ws/v1'],
    quiet: true,
    heartbeat: { event: 'ping' },
    topic: (spec) => spec.symbol,
    frames: (event, topics) => [{ event, feed: 'trade', product_ids: topics }],
    read(m, emit: LiquidationEmit) {
      if (m.feed !== 'trade' || m.type !== 'liquidation') return;
      emit(String(m.product_id), { kind: 'liquidation', time: num(m.time), price: num(m.price), qty: num(m.qty), long: m.side === 'sell' });
    },
  }),
};
