import { SAMPLE_MS } from '../lib/heatmap.ts';

/** The current wire-format marker. WASM validates the full block. */
export const currentGrid = (bytes: Uint8Array): boolean => bytes[0] === 0 && bytes[1] === 2;

/** Revisit the bucket that could still have been provisional at the last update. */
export function historyRepairFrom(at: number, ms: number, last: number): number | undefined {
  if (at - last > 2 * SAMPLE_MS && last < Math.floor(at / ms) * ms - 1) {
    return Math.floor(last / ms) * ms;
  }
}

export async function inflateStream(body: ReadableStream<Uint8Array<ArrayBuffer>>): Promise<Uint8Array<ArrayBuffer>> {
  const data = await new Response(body.pipeThrough(new DecompressionStream('deflate-raw'))).arrayBuffer();
  return new Uint8Array(data);
}

/** The header belongs to the bytes in this reply. The markets list may have
 * been read before a server update, so it cannot identify the reply's grid. */
export async function readServerHistory(reply: Response | null): Promise<{ step: number; bytes: Uint8Array } | null> {
  const step = Number(reply?.headers.get('x-heat-step'));
  if (!reply?.ok || !reply.body || !Number.isFinite(step) || step <= 0) return null;
  const bytes = await inflateStream(reply.body).catch(() => null);
  return bytes && currentGrid(bytes) ? { step, bytes } : null;
}
