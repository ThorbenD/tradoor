/**
 * OKX: spot and USDT perpetuals. A swap's sizes are contracts (`ctVal` coins each). Its chart sockets and candle pages are still with the engine's own (streams-more, history-venues).
 */
import { num, list, everyMarket, MOST_PAGES, type Json, type Protocol, type LiquidationEmit, type Funding, type ContractSize } from './kit';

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

/** A perpetual's funding settlements from `from` to `to` (lib/funding). */
export const funding: Funding = async (native, from, to, add, ask) => {
  let after = to + 1;
  for (let page = 0; page < MOST_PAGES; page++) {
    const body = (await ask(`https://www.okx.com/api/v5/public/funding-rate-history?instId=${encodeURIComponent(native)}&after=${after}&limit=100`)) as { code?: string; data?: { fundingTime: string; realizedRate?: string; fundingRate: string }[] };
    const list = body.code === '0' ? (body.data ?? []) : [];
    if (list.length === 0) break;
    for (const f of list) add(f.fundingTime, f.realizedRate || f.fundingRate);
    after = Math.min(...list.map((f) => num(f.fundingTime)));
    if (after <= from || list.length < 100) break;
  }
};

/** A swap's contract in coins (`ctVal`). */
export const contractSize: ContractSize = {
  url: (native) => `https://www.okx.com/api/v5/public/instruments?instType=SWAP&instId=${encodeURIComponent(native)}`,
  read: (body) => Number((body as { data?: { ctVal?: string }[] }).data?.[0]?.ctVal),
};
