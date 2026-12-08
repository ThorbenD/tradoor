/**
 * HTX: spot and USDT perpetuals. Every socket frame is gzipped and every ping
 * must be answered; its days start at 16:00 UTC, so a chart's day is folded
 * from hours.
 *
 * Here: every liquidation as it happens (`LIQUIDATIONS`).
 */
import { num, type Protocol, type LiquidationEmit } from '../kit';
import { list } from '../kit-frames';

/** Liquidations, every one as it happens, by socket name (lib/liquidation-direct): sizes as the exchange sends them, made coins there. */
export const LIQUIDATIONS: Record<string, () => Protocol> = {
  // Topic: `SOL-USDT`. Gzipped; `amount` is coins. It pings with `{"op":"ping"}`.
  'htx-perp': () => ({
    urls: ['wss://api.hbdm.com/linear-swap-notification'],
    quiet: true,
    topic: (spec) => spec.symbol,
    frames: (op, topics) => topics.map((t) => ({ op: op === 'subscribe' ? 'sub' : 'unsub', topic: `public.${t}.liquidation_orders` })),
    reply: (m) => (m.op === 'ping' ? { op: 'pong', ts: m.ts } : undefined),
    inflate: async (data) => {
      try {
        return await new Response(data.stream().pipeThrough(new DecompressionStream('gzip'))).text();
      } catch {
        return '';
      }
    },
    read(m, emit: LiquidationEmit) {
      const topic = typeof m.topic === 'string' ? /^public\.(.+)\.liquidation_orders$/.exec(m.topic)?.[1] : undefined;
      if (!topic) return;
      for (const d of list(m.data)) emit(topic, { kind: 'liquidation', time: num(d.created_at), price: num(d.price), qty: num(d.amount), long: d.direction === 'sell' });
    },
  }),
};
