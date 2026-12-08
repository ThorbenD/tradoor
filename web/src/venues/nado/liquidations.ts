/**
 * Nado: perpetuals named by product number, sizes scaled by 10^18.
 *
 * Here: every liquidation as it happens (`LIQUIDATIONS`).
 */
import { num, type Json, type LiquidationEmit, type Protocol } from '../kit';
import { everyMarket } from '../kit-frames';
import { NADO_SOCKET, x18 } from './socket';

/** Liquidations, every one as it happens, by socket name (lib/liquidation-direct), in coins. */
export const LIQUIDATIONS: Record<string, () => Protocol> = {
  // Topic: the product number. One stream carries every market; a positive amount was a long.
  'nado-perp': () => ({
    urls: [NADO_SOCKET],
    quiet: true,
    heartbeat: { method: 'ping', id: 0 },
    topic: (spec) => spec.symbol,
    frames: everyMarket({ method: 'subscribe', stream: { type: 'liquidation', product_id: null }, id: 1 }),
    read(m: Json, emit: LiquidationEmit) {
      if (m.type !== 'liquidation') return;
      const amount = x18(m.amount);
      for (const id of Array.isArray(m.product_ids) ? m.product_ids : []) emit(String(id), { kind: 'liquidation', time: Math.floor(num(m.timestamp) / 1e6), price: x18(m.price), qty: Math.abs(amount), long: amount > 0 });
    },
  }),
};
