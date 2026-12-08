import { assertEquals } from 'jsr:@std/assert@1';
import { x18 } from './socket.ts';

Deno.test('Nado prices are read by moving the point, so a tick stays a tick', () => {
  assertEquals(x18('46783300000000000000000'), 46783.3, 'dividing by 1e18 gives 46783.299999999996');
  assertEquals(x18('2512340000000000000000'), 2512.34);
  assertEquals(x18('-2500000000000000'), -0.0025, 'a short');
  assertEquals(x18('1'), 1e-18);
  assertEquals(x18(5e18), 5, 'a number as it is');
});
