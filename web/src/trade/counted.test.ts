/// <reference lib="deno.ns" />
import { assert, assertEquals } from 'jsr:@std/assert@1';
import { fillRows, LIGHTER_TAG, ours } from './counted.ts';
import type { AccountRef, Fill } from './protocol.ts';

Deno.test('tradoor knows its own orders on each exchange', () => {
  assert(ours('hyperliquid', '0x7d0a00112233445566778899aabbccdd'));
  assert(!ours('hyperliquid', '0x1234'));
  assert(ours('bitget', 'tdm4x1abc'));
  assert(!ours('bitget', '1234567'));
  assert(ours('gate', 't-tdm4x1abc'));
  assert(!ours('gate', 't-other'));
  assert(ours('lighter', String(LIGHTER_TAG * 2 ** 40 + 12345)));
  assert(!ours('lighter', '12345'));
  assert(!ours('lighter', String(2 ** 47 + 1)));
  assert(!ours('gate', undefined));
});

Deno.test('only tradoor’s fills are counted, by their notional', () => {
  const a = { venue: 'gate', network: 'mainnet', owner: 'ABC', accountIndex: 0 } as AccountRef;
  const f = (cloid: string | undefined, price: number, size: number): Fill => ({ coin: 'BTC', price, size, buy: true, time: 1, dir: 'Buy', pnl: 0, fee: 0.5, oid: 1, tid: 9, crossed: true, ...(cloid ? { cloid } : {}) });
  const rows = fillRows(a, [f('t-td1', 100, 2), f(undefined, 100, 2), f('t-td2', 50, -3)]);
  assertEquals(rows.map((r) => r.notional), [200, 150]);
  assertEquals(rows[0]!.account, 'abc');
});

Deno.test('a fill goes under the exchange’s own id, the same on every load', () => {
  const a = { venue: 'bitget', network: 'mainnet', owner: 'k', accountIndex: 0 } as AccountRef;
  const f: Fill = { coin: 'BTC', price: 100, size: 1, buy: true, time: 1, dir: 'Open Long', pnl: 0, fee: 0, oid: 1, tid: 3, xid: '1234567890123', crossed: false, cloid: 'td1' };
  assertEquals(fillRows(a, [f])[0]!.tid, '1234567890123');
  assertEquals(fillRows(a, [{ ...f, xid: undefined }])[0]!.tid, '3');
});
