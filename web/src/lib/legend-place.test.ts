/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import { listedAtTop } from './legend-place.ts';

const drawn = new Set(['price', 'fx0', 'fx1', 'fx2']);
const strips = ['fx0', 'fx1'];

Deno.test('a strip drawing on the candles is listed under the symbol, a strip of its own figures at its strip', () => {
  assertEquals(listedAtTop({ group: 'price' }, drawn, strips), true);
  assertEquals(listedAtTop({ group: 'pct' }, drawn, strips), true, 'its pane is not drawn');
  assertEquals(listedAtTop({ group: 'fx0', onCandles: true }, drawn, strips), true);
  assertEquals(listedAtTop({ group: 'fx1', onCandles: false }, drawn, strips), false);
  assertEquals(listedAtTop({ group: 'fx2', onCandles: true }, drawn, strips), false, 'a pane of its own keeps its legend');
});
