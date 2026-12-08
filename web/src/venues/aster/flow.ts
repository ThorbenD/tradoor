/**
 * Aster: spot and perpetuals, speaking as Binance does on every socket and in
 * every answer.
 *
 * Here: every trade and the order book (`FLOW`), for the DOM, the tape and
 * footprints.
 */
import { flowSocket as binanceFlow } from '../binance/flow';
import { relay, type Protocol } from '../kit';

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'aster-spot': () => binanceFlow(['wss://sstream.asterdex.com/ws', ...relay('aster-spot')]),
  'aster-perp': () => binanceFlow(['wss://fstream.asterdex.com/ws', ...relay('aster-perp')]),
};
