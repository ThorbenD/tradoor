/**
 * Bitget: spot and USDT perpetuals. Its chart sockets and candle pages are still with the engine's own (streams-more, history-venues).
 */
import { num, list, everyMarket, MOST_PAGES, type Json, type Protocol, type LiquidationEmit, type Funding } from './kit';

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

/** A perpetual's funding settlements from `from` to `to` (lib/funding). */
export const funding: Funding = async (native, from, to, add, ask) => {
  for (let page = 1; page <= MOST_PAGES; page++) {
    const body = (await ask(`https://api.bitget.com/api/v2/mix/market/history-fund-rate?native=${native}&productType=usdt-futures&pageSize=100&pageNo=${page}`)) as { code?: string; data?: { fundingRate: string; fundingTime: string }[] };
    const list = body.code === '00000' ? (body.data ?? []) : [];
    if (list.length === 0) break;
    for (const f of list) add(f.fundingTime, f.fundingRate);
    if (Math.min(...list.map((f) => num(f.fundingTime))) <= from || list.length < 100) break;
  }
};
