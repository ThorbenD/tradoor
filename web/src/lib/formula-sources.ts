/**
 * The built-in indicators written as formulas (crates/frost-script/sources, which
 * the formula crate's tests hold to the indicators' own numbers), and the new
 * formula's first text. Loaded with the editor and the settings dialog alone.
 */
import type { CommunityScript } from './api';
import atr from '../../../crates/frost-script/sources/atr.frost?raw';
import avwap from '../../../crates/frost-script/sources/avwap.frost?raw';
import bb from '../../../crates/frost-script/sources/bb.frost?raw';
import cvd from '../../../crates/frost-script/sources/cvd.frost?raw';
import ema from '../../../crates/frost-script/sources/ema.frost?raw';
import emacross from '../../../crates/frost-script/sources/emacross.frost?raw';
import flowmarks from '../../../crates/frost-script/sources/flowmarks.frost?raw';
import fvg from '../../../crates/frost-script/sources/fvg.frost?raw';
import aggregatedfunding from '../../../crates/frost-script/sources/aggregatedfunding.frost?raw';
import longshortratio from '../../../crates/frost-script/sources/longshortratio.frost?raw';
import aggregatedliquidations from '../../../crates/frost-script/sources/aggregatedliquidations.frost?raw';
import aggregatedvolume from '../../../crates/frost-script/sources/aggregatedvolume.frost?raw';
import wavetrendmtf from '../../../crates/frost-script/sources/wavetrendmtf.frost?raw';
import coinbasepremium from '../../../crates/frost-script/sources/coinbasepremium.frost?raw';
import fedspread from '../../../crates/frost-script/sources/fedspread.frost?raw';
import cvdaggregated from '../../../crates/frost-script/sources/cvdaggregated.frost?raw';
import ichimoku from '../../../crates/frost-script/sources/ichimoku.frost?raw';
import keltner from '../../../crates/frost-script/sources/keltner.frost?raw';
import keylevels from '../../../crates/frost-script/sources/keylevels.frost?raw';
import macd from '../../../crates/frost-script/sources/macd.frost?raw';
import moon from '../../../crates/frost-script/sources/moon.frost?raw';
import obv from '../../../crates/frost-script/sources/obv.frost?raw';
import anchorlevels from '../../../crates/frost-script/sources/anchorlevels.frost?raw';
import pvsra from '../../../crates/frost-script/sources/pvsra.frost?raw';
import ribbon from '../../../crates/frost-script/sources/ribbon.frost?raw';
import rsi from '../../../crates/frost-script/sources/rsi.frost?raw';
import sessions from '../../../crates/frost-script/sources/sessions.frost?raw';
import sma from '../../../crates/frost-script/sources/sma.frost?raw';
import smacross from '../../../crates/frost-script/sources/smacross.frost?raw';
import stochrsi from '../../../crates/frost-script/sources/stochrsi.frost?raw';
import supertrend from '../../../crates/frost-script/sources/supertrend.frost?raw';
import swingmap from '../../../crates/frost-script/sources/swingmap.frost?raw';
import volume from '../../../crates/frost-script/sources/volume.frost?raw';
import volumedelta from '../../../crates/frost-script/sources/volumedelta.frost?raw';
import vwap from '../../../crates/frost-script/sources/vwap.frost?raw';

/** The built-in indicators' workings, by study kind or layer, as scripts: what their Source tab shows. */
export const SOURCES: Record<string, { name: string; source: string }> = {
  ribbon: { name: 'EMA 12/25 Ribbon', source: ribbon },
  volume: { name: 'Volume', source: volume },
  sma: { name: 'Simple Moving Average', source: sma },
  ema: { name: 'Exponential Moving Average', source: ema },
  bb: { name: 'Bollinger Bands', source: bb },
  keltner: { name: 'Keltner Channels', source: keltner },
  supertrend: { name: 'SuperTrend', source: supertrend },
  ichimoku: { name: 'Ichimoku Cloud', source: ichimoku },
  rsi: { name: 'Relative Strength Index', source: rsi },
  stochrsi: { name: 'Stochastic RSI', source: stochrsi },
  macd: { name: 'MACD', source: macd },
  atr: { name: 'Average True Range', source: atr },
  volumedelta: { name: 'Volume Delta', source: volumedelta },
  cvd: { name: 'Cumulative Volume Delta', source: cvd },
  vwap: { name: 'VWAP', source: vwap },
  avwap: { name: 'Anchored VWAP', source: avwap },
  keylevels: { name: 'Historical Key Levels', source: keylevels },
  swingmap: { name: 'Swing Structure Map', source: swingmap },
  sessions: { name: 'Trading Sessions', source: sessions },
  moon: { name: 'Moon Phases', source: moon },
  flow: { name: 'Net Taker Flow Marks', source: flowmarks },
};

/**
 * tradoor's own scripts the picker offers beside the built-in indicators, by id
 * (an id with a dot is never one the server gives): what the picker lists, and their text.
 */
export const BUILT_IN: Record<string, { name: string; about: string; keywords: string; where: string }> = {
  'tradoor.cvdaggregated': {
    name: 'CVD Aggregated',
    where: 'under candles',
    about: 'One coin’s cumulative volume delta on each exchange you tick, a line each, and their total, under the candles or in its own pane: perpetuals, spot or both, in coins or dollars. A Frost Script: its source shows how to read any market with cvd("bybit-perp").',
    keywords: 'cvd cumulative volume delta exchanges aggregate aggregated combined multi exchange screener perp spot binance bybit okx coinbase frost script',
  },
  'tradoor.wavetrendmtf': {
    name: 'WaveTrend MTF',
    where: 'own pane',
    about: 'A WaveTrend momentum oscillator with a smoothed Money Flow Index area and dots where the wave turns in an extreme zone. Oscillator lines join divergence pivots on the chart’s timeframe. A rail marker such as ◆ 1d shows when a daily divergence was confirmed. The optional spot-against-perpetual line shows the difference in the share of Binance volume bought at market, in percentage points. The larger dots, divergence stars and optional panel’s Day and Swing calls use tradoor’s own rules. These signals have not been tested for profit. A Frost Script: its source shows how to read other timeframes with timeframe("4h", …).',
    keywords: 'wavetrend wave trend oscillator momentum money flow mfi divergence multi timeframe mtf cipher market overbought oversold frost script',
  },
  'tradoor.aggregatedvolume': {
    name: 'Aggregated Volume',
    where: 'own pane',
    about: 'One coin’s volume on each exchange you tick, added up into one bar: perpetuals, spot or both, in coins or dollars, green where buyers took more across them and red where sellers did. A Frost Script: each exchange is volume("bybit-perp").',
    keywords: 'aggregated volume exchanges combined total multi exchange perp spot coins dollars binance bybit okx coinbase frost script',
  },
  'tradoor.aggregatedliquidations': {
    name: 'Aggregated Liquidations',
    where: 'own pane',
    about: 'Positions closed out on every perpetual exchange, added up each bar: shorts above the line, longs below, in dollars or coins, or netted. Kept by the tradoor server for the coins it follows, from the day it began. A Frost Script: volume("liquidations-usd").',
    keywords: 'aggregated liquidations liqs rekt long short squeeze forced exchanges combined dollars coins frost script',
  },
  'tradoor.aggregatedfunding': {
    name: 'Aggregated Funding',
    where: 'own pane',
    about: 'One coin’s funding rate on Binance, Bybit, OKX, Deribit and Hyperliquid, each weighted by its open interest, in percent per eight hours or any hours you set: each bar’s average or its close. Recorded by the tradoor server. A Frost Script: close("funding").',
    keywords: 'aggregated funding rate perpetual open interest weighted oi 8h hours average longs shorts pay exchanges frost script',
  },
  'tradoor.longshortratio': {
    name: 'Long/Short Ratio',
    where: 'own pane',
    about: 'Accounts long over accounts short on Binance, Bybit and OKX perpetuals, averaged or one exchange, or the share long in percent. Recorded by the tradoor server every five minutes and kept from the day it began. A Frost Script: close("longshort").',
    keywords: 'long short ratio accounts positioning sentiment crowd longs shorts binance bybit okx frost script',
  },
  'tradoor.coinbasepremium': {
    name: 'Coinbase Premium',
    where: 'own pane',
    about: 'How far Coinbase’s dollar price sits above or below Binance’s tether price, in percent, each bar: buyers in the United States paying up, or selling harder. A Frost Script: close("coinbase-spot@USD") against close("binance-spot").',
    keywords: 'coinbase premium index gap spread usd usdt us demand binance frost script',
  },
  'tradoor.fedspread': {
    name: 'Fed Target less 2Y Yield',
    where: 'own pane',
    about: 'The upper limit of the Fed’s target range less the two-year Treasury yield, in percentage points, with a zero line: FRED’s DFEDTARU against TradingView’s TVC:US02Y. Above zero the market has priced rate cuts in. The daily closes of the New York Fed and the Treasury, so on daily and longer charts. A Frost Script: close("index:DFEDTARU") less close("index:US02Y").',
    keywords: 'fed target rate federal funds dfedtaru 2 year yield us02y treasury spread cuts priced bottom macro fred frost script',
  },
  'tradoor.flowmarks': {
    name: 'Net Taker Flow Marks',
    where: 'on candles',
    about: 'Bars whose net taker flow in dollars ran past a size, marked where they closed, the dot larger each time the flow doubles it: from each bar’s own buyers, so as far back as the chart goes, on any market. A Frost Script to copy and change: add another exchange’s flow with delta("bybit-perp").',
    keywords: 'flow net taker marks delta buyers sellers orderflow aggressor big minute dots frost script',
  },
  'tradoor.fvg': {
    name: 'FVG Order Blocks',
    where: 'on candles',
    about: 'Fair value gaps, three bars whose first and third never traded at the same price, shaded with their size in percent, and the block each starts: one ATR deep on its far side, carried right until a close goes through it, the latest few each way. A Frost Script: each new gap is an alert(…).',
    keywords: 'fvg fair value gap imbalance order block ob smart money smc ict zone supply demand liquidity void frost script',
  },
  'tradoor.anchorlevels': {
    name: 'Anchor Levels',
    where: 'on candles',
    about: 'Volume-weighted average prices of the day, week and month, from the all-time high and low and from the latest swings; Fib retracements, EMAs, fair value gaps and the daily open on the candles, and the cumulative volume delta in a strip at their foot. A Frost Script.',
    keywords: 'anchor levels vwap anchored swing all time high low fib fibonacci ema fair value gap fvg daily open cvd cumulative volume delta frost script',
  },
  'tradoor.pvsra': {
    name: 'PVSRA',
    where: 'on candles',
    about: 'Candles coloured by how unusual their volume was, the unusual ones left as zones until price comes back through them; daily open, yesterday and last week, floor pivots and M levels, ADR and its relatives, Psy and the weekly interest level, market sessions, and EMAs of this chart and a longer timeframe. A Frost Script: vector candles, ADR and WIL breaks are alerts.',
    keywords: 'pvsra vector candles climax volume spread analysis vsa zone imbalance daily open yesterday last week adr awr amr pivot m levels psy wil weekly interest level session london new york tokyo ema frost script',
  },
  'tradoor.emacross': {
    name: 'EMA Cross',
    where: 'on candles',
    about: 'A fast and a slow EMA, 9 and 21 to start with, an Up mark where the fast one goes above and Down where it goes below. Each cross is an alert(…), so it can be an alert of its own: Alerts, Script. A Frost Script, its whole source in the editor.',
    keywords: 'ema cross crossover crossunder exponential moving average fast slow 9 21 golden death signal alert frost script',
  },
  'tradoor.smacross': {
    name: 'SMA Cross',
    where: 'on candles',
    about: 'A fast and a slow SMA, 50 and 200 to start with, Golden where the fast one goes above and Death where it goes below. Each cross is an alert(…), so it can be an alert of its own: Alerts, Script. A Frost Script, its whole source in the editor.',
    keywords: 'sma cross crossover crossunder simple moving average fast slow 50 200 golden cross death cross signal alert frost script',
  },
  'tradoor.obv': {
    name: 'On-Balance Volume',
    where: 'own pane',
    about: 'A bar’s volume added when it closes up and taken away when it closes down, kept as a running total, with an SMA or EMA of it: in coins or dollars. A Frost Script.',
    keywords: 'obv on balance volume flow accumulation distribution frost script',
  },
};

export const SCRIPTS: Record<string, string> = { 'tradoor.cvdaggregated': cvdaggregated, 'tradoor.wavetrendmtf': wavetrendmtf, 'tradoor.aggregatedvolume': aggregatedvolume, 'tradoor.aggregatedliquidations': aggregatedliquidations, 'tradoor.aggregatedfunding': aggregatedfunding, 'tradoor.longshortratio': longshortratio, 'tradoor.coinbasepremium': coinbasepremium, 'tradoor.fedspread': fedspread, 'tradoor.flowmarks': flowmarks, 'tradoor.fvg': fvg, 'tradoor.anchorlevels': anchorlevels, 'tradoor.pvsra': pvsra, 'tradoor.obv': obv, 'tradoor.emacross': emacross, 'tradoor.smacross': smacross };

/** One of them, as the Community gives a script; not found, as it says so. */
export function builtIn(id: string): CommunityScript & { source: string } {
  const b = BUILT_IN[id];
  if (!b) throw Object.assign(new Error('no such script'), { status: 404 });
  return { id, name: b.name, source: SCRIPTS[id]!, about: b.about, preview: null, username: 'tradoor', updated: 0, created: 0 };
}

/** The built-ins a script cannot be written for, and why: each reads what a script is not given. */
export const UNWRITTEN: Record<string, string> = {
  liquidations: 'It reads the liquidations the exchanges report as they happen. A script is given the chart’s candles alone.',
  vpvr: 'It reads the bars on screen, which change as you scroll and zoom. A script works out each bar from the bars before it.',
  oi: 'It is drawn by the chart itself, from the open interest the tradoor server records. A script reads the same with close("oi"), or open, high and low of it; "oi:ETH" another coin’s.',
  vwaplevels: 'It reads hourly and daily bars the chart loads beside its own, back to the start of last year, so a minute chart has the year’s levels. A script is given the chart’s own bars alone.',
  liqmap: 'It reads the server’s estimate of where open positions would be liquidated, worked out from every exchange’s open interest. A script is given the candles alone.',
};

/** To start from in the editor: the built-ins, and tradoor's own scripts. */
export const EXAMPLES: { name: string; source: string }[] = [...Object.values(SOURCES), { name: 'CVD Aggregated', source: cvdaggregated }, { name: 'WaveTrend MTF', source: wavetrendmtf }, { name: 'Aggregated Volume', source: aggregatedvolume }, { name: 'Aggregated Liquidations', source: aggregatedliquidations }, { name: 'Aggregated Funding', source: aggregatedfunding }, { name: 'Long/Short Ratio', source: longshortratio }, { name: 'Coinbase Premium', source: coinbasepremium }, { name: 'Fed Target less 2Y Yield', source: fedspread }, { name: 'On-Balance Volume', source: obv }, { name: 'FVG Order Blocks', source: fvg }, { name: 'Anchor Levels', source: anchorlevels }, { name: 'PVSRA', source: pvsra }, { name: 'EMA Cross', source: emacross }, { name: 'SMA Cross', source: smacross }];

export const NEW_FORMULA = `// My indicator
// Lines that start with // are notes. Each line below is worked out on every bar.
input length = 20 min 2 max 500 "Length"
average = ema(close, length)
plot(average, "Average", blue)
mark(crossover(close, average), "Up", below, green)
`;

