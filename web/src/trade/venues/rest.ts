/**
 * What the API-key venues share: the signatures they ask for (WebCrypto,
 * no wasm) and tradoor's relay to their private REST APIs, which refuse
 * browsers. A request is signed here, in the worker, and only carried by the
 * server (`/api/trade/{exchange}`, bins/server/src/trade_relay.rs), which adds
 * tradoor's broker code and never sees a secret.
 */
import type { Env } from './common';

const enc = new TextEncoder();

const hex = (b: ArrayBuffer): string => {
  let s = '';
  for (const x of new Uint8Array(b)) s += x.toString(16).padStart(2, '0');
  return s;
};

const hmac = async (hash: 'SHA-256' | 'SHA-512', secret: string, text: string): Promise<ArrayBuffer> => crypto.subtle.sign('HMAC', await crypto.subtle.importKey('raw', enc.encode(secret), { name: 'HMAC', hash }, false, ['sign']), enc.encode(text));

/** HMAC-SHA256 in base64: Bitget's. */
export async function hmac256b64(secret: string, text: string): Promise<string> {
  let s = '';
  for (const b of new Uint8Array(await hmac('SHA-256', secret, text))) s += String.fromCharCode(b);
  return btoa(s);
}

/** HMAC-SHA512 in hex: Gate's. */
export const hmac512hex = async (secret: string, text: string): Promise<string> => hex(await hmac('SHA-512', secret, text));

/** SHA-512 in hex: Gate signs its body's. */
export const sha512hex = async (text: string): Promise<string> => hex(await crypto.subtle.digest('SHA-512', enc.encode(text)));

/** Query parameters sorted and joined, unencoded, as both exchanges sign them; empty values left out. */
export function queryOf(params: Record<string, string | number | undefined>): string {
  return Object.entries(params)
    .flatMap(([k, v]) => (v === undefined || v === '' ? [] : [[k, String(v)] as [string, string]]))
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
    .map(([k, v]) => `${k}=${v}`)
    .join('&');
}

export interface Carried {
  /** The exchange's own answer, parsed; null when tradoor refused it or it never came. */
  json: any;
  status: number;
  /** tradoor's refusal, or no way to the server, in words. */
  refused: string | null;
}

/** One request to an exchange's private REST API, through tradoor's server. */
export async function carry(env: Env, exchange: string, demo: boolean, req: { method: 'GET' | 'POST' | 'PUT' | 'DELETE'; path: string; query?: string; body?: string; headers?: Record<string, string> }): Promise<Carried> {
  let res: Response;
  try {
    res = await fetch(`/api/trade/${exchange}`, { method: 'POST', headers: { ...env.auth(), 'content-type': 'application/json' }, body: JSON.stringify({ query: '', body: '', headers: {}, ...req, demo }) });
  } catch {
    return { json: null, status: 0, refused: "tradoor's server could not be reached" };
  }
  const json = await res.json().catch(() => null);
  // tradoor's own refusals are `{error}` alone; the exchanges' answers never are.
  if (json && typeof json.error === 'string' && Object.keys(json).length === 1) return { json: null, status: res.status, refused: json.error };
  if (json === null) return { json: null, status: res.status, refused: `${exchange} answered ${res.status}` };
  return { json, status: res.status, refused: null };
}
