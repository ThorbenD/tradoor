/// <reference lib="dom" />
import { assert, assertEquals, assertRejects } from 'jsr:@std/assert';
import type { AccountRef } from './protocol.ts';

// ---- IndexedDB, in memory: as much of it as the keystore uses.
type Rows = Map<string, unknown>;
const stores = new Map<string, Rows>();
const done = <T>(value: () => T) => {
  const req = { result: undefined as T, error: null, onsuccess: null as null | (() => void), onerror: null };
  queueMicrotask(() => {
    req.result = value();
    req.onsuccess?.();
  });
  return req;
};
const objectStore = (name: string) => {
  const rows = stores.get(name)!;
  return {
    get: (k: string) => done(() => structuredClone(rows.get(k))),
    getAll: () => done(() => [...rows.values()].map((v) => structuredClone(v))),
    put: (v: unknown, k: string) => done(() => void rows.set(k, v instanceof CryptoKey ? v : structuredClone(v))),
    delete: (k: string) => done(() => void rows.delete(k)),
    clear: () => done(() => rows.clear()),
  };
};
const db = {
  objectStoreNames: { contains: (n: string) => stores.has(n) },
  createObjectStore: (n: string) => stores.set(n, new Map()),
  deleteObjectStore: (n: string) => stores.delete(n),
  transaction: () => {
    const t = { objectStore, oncomplete: null as null | (() => void), onerror: null, onabort: null, error: null };
    setTimeout(() => t.oncomplete?.(), 0);
    return t;
  },
  close() {},
};
(globalThis as { indexedDB?: unknown }).indexedDB = {
  open: () => {
    const req = { result: db, error: null, onupgradeneeded: null as null | (() => void), onsuccess: null as null | (() => void), onerror: null };
    queueMicrotask(() => {
      req.onupgradeneeded?.();
      req.onsuccess?.();
    });
    return req;
  },
};

const keys = await import('./keystore.ts');

const ref = (id: string): AccountRef => ({ id, venue: 'hyperliquid', network: 'testnet', owner: '0x' + '1'.repeat(40), label: id, mode: 'trade', agent: null, validUntil: 0, created: Date.now() });
const accountKey = (n: number) => new Uint8Array(32).fill(n);
const secret = () => new TextEncoder().encode('a trading key');
const text = (b: Uint8Array | null) => (b ? new TextDecoder().decode(b) : null);

Deno.test('a key is listed and opened only while its own account is signed in, with that account\'s key', async () => {
  await keys.setHolder({ holder: 'a'.repeat(32), key: accountKey(1) });
  assertEquals(await keys.saveAccount(ref('one'), secret()), null);
  assertEquals(text(await keys.readSecret('one')), 'a trading key');

  // Signed out: nothing listed, nothing opened, nothing kept.
  await keys.setHolder(null);
  assertEquals(await keys.listAccounts(), []);
  assertEquals(await keys.readSecret('one'), null);
  assert(await keys.saveAccount(ref('two'), secret()));

  // Another account: not its key.
  await keys.setHolder({ holder: 'b'.repeat(32), key: accountKey(2) });
  assertEquals(await keys.listAccounts(), []);
  assertEquals(await keys.readSecret('one'), null);

  // The right name with the wrong key (a key reset on the server): it does not open.
  await keys.setHolder({ holder: 'a'.repeat(32), key: accountKey(9) });
  await assertRejects(() => keys.readSecret('one'));

  await keys.setHolder({ holder: 'a'.repeat(32), key: accountKey(1) });
  assertEquals((await keys.listAccounts()).map((a) => a.id), ['one']);
  assertEquals(text(await keys.readSecret('one')), 'a trading key');
});

Deno.test('the stored key is sealed with the account\'s key, the device key alone opens nothing', async () => {
  const sealed = stores.get('secrets')!.get('one') as { v: number; key: { iv: Uint8Array; data: Uint8Array } };
  assertEquals(sealed.v, 4);
  // What devtools could do signed out: the browser's key on what is stored.
  const device = stores.get('wrap')!.get('k') as CryptoKey;
  await assertRejects(() => crypto.subtle.decrypt({ name: 'AES-GCM', iv: sealed.key.iv as Uint8Array<ArrayBuffer> }, device, sealed.key.data as Uint8Array<ArrayBuffer>));
});

Deno.test('a lock password goes on top and comes off, the account\'s key staying under it', async () => {
  await keys.setHolder({ holder: 'a'.repeat(32), key: accountKey(1) });
  assertEquals(await keys.setPassphrase('a long password', 15), null);
  keys.lock();
  await assertRejects(() => keys.readSecret('one'));
  assertEquals(await keys.unlock('a long password'), null);
  assertEquals(text(await keys.readSecret('one')), 'a trading key');
  // Signed out and in again: locked, the password needed once more.
  await keys.setHolder(null);
  await keys.setHolder({ holder: 'a'.repeat(32), key: accountKey(1) });
  await assertRejects(() => keys.readSecret('one'));
  assertEquals(await keys.unlock('a long password'), null);
  assertEquals(await keys.clearPassphrase(), null);
  assertEquals(text(await keys.readSecret('one')), 'a trading key');
  await keys.setHolder({ holder: 'a'.repeat(32), key: accountKey(9) });
  await assertRejects(() => keys.readSecret('one'));
});

Deno.test('keys kept for no one are cleared, and the account key handed in is wiped', async () => {
  stores.get('accounts')!.set('old', ref('old'));
  stores.get('secrets')!.set('old', { iv: new Uint8Array(12), data: new Uint8Array(4) });
  const k = accountKey(1);
  await keys.setHolder({ holder: 'a'.repeat(32), key: k });
  assert(k.every((b) => b === 0), 'wiped once taken in');
  assert(!stores.get('accounts')!.has('old'));
  assert(!stores.get('secrets')!.has('old'));
});
