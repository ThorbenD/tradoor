/**
 * Deribit: perpetuals. BTC and ETH sizes are dollars, the USDC ones coins; its
 * days start at 08:00 UTC, so a chart's day is folded from hours.
 *
 * Here: every liquidation as it happens (`LIQUIDATIONS`).
 */
import { num, type Json, type Protocol, type LiquidationEmit } from '../kit';
import { list } from '../kit-frames';

/** Liquidations, every one as it happens, by socket name (lib/liquidation-direct): sizes as the exchange sends them, made coins there. */
export const LIQUIDATIONS: Record<string, () => Protocol> = {
  // Its trades mark a liquidation, `T` the taker's, `M` the maker's. Dollars on BTC-PERPETUAL and ETH-PERPETUAL, coins on the USDC ones.
  'deribit-perp': () => ({
    urls: ['wss://www.deribit.com/ws/api/v2'],
    quiet: true,
    heartbeat: { jsonrpc: '2.0', id: 0, method: 'public/test' },
    topic: (spec) => spec.symbol,
    frames: (op, topics) => [{ jsonrpc: '2.0', id: 1, method: `public/${op}`, params: { channels: topics.map((t) => `trades.${t}.100ms`) } }],
    read(m, emit: LiquidationEmit) {
      if (m.method !== 'subscription') return;
      const p = m.params as Json;
      for (const t of list(p.data)) {
        if (typeof t.liquidation !== 'string') continue;
        const name = String(t.instrument_name);
        const price = num(t.price);
        const sold = t.direction === 'sell';
        emit(name, { kind: 'liquidation', time: num(t.timestamp), price, qty: name.includes('_') ? num(t.amount) : num(t.amount) / price, long: t.liquidation.includes('T') ? sold : !sold });
      }
    },
  }),
};
