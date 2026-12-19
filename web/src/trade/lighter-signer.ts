/**
 * tradoor's Lighter signer (crates/trade, `lighter`), a module of its own with
 * nothing imported: a request of JSON in, the reply of JSON out, as
 * `{op, key, ...}` → `{txType, txInfo, txHash, messageToSign?}`, `{authToken}`,
 * `{privateKey, publicKey}` or `{error}`. The time and fresh random bytes (a
 * signature's nonce, or a new key) are handed in with each call; the request,
 * which carries the key, and the random bytes are wiped as soon as they are read.
 */
export type LighterSign = (req: Record<string, unknown>) => Record<string, any>;

interface Exports {
  memory: WebAssembly.Memory;
  lt_alloc(len: number): number;
  lt_free(ptr: number, len: number): void;
  lt_out(): number;
  lt_call(req: number, len: number, random: number, now: number): number;
}

export async function loadLighterSigner(source: BufferSource | string | URL): Promise<LighterSign> {
  const instance =
    typeof source === 'string' || source instanceof URL
      ? (await WebAssembly.instantiateStreaming(fetch(source), {}).catch(async () => WebAssembly.instantiate(await (await fetch(source)).arrayBuffer(), {}))).instance
      : (await WebAssembly.instantiate(source, {})).instance;
  const x = instance.exports as unknown as Exports;
  const enc = new TextEncoder();
  const dec = new TextDecoder();
  return (req) => {
    const body = enc.encode(JSON.stringify(req));
    const p = x.lt_alloc(body.length);
    const r = x.lt_alloc(80);
    try {
      new Uint8Array(x.memory.buffer, p, body.length).set(body);
      crypto.getRandomValues(new Uint8Array(x.memory.buffer, r, 80));
      const n = x.lt_call(p, body.length, r, Date.now());
      return JSON.parse(dec.decode(new Uint8Array(x.memory.buffer, x.lt_out(), n)));
    } finally {
      body.fill(0);
      x.lt_free(p, body.length);
      x.lt_free(r, 80);
    }
  };
}
