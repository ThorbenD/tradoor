/**
 * Bitfinex: spot and perpetuals (`tBTCF0:USTF0`). Its candles answer no page,
 * so they come through the server's relay; a socket numbers its channels.
 *
 * Here: every liquidation as it happens (`LIQUIDATIONS`).
 */
import { num, type Protocol, type LiquidationEmit } from '../kit';
import { everyMarket } from '../kit-frames';

/** Liquidations, every one as it happens, by socket name (lib/liquidation-direct): sizes as the exchange sends them, made coins there. */
export const LIQUIDATIONS: Record<string, () => Protocol> = {
  // Topic: `tSOLF0:USTF0`. One channel for every position closed out; a row closed by the exchange and not the trader.
  'bitfinex-perp': () => ({
    urls: ['wss://api-pub.bitfinex.com/ws/2'],
    quiet: true,
    topic: (spec) => spec.symbol,
    frames: everyMarket({ event: 'subscribe', channel: 'status', key: 'liq:global' }),
    read(m, emit: LiquidationEmit) {
      const payload = (m as unknown as unknown[])[1];
      if (!Array.isArray(payload)) return;
      const list = (Array.isArray(payload[0]) ? payload : [payload]) as unknown[][];
      const now = Date.now();
      for (const a of list) {
        if (a[0] !== 'pos' || a[8] || a[10] || a[11]) continue;
        const amount = num(a[5]);
        // The first frame is the last day's: only what is happening now is news.
        if (now - num(a[2]) > 60_000) continue;
        emit(String(a[4]), { kind: 'liquidation', time: num(a[2]), price: num(a[6]), qty: Math.abs(amount), long: amount > 0 });
      }
    },
  }),
};
