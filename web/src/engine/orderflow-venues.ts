/**
 * Every trade and the order book on the newer exchanges, for the DOM, the tape
 * and footprints recorded in the browser, gathered from their modules (venues/).
 * On its own because a chart loads `orderflow-streams`, and only a market on one
 * of these needs any of this.
 */
import type { Protocol } from './streams';
import * as gate from '../venues/gate/flow';
import * as aster from '../venues/aster/flow';
import * as htx from '../venues/htx/flow';
import * as bitfinex from '../venues/bitfinex/flow';
import * as deribit from '../venues/deribit/flow';
import * as coinbase from '../venues/coinbase/flow';
import * as bitstamp from '../venues/bitstamp/flow';
import * as bingx from '../venues/bingx/flow';
import * as blofin from '../venues/blofin/flow';
import * as bitunix from '../venues/bitunix/flow';
import * as upbit from '../venues/upbit/flow';
import * as bithumb from '../venues/bithumb/flow';
import * as kucoin from '../venues/kucoin/flow';
import * as cryptocom from '../venues/cryptocom/flow';
import * as hashkey from '../venues/hashkey/flow';
import * as mexc from '../venues/mexc/flow';
import * as woofi from '../venues/woofi/flow';
import * as nado from '../venues/nado/flow';
import * as poloniex from '../venues/poloniex/flow';

export const SOCKETS: Record<string, () => Protocol> = Object.assign({}, gate.FLOW, aster.FLOW, htx.FLOW, bitfinex.FLOW, deribit.FLOW, coinbase.FLOW, bitstamp.FLOW, bingx.FLOW, blofin.FLOW, bitunix.FLOW, upbit.FLOW, bithumb.FLOW, kucoin.FLOW, cryptocom.FLOW, hashkey.FLOW, mexc.FLOW, woofi.FLOW, nado.FLOW, poloniex.FLOW);
