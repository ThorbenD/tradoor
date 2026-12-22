/// <reference lib="deno.ns" />
/// <reference lib="dom" />
import { assertEquals } from 'jsr:@std/assert@1';
import { historyRepairFrom, readServerHistory } from './heat-history.ts';
import { deflate, hourMarket, storedGrid, type HourRecord } from './heat-store.ts';

Deno.test('aggregate hour reads and writes use a new key, leaving single-market hours in place', () => {
  const solo = 'wide/binance-perp:BTCUSDT';
  const combined = solo + '+bybit-perp:BTCUSDT';
  assertEquals(hourMarket(solo), solo);
  assertEquals(hourMarket(combined), 'full/' + combined);
});

Deno.test('resume uses the loaded archive cutoff before the first live sample', () => {
  const minute = 60_000;
  const historyCutoff = 98 * minute - 1;
  const resumed = 100 * minute + 15_000;
  assertEquals(historyRepairFrom(resumed, minute, historyCutoff), 97 * minute);
  assertEquals(historyRepairFrom(resumed, minute, 98 * minute + 15_000), 98 * minute);
  assertEquals(historyRepairFrom(98 * minute + 15_000, minute, historyCutoff), undefined);
});

Deno.test('a failed page lookup and delayed worker lookup cannot relabel a server column', async () => {
  const page = Promise.resolve(new Response(null, { status: 503 }));
  const worker = Promise.withResolvers<number>();
  const fallbackTapeStep = (await page).ok ? 5 : 10;
  const bytes = new Uint8Array([0, 2, 1, 0]);
  const history = () => deflate(bytes).then((body) => readServerHistory(new Response(body, { headers: { 'x-heat-step': '5' } })));
  const importedPrices = worker.promise.then(async (advertised) => {
    const reply = (await history())!;
    // The old worker delivered the reply on the tape's fallback step.
    const imports: number[] = [];
    if (reply.step === fallbackTapeStep) imports.push(18_000 * reply.step);
    if (reply.step === advertised) imports.push(18_000 * reply.step);
    return imports;
  });
  worker.resolve(5);
  assertEquals(await importedPrices, [90_000]);
});

Deno.test('a reply needs a valid price header and the current row format', async () => {
  const current = await deflate(new Uint8Array([0, 2, 1]));
  const legacy = await deflate(new Uint8Array([0, 1, 1]));
  for (const header of [undefined, 'NaN', 'Infinity', '-5', '0']) {
    const headers = header === undefined ? undefined : { 'x-heat-step': header };
    assertEquals(await readServerHistory(new Response(current, { headers })), null);
  }
  assertEquals(await readServerHistory(new Response(legacy, { headers: { 'x-heat-step': '25' } })), null);
});

Deno.test('a complete deflate stream with a truncated history block cannot reset the tape', async () => {
  const { instance } = await WebAssembly.instantiate(
    await Deno.readFile(new URL('../wasm/heatmap/heatmap.wasm', import.meta.url)), {},
  );
  const wasm = instance.exports as {
    memory: WebAssembly.Memory;
    heat_bytes(len: number): number;
    tape_new(ms: number): number;
    tape_put(id: number, time: number, step: number, base: number, mid: number, bid: number): void;
    tape_history_in(id: number, len: number, step: number, replace: number): number;
    tape_step(id: number): number;
    tape_newest(id: number): number;
    tape_oldest(id: number): number;
  };
  const tape = wasm.tape_new(3_000);
  wasm.tape_put(tape, 3_000, 10, 5_488, 60_000, 0);
  const state = () => [wasm.tape_step(tape), wasm.tape_oldest(tape), wasm.tape_newest(tape)];
  const importHistory = async (block: number[], replace: number) => {
    const body = await deflate(new Uint8Array(block));
    const reply = (await readServerHistory(new Response(body, { headers: { 'x-heat-step': '5' } })))!;
    const ptr = wasm.heat_bytes(reply.bytes.length);
    new Uint8Array(wasm.memory.buffer, ptr, reply.bytes.length).set(reply.bytes);
    return wasm.tape_history_in(tape, reply.bytes.length, reply.step, replace);
  };

  assertEquals(await importHistory([0, 2, 1], 1), -1);
  assertEquals(state(), [10, 1, 1]);
  assertEquals(await importHistory([0, 2, 0], 1), 0);
  assertEquals(state(), [10, 1, 1]);
  // One complete column at k=2, with a run of 1,024 zero rows.
  const complete = [0, 2, 1, 2, 0, 128, 8, 0];
  assertEquals(await importHistory([0, 2, 2, ...complete.slice(3)], 1), -1);
  assertEquals(await importHistory([...complete, 0], 1), -1);
  assertEquals(state(), [10, 1, 1]);
  assertEquals(await importHistory(complete, 0), -1);
  assertEquals(state(), [10, 1, 1]);
  assertEquals(await importHistory(complete, 1), 1);
  assertEquals(state(), [5, 2, 2]);
});

Deno.test('offline hours choose the latest compatible grid even with a newer legacy hour', async () => {
  async function hour(h: number, step: number, format: number): Promise<HourRecord> {
    return { market: 'BTCUSDT', h, step, data: await deflate(new Uint8Array([0, format, 1])) };
  }
  const own = [await hour(0, 4, 2), await hour(1, 5, 2), await hour(2, 25, 1)];
  assertEquals(await storedGrid(own), 5);
  assertEquals(await storedGrid([own[2]!]), 0);
});
