/**
 * Every trade and the order book on the newer exchanges, for the DOM, the tape
 * and footprints recorded in the browser, gathered from their modules (venues/).
 * On its own because a chart loads `orderflow-streams`, and only a market on one
 * of these needs any of this.
 */
import type { Protocol } from './streams';
import * as gate from '../venues/gate';
import * as aster from '../venues/aster';
import * as htx from '../venues/htx';
import * as bitfinex from '../venues/bitfinex';
import * as deribit from '../venues/deribit';
import * as coinbase from '../venues/coinbase';
import * as bitstamp from '../venues/bitstamp';
import * as bingx from '../venues/bingx';
import * as blofin from '../venues/blofin';
import * as bitunix from '../venues/bitunix';

export const SOCKETS: Record<string, () => Protocol> = Object.assign({}, gate.FLOW, aster.FLOW, htx.FLOW, bitfinex.FLOW, deribit.FLOW, coinbase.FLOW, bitstamp.FLOW, bingx.FLOW, blofin.FLOW, bitunix.FLOW);
