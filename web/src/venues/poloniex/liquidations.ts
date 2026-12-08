/**
 * Poloniex: USDT perpetuals, sized in contracts (`ctVal` coins each), turned
 * into coins by the reader.
 *
 * Here: every liquidation as it happens (`LIQUIDATIONS`).
 */
import { num, type LiquidationEmit, type Protocol } from '../kit';
import { list } from '../kit-frames';

/** Liquidations, every one as it happens, by socket name (lib/liquidation-direct): sizes as the exchange sends them, made coins there. */
export const LIQUIDATIONS: Record<string, () => Protocol> = {
  // Topic: the perpetual, `BTC_USDT_PERP`. `side` is the forced order's, so a SELL closed a long; `bkPx` the bankruptcy price.
  'poloniex-perp': () => ({
    urls: ['wss://ws.poloniex.com/ws/v3/public'],
    quiet: true,
    heartbeat: { event: 'ping' },
    topic: (spec) => spec.symbol,
    frames: (event, topics) => [{ event, channel: ['liquidation_orders'], symbols: topics }],
    read(m, emit: LiquidationEmit) {
      if (m.channel !== 'liquidation_orders') return;
      for (const d of list(m.data)) emit(String(d.symbol), { kind: 'liquidation', time: num(d.uTime ?? d.ts), price: num(d.bkPx), qty: num(d.sz), long: String(d.side).toUpperCase() === 'SELL' });
    },
  }),
};
