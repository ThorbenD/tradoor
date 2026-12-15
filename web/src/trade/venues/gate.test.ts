import { assertEquals } from 'jsr:@std/assert';
import { BROKER } from '../broker.ts';
import { VENUE_INFO } from '../protocol.ts';
import { apiSignText, decimals, restSignText } from './gate.ts';
import { hmac512hex, queryOf } from './rest.ts';

// Signatures checked against Python's hmac/hashlib on the same text.
Deno.test('a WebSocket API request is signed as Gate signs it', async () => {
  const text = apiSignText('futures.order_place', { contract: 'BTC_USDT', size: 10, price: '0', tif: 'ioc' }, 1_700_000_000);
  assertEquals(text, 'api\nfutures.order_place\n{"contract":"BTC_USDT","size":10,"price":"0","tif":"ioc"}\n1700000000');
  assertEquals(await hmac512hex('secret123', text), '2d9fc1e45baca77a3963b7f258db674ff9942594e664d5f61916d822f5fa21f301ca5bcbcd6d30d10d5fb3478b1f2cc2fa20a6b7c4bc105235fe1723e23050b0');
});

Deno.test('a REST request signs its path, sorted query and body hash', async () => {
  const post = await restSignText('POST', '/api/v4/futures/usdt/orders', '', '{"contract":"BTC_USDT","size":-3}', 1_700_000_000);
  assertEquals(await hmac512hex('secret123', post), '3f9f69c5479060428b0e7fc2e33e0fd425bdb4ce2f96178201dc8c4f0a6d20dda852d66284399f8a90c6455df5a290a1d9d7e245774314eb050cecb0f40e2c56');
  const q = queryOf({ status: 'open', limit: 100, contract: undefined });
  assertEquals(q, 'limit=100&status=open');
  const get = await restSignText('GET', '/api/v4/futures/usdt/orders', q, '', 1_700_000_000);
  assertEquals(await hmac512hex('secret123', get), 'd2c2d2a7e387cfebb7d358067ca57f21e915b738c6d3da9b060e9b9d645fbdabf42e3caa3e512605929ef5d3c1f2747c1d8de662105b8baf34cae723985a7ff7');
});

Deno.test("Gate's orders carry tradoor's broker id", () => {
  assertEquals(BROKER.gate, 'tradoortradoor');
  assertEquals(VENUE_INFO.gate.chart, 'gate-perp');
  assertEquals(VENUE_INFO.gate.connect, 'apiKey');
  assertEquals(VENUE_INFO.gate.passphrase, undefined);
});

Deno.test('a contract step in decimals', () => {
  assertEquals(decimals(0.0001), 4);
  assertEquals(decimals(0.1), 1);
  assertEquals(decimals(1), 0);
  assertEquals(decimals(10_000_000), 0);
  assertEquals(decimals(0.000000001), 9);
});
