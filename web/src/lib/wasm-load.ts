/**
 * A wasm module of ours with no imports, its exports typed as `T`: compiled as
 * it downloads, or, where the server's type stops that, from the whole bytes.
 * Imports nothing, so each worker takes it alone.
 */
export const loadWasm = <T>(url: string): Promise<T> =>
  WebAssembly.instantiateStreaming(fetch(url), {})
    .catch(async () => WebAssembly.instantiate(await (await fetch(url)).arrayBuffer(), {}))
    .then((m) => m.instance.exports as unknown as T);
