/**
 * Where trading accounts and their keys live: this browser's IndexedDB, read
 * and written only by the trade worker. Nothing here is sent anywhere.
 *
 * Nothing of a key ever leaves this browser: not to tradoor's server, which
 * has no way to take one, nor anywhere else. Each is kept under three layers:
 *
 *   1. its own key: the secret (an API key, a wallet-approved trading key) is
 *      encrypted with an AES-256-GCM key made for it alone;
 *   2. this browser's key: that key is encrypted with an AES-256-GCM key the
 *      browser cannot give out (WebCrypto, `extractable: false`), so the
 *      stored bytes are of no use copied to another machine;
 *   3. the account's key: one random key per tradoor account, kept by the
 *      server and handed only to a browser signed in to it, held in memory
 *      (`extractable: false`) for as long as the page is. Signed out, the
 *      keys cannot be opened at all, devtools or not; the server, holding
 *      this key alone and never the keys, cannot open them either;
 *   4. the passphrase, when one is set: encrypted once more with a key worked
 *      out from it (PBKDF2-SHA-256, 600,000 rounds), held in the worker's
 *      memory only while unlocked and dropped when it locks — by hand, or
 *      after a while with no order.
 *
 * A key is decrypted for one signature and wiped after it, its own key too.
 *
 * Each account is kept for the tradoor account signed in when it was added
 * (`holder`, a one-way name the server gives) and sealed with that account's
 * key: listed and opened only while it is signed in here, with a lock
 * password of its own. Keys kept before holders belonged to no one and are
 * cleared.
 */
import type { AccountRef, VaultState } from './protocol';

const DB = 'tradoor-trade';
const VERSION = 2;
const WRAP = 'wrap';
const ACCOUNTS = 'accounts';
const SECRETS = 'secrets';
const META = 'meta';
const ROUNDS = 600_000;

interface Sealed {
  iv: Uint8Array;
  data: Uint8Array;
}

/**
 * A secret under its own key (`inner`), that key under the outer layers
 * (`key`): v3 the browser's and the passphrase's, v4 the account's between.
 */
interface Layered {
  v: 3 | 4;
  key: Sealed;
  inner: Sealed;
}

const isLayered = (x: Sealed | Layered): x is Layered => (x as Layered).v === 3 || (x as Layered).v === 4;

interface VaultMeta {
  kind: 'device' | 'passphrase';
  salt?: Uint8Array;
  /** "tradoor" sealed with the passphrase's key: whether a passphrase is the right one. */
  check?: Sealed;
  autoLock: number;
}

function open(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(DB, VERSION);
    req.onupgradeneeded = () => {
      const db = req.result;
      for (const name of [WRAP, ACCOUNTS, SECRETS, META]) if (!db.objectStoreNames.contains(name)) db.createObjectStore(name);
      // The first preview kept one account in a store of its own: gone, it held testnet keys only.
      if (db.objectStoreNames.contains('agents')) db.deleteObjectStore('agents');
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

async function tx<T>(store: string, mode: IDBTransactionMode, run: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const db = await open();
  try {
    return await new Promise<T>((resolve, reject) => {
      const req = run(db.transaction(store, mode).objectStore(store));
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error);
    });
  } finally {
    db.close();
  }
}

const bytes = (b: Uint8Array) => b as Uint8Array<ArrayBuffer>;

async function seal(key: CryptoKey, plain: Uint8Array): Promise<Sealed> {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  return { iv, data: new Uint8Array(await crypto.subtle.encrypt({ name: 'AES-GCM', iv }, key, bytes(plain))) };
}

async function unseal(key: CryptoKey, s: Sealed): Promise<Uint8Array> {
  return new Uint8Array(await crypto.subtle.decrypt({ name: 'AES-GCM', iv: bytes(s.iv) }, key, bytes(s.data)));
}

/** This device's key, made the first time. */
async function deviceKey(): Promise<CryptoKey> {
  const have = await tx<CryptoKey | undefined>(WRAP, 'readonly', (s) => s.get('k'));
  if (have) return have;
  const k = await crypto.subtle.generateKey({ name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt']);
  await tx(WRAP, 'readwrite', (s) => s.put(k, 'k'));
  return k;
}

async function passKey(passphrase: string, salt: Uint8Array): Promise<CryptoKey> {
  const base = await crypto.subtle.importKey('raw', new TextEncoder().encode(passphrase.normalize('NFKC')), 'PBKDF2', false, ['deriveKey']);
  return crypto.subtle.deriveKey({ name: 'PBKDF2', hash: 'SHA-256', salt: bytes(salt), iterations: ROUNDS }, base, { name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt']);
}

/** The tradoor account signed in here, as the server names it for keys; null signed out. */
let holder: string | null = null;

/** Each holder's lock settings of their own. */
const metaKey = () => `vault:${holder}`;
const meta = async (): Promise<VaultMeta> => (holder ? await tx<VaultMeta | undefined>(META, 'readonly', (s) => s.get(metaKey())) : undefined) ?? { kind: 'device', autoLock: 0 };
const writeMeta = (m: VaultMeta) => tx(META, 'readwrite', (s) => s.put(m, metaKey()));

/** The passphrase's key while unlocked; null when locked, or with no passphrase. */
let unlocked: CryptoKey | null = null;

/** The signed-in account's key, from the server; null signed out. */
let accountKey: CryptoKey | null = null;

/**
 * Whose keys are open here from now on: the signed-in account's, with its
 * key (wiped here once taken in), or none. Keys kept for no one (from before
 * holders) are cleared on the way.
 */
export async function setHolder(next: { holder: string; key: Uint8Array } | null): Promise<void> {
  if (next?.holder !== holder) unlocked = null;
  holder = null;
  accountKey = null;
  if (next) {
    try {
      if (next.key.length !== 32) throw new Error('an account key is 32 bytes');
      accountKey = await crypto.subtle.importKey('raw', bytes(next.key), 'AES-GCM', false, ['encrypt', 'decrypt']);
      holder = next.holder;
    } finally {
      next.key.fill(0);
    }
  }
  const unheld = (await stored()).filter((a) => !a.holder);
  for (const a of unheld) await drop(a.id);
  if (unheld.length) await tx(META, 'readwrite', (s) => s.delete('vault'));
}

export const signedIn = (): boolean => holder !== null;

export async function vaultState(): Promise<VaultState> {
  const m = await meta();
  return { kind: m.kind, locked: m.kind === 'passphrase' && !unlocked, autoLock: m.autoLock };
}

/**
 * Every account's key sealed anew (`each`), then written with the vault's new
 * settings in one transaction: a failure part way leaves them all as they were.
 */
async function reseal(each: (plain: Uint8Array) => Promise<Layered>, next: VaultMeta) {
  const fresh = new Map<string, Layered>();
  for (const a of await listAccounts()) {
    const plain = await readSecret(a.id);
    if (!plain) continue;
    try {
      fresh.set(a.id, await each(plain));
    } finally {
      plain.fill(0);
    }
  }
  const db = await open();
  try {
    await new Promise<void>((resolve, reject) => {
      const t = db.transaction([SECRETS, META], 'readwrite');
      for (const [id, sealed] of fresh) t.objectStore(SECRETS).put(sealed, id);
      t.objectStore(META).put(next, metaKey());
      t.oncomplete = () => resolve();
      t.onerror = () => reject(t.error);
      t.onabort = () => reject(t.error);
    });
  } finally {
    db.close();
  }
}

export async function unlock(passphrase: string): Promise<string | null> {
  const m = await meta();
  if (m.kind !== 'passphrase' || !m.salt || !m.check) return null;
  const k = await passKey(passphrase, m.salt);
  try {
    await unseal(k, m.check);
  } catch {
    return 'Wrong lock password';
  }
  unlocked = k;
  return null;
}

export function lock(): void {
  unlocked = null;
}

/** The outer layers, as the vault has them: the browser's key, the account's over it, and the passphrase's on top when set. */
async function outer(m: VaultMeta, pass: CryptoKey | null): Promise<(raw: Uint8Array) => Promise<Sealed>> {
  const device = await deviceKey();
  const account = accountKey;
  if (!account) throw new Error('signed out');
  const sealed = async (raw: Uint8Array) => seal(account, encode(await seal(device, raw)));
  if (m.kind !== 'passphrase') return sealed;
  if (!pass) throw new Error('locked');
  return async (raw) => seal(pass, encode(await sealed(raw)));
}

/** A secret in three layers (two with no passphrase): a key of its own, made here and wiped once used. */
async function layer(secret: Uint8Array, wrap: (raw: Uint8Array) => Promise<Sealed>): Promise<Layered> {
  const raw = crypto.getRandomValues(new Uint8Array(32));
  try {
    const own = await crypto.subtle.importKey('raw', bytes(raw), 'AES-GCM', false, ['encrypt']);
    return { v: 4, key: await wrap(raw), inner: await seal(own, secret) };
  } finally {
    raw.fill(0);
  }
}

/** A passphrase put on the keys, or changed: every key sealed again with it. */
export async function setPassphrase(passphrase: string, autoLock: number): Promise<string | null> {
  if (!holder) return SIGN_IN;
  if (passphrase.length < 8) return 'A lock password of 8 characters at least';
  const m = await meta();
  if (m.kind === 'passphrase' && !unlocked) return 'Unlock first';
  const salt = crypto.getRandomValues(new Uint8Array(16));
  const k = await passKey(passphrase, salt);
  const next: VaultMeta = { kind: 'passphrase', salt, check: await seal(k, new TextEncoder().encode('tradoor')), autoLock };
  // Decrypted with what they are sealed with now, each sealed again in its layers, the new passphrase outermost.
  const wrap = await outer(next, k);
  await reseal((plain) => layer(plain, wrap), next);
  unlocked = k;
  return null;
}

/** The passphrase taken off: the keys kept by this device alone again. */
export async function clearPassphrase(): Promise<string | null> {
  const m = await meta();
  if (m.kind !== 'passphrase' || !holder) return null;
  if (!unlocked) return 'Unlock first';
  const next: VaultMeta = { kind: 'device', autoLock: 0 };
  const wrap = await outer(next, null);
  await reseal((plain) => layer(plain, wrap), next);
  unlocked = null;
  return null;
}

export async function setAutoLock(minutes: number): Promise<void> {
  if (!holder) return;
  await writeMeta({ ...(await meta()), autoLock: Math.max(0, Math.round(minutes)) });
}

/** Two sealed parts as one: iv, then the data. */
const encode = (s: Sealed) => {
  const out = new Uint8Array(12 + s.data.length);
  out.set(s.iv);
  out.set(s.data, 12);
  return out;
};
const decode = (b: Uint8Array): Sealed => ({ iv: b.slice(0, 12), data: b.slice(12) });

const SIGN_IN = 'Sign in to keep a trading account';

/** Every account in this browser, whoever's. */
const stored = async (): Promise<AccountRef[]> => (await tx<AccountRef[]>(ACCOUNTS, 'readonly', (s) => s.getAll())) ?? [];

/** Whether the account is the signed-in holder's. */
const mine = async (id: string): Promise<boolean> => !!holder && (await tx<AccountRef | undefined>(ACCOUNTS, 'readonly', (s) => s.get(id)))?.holder === holder;

async function drop(id: string): Promise<void> {
  await tx(SECRETS, 'readwrite', (s) => s.delete(id));
  await tx(ACCOUNTS, 'readwrite', (s) => s.delete(id));
}

/** The signed-in holder's accounts; none signed out. */
export const listAccounts = async (): Promise<AccountRef[]> => (holder ? (await stored()).filter((a) => a.holder === holder) : []).sort((a, b) => a.created - b.created);

export async function saveAccount(ref: AccountRef, secret?: Uint8Array): Promise<string | null> {
  if (!holder) return SIGN_IN;
  const there = await tx<AccountRef | undefined>(ACCOUNTS, 'readonly', (s) => s.get(ref.id));
  if (there && there.holder !== holder) return 'That account is kept for another sign-in';
  ref = { ...ref, holder };
  if (secret) {
    const m = await meta();
    if (m.kind === 'passphrase' && !unlocked) return 'Unlock the keys first';
    const sealed = await layer(secret, await outer(m, unlocked));
    await tx(SECRETS, 'readwrite', (s) => s.put(sealed, ref.id));
  }
  await tx(ACCOUNTS, 'readwrite', (s) => s.put(ref, ref.id));
  return null;
}

export async function deleteAccount(id: string): Promise<void> {
  if (await mine(id)) await drop(id);
}

/** Every account and key of the signed-in holder, gone, and their lock password. Others' stay; so does the device's own key. */
export async function deleteAll(): Promise<void> {
  if (!holder) return;
  for (const a of await listAccounts()) await drop(a.id);
  await tx(META, 'readwrite', (s) => s.delete(metaKey()));
  unlocked = null;
}

/**
 * An account's key, for one use: the caller wipes it (`fill(0)`) when done.
 * Null when it has none; throws when the keys are locked.
 */
export async function readSecret(id: string): Promise<Uint8Array | null> {
  if (!(await mine(id))) return null;
  const sealed = await tx<Sealed | Layered | null | undefined>(SECRETS, 'readonly', (s) => s.get(id));
  if (!sealed) return null;
  const m = await meta();
  if (m.kind === 'passphrase' && !unlocked) throw new Error('locked');
  const account = accountKey;
  if (!account) return null;
  // The outer layers off: the passphrase's when set, the account's (v4), then the browser's.
  const peel = async (s: Sealed, withAccount: boolean) => {
    const device = await deviceKey();
    const keysOff = [...(m.kind === 'passphrase' ? [unlocked!] : []), ...(withAccount ? [account] : [])];
    let cur = s;
    const wipe: Uint8Array[] = [];
    try {
      for (const k of keysOff) {
        const mid = await unseal(k, cur);
        wipe.push(mid);
        cur = decode(mid);
      }
      return await unseal(device, cur);
    } finally {
      for (const w of wipe) w.fill(0);
    }
  };
  const own = async (sealedKey: Sealed, withAccount: boolean) => {
    const raw = await peel(sealedKey, withAccount);
    try {
      return await crypto.subtle.importKey('raw', bytes(raw), 'AES-GCM', false, ['decrypt']);
    } finally {
      raw.fill(0);
    }
  };
  if (isLayered(sealed) && sealed.v === 4) return unseal(await own(sealed.key, true), sealed.inner);
  // Kept before the account's key: read as it was, and sealed with it from now on.
  const plain = isLayered(sealed) ? await unseal(await own(sealed.key, false), sealed.inner) : await peel(sealed, false);
  const again = await layer(plain, await outer(m, unlocked));
  await tx(SECRETS, 'readwrite', (s) => s.put(again, id));
  return plain;
}
