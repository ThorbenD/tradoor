/**
 * OKX: spot and USDT perpetuals. A swap's sizes are contracts (`ctVal` coins
 * each).
 *
 * Here: every liquidation as it happens (`LIQUIDATIONS`).
 */
import { num, type Json, type Protocol, type LiquidationEmit, type ContractSize } from '../kit';
import { list, everyMarket } from '../kit-frames';

/** Liquidations, every one as it happens, by socket name (lib/liquidation-direct): sizes as the exchange sends them, made coins there. */
export const LIQUIDATIONS: Record<string, () => Protocol> = {
  // Topic: the instrument, `SOL-USDT-SWAP`. Sizes are contracts (`lift` turns them into coins).
  'okx-perp': () => ({
    urls: ['wss://ws.okx.com:8443/ws/v5/public'],
    quiet: true,
    heartbeat: 'ping',
    topic: (spec) => spec.symbol,
    frames: everyMarket({ op: 'subscribe', args: [{ channel: 'liquidation-orders', instType: 'SWAP' }] }),
    read(m, emit: LiquidationEmit) {
      if ((m.arg as Json | undefined)?.channel !== 'liquidation-orders') return;
      for (const pair of list(m.data)) {
        for (const d of list(pair.details)) emit(String(pair.instId), { kind: 'liquidation', time: num(d.ts), price: num(d.bkPx), qty: num(d.sz), long: d.side === 'sell' });
      }
    },
  }),
};

/** A swap's contract in coins (`ctVal`). */
export const contractSize: ContractSize = {
  url: (native) => `https://www.okx.com/api/v5/public/instruments?instType=SWAP&instId=${encodeURIComponent(native)}`,
  read: (body) => Number((body as { data?: { ctVal?: string }[] }).data?.[0]?.ctVal),
};
