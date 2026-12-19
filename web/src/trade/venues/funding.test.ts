import { assertEquals } from 'jsr:@std/assert';
import { readFunding as bitget } from './bitget.ts';
import { readFunding as gate } from './gate.ts';
import { readFunding as hl } from './hl.ts';
import { readFunding as lighter } from './lighter.ts';

Deno.test("Hyperliquid: usdc is what the account got (a short paying it below zero), the position's size signed", () => {
  const f = hl(1_797_000_000_000, { type: 'funding', coin: 'SOL', usdc: '-2.761944', szi: '-286.11', fundingRate: '-0.0001742969', nSamples: null });
  assertEquals(f, { coin: 'SOL', time: 1_797_000_000_000, amount: -2.761944, rate: -0.0001742969, size: -286.11 });
});

Deno.test('Lighter: seconds to ms, the market to its coin, a short signed', () => {
  const f = lighter({ timestamp: 1_797_000_000, market_id: 1, funding_id: 9, change: '-0.42', discount: '0', rate: '0.0001', position_size: '0.5', position_side: 'short' }, (id) => (id === 1 ? 'BTC' : undefined));
  assertEquals(f, { coin: 'BTC', time: 1_797_000_000_000, amount: -0.42, rate: 0.0001, size: -0.5 });
  assertEquals(lighter({ timestamp: 1, market_id: 7, change: '1' }, () => undefined), null);
});

Deno.test('Bitget: in is taken, out paid, whatever sign the amount has; other records and unknown symbols left out', () => {
  const coinOf = (s: string) => (s === 'BTCUSDT' ? 'BTC' : undefined);
  const out = bitget({ symbol: 'BTCUSDT', type: 'CONTRACT_MAIN_SETTLE_FEE_USER_OUT', amount: '0.95', positionAmount: '0.02', ts: '1797000000000' }, coinOf);
  assertEquals(out, { coin: 'BTC', time: 1_797_000_000_000, amount: -0.95, rate: NaN, size: 0.02 });
  assertEquals(bitget({ symbol: 'BTCUSDT', type: 'MARGIN_SETTLE_FEE_USER_IN', amount: '-0.3', ts: '1' }, coinOf)?.amount, 0.3);
  assertEquals(bitget({ symbol: 'BTCUSDT', type: 'ORDER_DEALT_IN', amount: '5', ts: '1' }, coinOf), null);
  assertEquals(bitget({ symbol: 'XYZUSDT', type: 'MARGIN_SETTLE_FEE_USER_IN', amount: '1', ts: '1' }, coinOf), null);
});

Deno.test("Gate: the account book's seconds kept whole in ms, the change as paid or taken", () => {
  const f = gate({ time: 1_797_000_000.123, change: '-0.0123', balance: '100', type: 'fund', text: 'BTC_USDT:123', contract: 'BTC_USDT' }, (c) => (c === 'BTC_USDT' ? 'BTC' : undefined));
  assertEquals(f, { coin: 'BTC', time: 1_797_000_000_123, amount: -0.0123, rate: NaN, size: 0 });
});
