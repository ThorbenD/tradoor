/**
 * Bitget: spot and USDT perpetuals.
 *
 * Here: every liquidation as it happens (`LIQUIDATIONS`).
 */
import { num, type Json, type Protocol, type LiquidationEmit } from '../kit';
import { list, everyMarket } from '../kit-frames';

/** Liquidations, every one as it happens, by socket name (lib/liquidation-direct): sizes as the exchange sends them, made coins there. */
export const LIQUIDATIONS: Record<string, () => Protocol> = {
  // Topic: `SOLUSDT`. `amount` is dollars.
  'bitget-perp': () => ({
    urls: ['wss://ws.bitget.com/v3/ws/public'],
    quiet: true,
    heartbeat: 'ping',
    topic: (spec) => spec.symbol,
    frames: everyMarket({ op: 'subscribe', args: [{ instType: 'usdt-futures', topic: 'liquidation' }] }),
    read(m, emit: LiquidationEmit) {
      if ((m.arg as Json | undefined)?.topic !== 'liquidation') return;
      for (const d of list(m.data)) {
        const price = num(d.price);
        emit(String(d.symbol), { kind: 'liquidation', time: num(d.ts), price, qty: num(d.amount) / price, long: d.side === 'buy' });
      }
    },
  }),
};
