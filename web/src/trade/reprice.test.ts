import { assertEquals } from 'jsr:@std/assert';
import { reprice } from './reprice.ts';

const short = { coin: 'BTC', size: -0.0042, entry: 47_297.8, value: 198.65, pnl: 2.86, roe: 2.0105, liquidation: null, leverage: 150, cross: true, margin: 1.4225, funding: 0 };

Deno.test('a short at the price now: its PnL, return and value follow the mark', () => {
  const p = reprice(short, 47_000)!;
  assertEquals(+p.pnl.toFixed(4), 1.2508);
  assertEquals(+p.roe.toFixed(4), 0.8793);
  assertEquals(+p.value.toFixed(2), 197.4);
});

Deno.test('no price, or the price it is at already: left as it is; ten cents of a move is not', () => {
  assertEquals(reprice(short, 0), null);
  const at = { ...short, pnl: (46_617 - 47_297.8) * -0.0042 };
  assertEquals(reprice(at, 46_617), null);
  assertEquals(+reprice(at, 46_617.1)!.pnl.toFixed(5), 2.85894, 'a short of 0.0042 moves under half a cent: still worked out');
});
