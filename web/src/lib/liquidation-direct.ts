/**
 * Liquidations straight from the exchanges besides Binance and Bybit, for a
 * coin the server does not follow: OKX, Bitget, Gate, HTX, Bitfinex, Lighter,
 * Aster, Deribit and Kraken, as the server reads them for the coins it does
 * (bins/server/src/liquidations.rs). BingX, BloFin, Bitstamp and Hyperliquid
 * publish none. Every hit leaves here in coins, at the price it filled: a
 * contract on OKX and Gate is turned into coins, Bitget's dollars too. Loaded
 * with the first such coin a tape or a chart shows; the page's own sockets.
 */
import type { ContractSize } from '../venues/kit';
import { Connection, type Protocol, type StreamListener } from '../engine/streams';
import * as okx from '../venues/okx/liquidations';
import * as bitget from '../venues/bitget/liquidations';
import * as gate from '../venues/gate/liquidations';
import * as htx from '../venues/htx/liquidations';
import * as bitfinex from '../venues/bitfinex/liquidations';
import * as lighter from '../venues/lighter/liquidations';
import * as aster from '../venues/aster/liquidations';
import * as deribit from '../venues/deribit/liquidations';
import * as kraken from '../venues/kraken/liquidations';
import * as nado from '../venues/nado/liquidations';
import * as poloniex from '../venues/poloniex/liquidations';
import { contractSize as poloniexSize } from '../venues/poloniex/contracts';
import type { Venue } from './markets';
import { nativeOf } from './native';
import { parseMarket } from './markets';

/** Each exchange's liquidation socket, from its module (venues/). */
const PROTOCOLS: Record<string, () => Protocol> = Object.assign({}, okx.LIQUIDATIONS, bitget.LIQUIDATIONS, gate.LIQUIDATIONS, htx.LIQUIDATIONS, bitfinex.LIQUIDATIONS, lighter.LIQUIDATIONS, aster.LIQUIDATIONS, deribit.LIQUIDATIONS, kraken.LIQUIDATIONS, nado.LIQUIDATIONS, poloniex.LIQUIDATIONS);

/** The venues read here: Binance and Bybit stay on the streams the charts share. */
export const DIRECT: ReadonlySet<string> = new Set(Object.keys(PROTOCOLS));

/** Where a size is contracts, how many coins one is (each from its module). */
const CONTRACTS: Record<string, ContractSize> = { 'okx-perp': okx.contractSize, 'gate-perp': gate.contractSize, 'poloniex-perp': poloniexSize };

/** The coins in one contract, where a size is contracts: asked once a market. */
const contracts = new Map<string, Promise<number>>();
function coinsPer(venue: string, native: string): Promise<number> {
  const contract = CONTRACTS[venue];
  if (!contract) return Promise.resolve(1);
  const key = `${venue}:${native}`;
  let size = contracts.get(key);
  if (!size) {
    // Through the relay where the exchange answers no page.
    size = fetch(contract.url(native))
      .catch(() => fetch(`/api/relay/rest?url=${encodeURIComponent(contract.url(native))}`))
      .then((r) => r.json())
      .then((b) => contract.read(b, native) || 0)
      .catch(() => 0)
      .then((n) => {
        // Not known: asked again next time rather than counting contracts as coins.
        if (!n) contracts.delete(key);
        return n;
      });
    contracts.set(key, size);
  }
  return size;
}

/** A hit older than this on arrival is a replay, not news. */
const STALE_MS = 60_000;

const connections = new Map<string, Connection>();

/**
 * `market`'s liquidations on its exchange, one of `DIRECT`'s: `hit` hears each
 * in coins, `state` the socket. Until the returned call.
 */
export function listen(market: string, hit: (time: number, price: number, qty: number, long: boolean) => void, state: StreamListener['state']): () => void {
  const ref = parseMarket(market);
  const make = ref && PROTOCOLS[ref.venue];
  if (!ref || !make) return () => {};
  let off: (() => void) | null = null;
  let closed = false;
  state('connecting', false);
  void (async () => {
    const native = await nativeOf(market);
    const per = await coinsPer(ref.venue, native);
    if (closed) return;
    if (!per) return state('stalled', false);
    let conn = connections.get(ref.venue);
    if (!conn) {
      conn = new Connection(make());
      connections.set(ref.venue, conn);
    }
    const topic = conn.topic({ kind: 'liquidations', symbol: native }, ref.venue as Venue);
    off = conn.add(
      topic,
      {
        message: (m) => {
          // OKX replays one from the day before to a new subscription: news only if it just happened.
          const time = m.kind === 'liquidation' ? m.time || Date.now() : 0;
          if (m.kind === 'liquidation' && Date.now() - time < STALE_MS && m.price > 0 && m.qty > 0 && Number.isFinite(m.price * m.qty)) hit(time, m.price, m.qty * per, m.long);
        },
        state,
      },
      true,
    );
  })();
  return () => {
    closed = true;
    off?.();
  };
}
