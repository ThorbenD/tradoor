import { assertEquals } from 'jsr:@std/assert';
import { BROKER } from '../broker.ts';
import { VENUE_INFO, VENUE_LIST } from '../protocol.ts';
import { fixed, sign } from './bitget.ts';

Deno.test('a Bitget login is signed as its docs say: base64 of HMAC-SHA256 over time, GET and /user/verify', async () => {
  assertEquals(await sign('secret123', '1700000000000GET/user/verify'), 'n/p53Ym6xhAzk35TS9CWx1K1kHFuyORfMM6NM9Z99uY=');
});

Deno.test('sizes and prices go to Bitget as plain decimals', () => {
  assertEquals(fixed(0.0001, 4), '0.0001');
  assertEquals(fixed(1e-7, 8), '0.00000010');
  assertEquals(fixed(45201.6, 1), '45201.6');
});

Deno.test("tradoor's Bitget broker code is in every build", () => {
  assertEquals(BROKER.bitget, 'b59zu');
});

Deno.test('every venue the page lists has its fees, networks and chart market', () => {
  for (const v of VENUE_LIST) {
    const i = VENUE_INFO[v];
    assertEquals(i.chart.endsWith('-perp'), true);
    assertEquals(i.networks.length > 0, true);
    assertEquals(i.fee.taker >= i.fee.maker, true);
  }
});
