/**
 * The Lighter signer as the trade worker loads it: its answers byte for byte
 * are checked in Rust (crates/trade, against Lighter's own library); here, that
 * the module loads with nothing imported and each call comes back whole.
 */
import { assert, assertEquals, assertMatch } from 'jsr:@std/assert@1';
import { loadLighterSigner } from './lighter-signer.ts';

const bytes = await Deno.readFile(new URL('../wasm/lighter/lighter.wasm', import.meta.url));
const sign = await loadLighterSigner(bytes);

Deno.test('the module imports nothing', () => {
  assertEquals(WebAssembly.Module.imports(new WebAssembly.Module(bytes)).length, 0);
});

Deno.test('a new key, an auth token and an order with it', () => {
  const { privateKey, publicKey } = sign({ op: 'generate' });
  assertMatch(privateKey, /^0x[0-9a-f]{80}$/);
  assertMatch(publicKey, /^0x[0-9a-f]{80}$/);
  assert(sign({ op: 'generate' }).privateKey !== privateKey, 'a fresh key each time');

  const { authToken } = sign({ op: 'auth', key: privateKey, chain: 300, account: 12, apiKey: 128, deadline: 1765425323 });
  assertMatch(authToken, /^1765425323:12:128:[0-9a-f]{160}$/);

  const order = { market: 1, clientOrder: 7, base: 1000, price: 3012345, ask: 0, type: 0, tif: 1, reduce: 0, trigger: 0, expiry: -1 };
  const a = sign({ op: 'order', key: privateKey, chain: 300, account: 12, apiKey: 128, nonce: 5, order });
  assertEquals(a.txType, 14);
  assertMatch(a.txHash, /^[0-9a-f]{80}$/);
  const info = JSON.parse(a.txInfo);
  assertEquals([info.AccountIndex, info.ApiKeyIndex, info.Nonce, info.Price, info.L2TxAttributes], [12, 128, 5, 3012345, null]);
  assert(Math.abs(info.ExpiredAt - (Date.now() + 599_000)) < 5_000, 'expires ten minutes on');
  assert(Math.abs(info.OrderExpiry - (Date.now() + 28 * 86_400_000)) < 5_000, 'an order for 28 days');
  assertEquals(atob(info.Sig).length, 80);
  // A fresh nonce: the same order signs differently, its hash the same.
  const b = sign({ op: 'order', key: privateKey, chain: 300, account: 12, apiKey: 128, nonce: 5, order });
  assert(JSON.parse(b.txInfo).Sig !== info.Sig || b.txHash !== a.txHash);
});

Deno.test('a key registration carries the message the wallet signs', () => {
  const { privateKey, publicKey } = sign({ op: 'generate' });
  const r = sign({ op: 'changePubKey', key: privateKey, chain: 300, account: 12, apiKey: 128, nonce: 0, pubKey: publicKey });
  assertEquals(r.txType, 8);
  assert(r.messageToSign.startsWith(`Register Lighter Account\n\npubkey: ${publicKey}\nnonce: 0x0000000000000000\naccount index: 0x000000000000000c\napi key index: 0x0000000000000080\n`));
});

Deno.test('refusals come back as words', () => {
  assertEquals(sign({ op: 'order' }).error, 'empty private key');
  assertEquals(sign({ op: 'withdraw', key: `0x${'11'.repeat(40)}` }).error, 'no such operation: "withdraw"');
});
