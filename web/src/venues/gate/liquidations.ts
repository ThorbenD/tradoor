/**
 * Gate: spot and USDT perpetuals. A perpetual's sizes are contracts
 * (`quanto_multiplier` coins each), turned into coins by the reader.
 *
 * Here: every liquidation as it happens (`LIQUIDATIONS`).
 */
import { num, type Protocol, type LiquidationEmit, type ContractSize } from '../kit';
import { list, toMs } from '../kit-frames';

/** Liquidations, every one as it happens, by socket name (lib/liquidation-direct): sizes as the exchange sends them, made coins there. */
export const LIQUIDATIONS: Record<string, () => Protocol> = {
  // Topic: the contract, `SOL_USDT`. A negative size closed a long; sizes are contracts. Its ping carries the time.
  'gate-perp': () => ({
    urls: ['wss://fx-ws.gateio.ws/v4/ws/usdt'],
    quiet: true,
    get heartbeat() {
      return { time: Math.floor(Date.now() / 1000), channel: 'futures.ping' };
    },
    topic: (spec) => spec.symbol,
    frames: (event, topics) => [{ time: Math.floor(Date.now() / 1000), channel: 'futures.public_liquidates', event, payload: topics }],
    read(m, emit: LiquidationEmit) {
      if (m.channel !== 'futures.public_liquidates' || m.event !== 'update') return;
      for (const d of list(m.result)) {
        const size = num(d.size);
        emit(String(d.contract), { kind: 'liquidation', time: d.time_ms !== undefined ? num(d.time_ms) : toMs(num(d.time)), price: num(d.price), qty: Math.abs(size), long: size < 0 });
      }
    },
  }),
};

/** A perpetual's contract in coins (`quanto_multiplier`). */
export const contractSize: ContractSize = {
  url: (native) => `https://api.gateio.ws/api/v4/futures/usdt/contracts/${encodeURIComponent(native)}`,
  read: (body) => Number((body as { quanto_multiplier?: string }).quanto_multiplier),
};
