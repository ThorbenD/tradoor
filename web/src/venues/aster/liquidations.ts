/**
 * Aster: spot and perpetuals, speaking as Binance does on every socket and in
 * every answer.
 *
 * Here: every liquidation as it happens (`LIQUIDATIONS`).
 */
import { num, type Json, type Protocol, type LiquidationEmit } from '../kit';

/** Liquidations, every one as it happens, by socket name (lib/liquidation-direct): sizes as the exchange sends them, made coins there. */
export const LIQUIDATIONS: Record<string, () => Protocol> = {
  // Binance's `forceOrder`, as Aster keeps it: `ap` what it filled at, a forced SELL closes a long.
  'aster-perp': () => ({
    urls: ['wss://fstream.asterdex.com/ws'],
    quiet: true,
    heartbeat: { method: 'LIST_SUBSCRIPTIONS', id: 0 },
    topic: (spec) => spec.symbol.toLowerCase(),
    frames: (op, topics) => [{ method: op.toUpperCase(), params: topics.map((t) => `${t}@forceOrder`), id: 1 }],
    read(m, emit: LiquidationEmit) {
      if (m.e !== 'forceOrder') return;
      const o = m.o as Json;
      const price = num(o.ap) > 0 ? num(o.ap) : num(o.p);
      emit(String(o.s).toLowerCase(), { kind: 'liquidation', time: num(o.T), price, qty: num(o.q), long: o.S === 'SELL' });
    },
  }),
};
