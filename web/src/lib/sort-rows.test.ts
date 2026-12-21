/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import { nextSort, sortRows } from './sort-rows.ts';

const rows = [
  { coin: 'SOL', pnl: 5 },
  { coin: 'btc', pnl: -2 },
  { coin: 'ETH', pnl: null },
  { coin: '1000PEPE', pnl: 5 },
  { coin: 'XRP', pnl: 12 },
];

Deno.test('numbers sort either way, nothing last, ties in their order', () => {
  assertEquals(sortRows(rows, (r) => r.pnl, true).map((r) => r.coin), ['XRP', 'SOL', '1000PEPE', 'btc', 'ETH']);
  assertEquals(sortRows(rows, (r) => r.pnl, false).map((r) => r.coin), ['btc', 'SOL', '1000PEPE', 'XRP', 'ETH']);
});

Deno.test('words sort A to Z, case aside, numbers in them as numbers', () => {
  assertEquals(sortRows(rows, (r) => r.coin, false).map((r) => r.coin), ['1000PEPE', 'btc', 'ETH', 'SOL', 'XRP']);
  assertEquals(sortRows([{ k: 'C10' }, { k: 'C9' }], (r) => r.k, false).map((r) => r.k), ['C9', 'C10']);
});

Deno.test('a click sorts, a second reverses, a third lets go', () => {
  assertEquals(nextSort(null, 'pnl', false), { col: 'pnl', desc: true });
  assertEquals(nextSort({ col: 'pnl', desc: true }, 'pnl', false), { col: 'pnl', desc: false });
  assertEquals(nextSort({ col: 'pnl', desc: false }, 'pnl', false), null);
  assertEquals(nextSort(null, 'coin', true), { col: 'coin', desc: false });
  assertEquals(nextSort({ col: 'coin', desc: false }, 'coin', true), { col: 'coin', desc: true });
  assertEquals(nextSort({ col: 'pnl', desc: true }, 'coin', true), { col: 'coin', desc: false });
});
