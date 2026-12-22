/// <reference lib="deno.ns" />
// Hyperliquid's account side without a network: how an algo's own order is read back.
import { assertEquals } from 'jsr:@std/assert@1';
import { HlConn } from './hl.ts';
import type { AccountRef } from '../protocol.ts';

const REF = { id: 'h', venue: 'hyperliquid', network: 'testnet', owner: '0xabc', label: 'H', mode: 'trade', agent: null, validUntil: 0, created: 0 } as unknown as AccountRef;
const child = { id: '0x0000000000000000000000000000abcd', coin: 'BTC', buy: true, size: 0.002, price: 45_100, tif: 'Ioc' as const, reduceOnly: false };

Deno.test("an algo's IOC slice whose answer was lost is found by its own id in the fills: counted, not sent again", () => {
  const c = new HlConn(REF, {} as never);
  assertEquals(c.childState(child).known, false);
  c.state.fills = [{ coin: 'BTC', price: 45_050, size: 0.002, buy: true, time: 1, dir: 'Open Long', pnl: 0, fee: 0.04, oid: 991, tid: 1, crossed: true, cloid: child.id }];
  const st = c.childState(child);
  assertEquals([st.open, st.filled, st.avg, st.known], [false, 0.002, 45_050, true]);
});
