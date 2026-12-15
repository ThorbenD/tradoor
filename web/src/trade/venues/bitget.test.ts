import { assertEquals } from 'jsr:@std/assert';
import { BROKER } from '../broker.ts';
import { VENUE_INFO, VENUE_LIST } from '../protocol.ts';
import { fixed, prehash, restOrder, sign } from './bitget.ts';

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

Deno.test('a REST request signs its sorted query, or its JSON body, after the time, method and path', () => {
  const get = prehash('1700000000000', 'GET', '/api/v3/trade/fills', { limit: '100', category: 'USDT-FUTURES', orderId: undefined });
  assertEquals(get.query, 'category=USDT-FUTURES&limit=100');
  assertEquals(get.text, '1700000000000GET/api/v3/trade/fills?category=USDT-FUTURES&limit=100');
  const post = prehash('1700000000000', 'POST', '/api/v3/account/set-leverage', { category: 'USDT-FUTURES', symbol: 'BTCUSDT', leverage: '10', posSide: undefined });
  assertEquals(post.body, '{"category":"USDT-FUTURES","symbol":"BTCUSDT","leverage":"10"}');
  assertEquals(post.text, `1700000000000POST/api/v3/account/set-leverage${post.body}`);
});

Deno.test('an order sent over REST instead of the socket keeps its fields in REST spelling', () => {
  const o = restOrder({ symbol: 'BTCUSDT', qty: '0.01', side: 'sell', orderType: 'market', reduceOnly: 'YES', takeprofit: '40000', stoploss: '50000', clientOid: 'td1' });
  assertEquals(o, { category: 'USDT-FUTURES', symbol: 'BTCUSDT', qty: '0.01', side: 'sell', orderType: 'market', clientOid: 'td1', reduceOnly: 'yes', takeProfit: '40000', stopLoss: '50000' });
});
