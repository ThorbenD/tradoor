/// <reference lib="deno.ns" />
/**
 * The formula module reads its bars as seven columns, the buyers last
 * (crates/frost-script-wasm `fx_run`): what formula.ts writes. Run here on the
 * module as built, as `delta()` and `cvd()` read the seventh; and another
 * market's bars after them, six columns each, as engine/others gives them.
 */
import { assertEquals } from 'jsr:@std/assert@1';
import { framesOf, insideOf, labelOf, othersOf } from './formula-meta.ts';

interface Exports {
  memory: WebAssembly.Memory;
  fx_alloc(len: number): number;
  fx_free(ptr: number, len: number): void;
  fx_run(src: number, srcLen: number, inputs: number, inputsLen: number, bars: number, n: number, decimals: number, names: number, namesLen: number, others: number): number;
  fx_run_frames(src: number, srcLen: number, inputs: number, inputsLen: number, bars: number, n: number, decimals: number, names: number, namesLen: number, others: number, chart: number, chartLen: number, now: number, forming: number, spec: number, specLen: number, data: number, dataLen: number): number;
  fx_run_session(key: number, src: number, srcLen: number, inputs: number, inputsLen: number, bars: number, n: number, decimals: number, names: number, namesLen: number, others: number, chart: number, chartLen: number, now: number, forming: number, spec: number, specLen: number, data: number, dataLen: number): number;
  fx_text_ptr(): number;
  fx_text_len(): number;
  fx_values_ptr(): number;
  fx_values_len(): number;
}

const { instance } = await WebAssembly.instantiate(await Deno.readFile(new URL('../wasm/frost-script/frost-script.wasm', import.meta.url)), {});
const x = instance.exports as unknown as Exports;

function run(src: string, columns: number[][], names = '', others: number[][] = []): { ok: boolean; text: string; values: number[] } {
  const n = columns[0]!.length;
  const bytes = new TextEncoder().encode(src);
  const named = new TextEncoder().encode(names);
  const sp = x.fx_alloc(bytes.length);
  const bp = x.fx_alloc(n * columns.length * 8);
  const np = x.fx_alloc(named.length);
  const op = x.fx_alloc(n * others.length * 8);
  new Uint8Array(x.memory.buffer, sp, bytes.length).set(bytes);
  new Float64Array(x.memory.buffer, bp, n * columns.length).set(columns.flat());
  new Uint8Array(x.memory.buffer, np, named.length).set(named);
  new Float64Array(x.memory.buffer, op, n * others.length).set(others.flat());
  const ok = x.fx_run(sp, bytes.length, 0, 0, bp, n, 2, np, named.length, op) === 1;
  const text = new TextDecoder().decode(new Uint8Array(x.memory.buffer, x.fx_text_ptr(), x.fx_text_len()));
  const values = [...new Float64Array(x.memory.buffer, x.fx_values_ptr(), x.fx_values_len())];
  x.fx_free(sp, bytes.length);
  x.fx_free(bp, n * columns.length * 8);
  x.fx_free(np, named.length);
  x.fx_free(op, n * others.length * 8);
  return { ok, text, values };
}

Deno.test('a script reads the buyers from the seventh column, and estimates where it says -1', () => {
  const time = [0, 1, 2, 3].map((i) => 1_700_000_000_000 + i * 3_600_000);
  const bars = [time, [100, 100, 100, 100], [110, 110, 110, 110], [90, 90, 90, 90], [100, 100, 100, 110], [10, 10, 10, 10], [7, 2, 8, -1]];
  const out = run('pane own\nplot(cvd(), "CVD")\nplot(delta(), "Delta")', bars);
  assertEquals(out.ok, true, out.text);
  // The last bar's buyers are not known: it closed at the top of its range, all bought.
  assertEquals(out.values.slice(0, 8), [4, -2, 4, 14, 4, -6, 6, 10]);
});

Deno.test('another market is asked for by name, then read from six columns after the bars', () => {
  const time = [0, 1, 2, 3].map((i) => 1_700_000_000_000 + i * 3_600_000);
  const bars = [time, [100, 100, 100, 100], [110, 110, 110, 110], [90, 90, 90, 90], [100, 100, 100, 100], [10, 10, 10, 10], [-1, -1, -1, -1]];
  const src = 'pane own\nplot(cvd("bybit-perp"), "C")\nplot(close("okx-spot:ETH"), "P")';
  const first = run(src, bars);
  const [wanted, read] = [new Set<string>(), new Set<string>()];
  othersOf(first.text, wanted, read);
  assertEquals([[...wanted], [...read]], [['bybit-perp', 'okx-spot:ETH'], []]);

  const nan = Number.NaN;
  // Bybit's bars, NaN where it had none; OKX's ETH not listed, all NaN.
  const bybit = [[50, 50, 50, nan], [60, 60, 60, nan], [40, 40, 40, nan], [50, 55, 45, nan], [2, 4, 6, nan], [2, -1, 1, nan]];
  const okx = Array.from({ length: 6 }, () => [nan, nan, nan, nan]);
  const second = run(src, bars, 'bybit-perp\nokx-spot:ETH', [...bybit, ...okx]);
  assertEquals(second.ok, true, second.text);
  wanted.clear();
  othersOf(second.text, wanted, read);
  assertEquals([[...wanted], [...read]], [[], ['bybit-perp', 'okx-spot:ETH']]);
  assertEquals(second.values.slice(0, 4), [2, 4, 0, 0]);
  assertEquals(second.values.slice(4, 8).every(Number.isNaN), true);
});

Deno.test('a script that names itself is named so in the legend, its author kept', () => {
  const src = 'input kind = "Perp" from "Perp", "Spot" "Markets"\ntitle("CVD · " + kind)\nplot(close, "C")';
  const time = [0, 1].map((i) => 1_700_000_000_000 + i * 3_600_000);
  const out = run(src, [time, [1, 1], [2, 2], [0, 0], [1, 1], [5, 5], [-1, -1]]);
  assertEquals(labelOf(out.text, 'Mine 14 · @tradoor'), 'CVD · Perp · @tradoor');
  assertEquals(labelOf('pane\t0\n', 'Mine 14'), 'Mine 14', 'one with no title keeps its name and settings');
});

/** `fx_run_frames`: the chart's timeframe, the moment, and each series' seven columns after a line naming it. */
function runWithFrames(src: string, columns: number[][], chart: string, series: { timeframe: string; columns: number[][] }[]): { ok: boolean; text: string; values: number[] } {
  const n = columns[0]!.length;
  const spec = series.map((s) => `${s.timeframe}\t${s.columns[0]!.length}`).join('\n');
  const data = series.flatMap((s) => s.columns.flat());
  const [bytes, named, lines] = [src, chart, spec].map((t) => new TextEncoder().encode(t)) as [Uint8Array, Uint8Array, Uint8Array];
  const sizes = [bytes.length, n * columns.length * 8, named.length, lines.length, data.length * 8];
  const [sp, bp, cp, lp, dp] = sizes.map((s) => x.fx_alloc(s)) as [number, number, number, number, number];
  new Uint8Array(x.memory.buffer, sp, bytes.length).set(bytes);
  new Float64Array(x.memory.buffer, bp, n * columns.length).set(columns.flat());
  new Uint8Array(x.memory.buffer, cp, named.length).set(named);
  new Uint8Array(x.memory.buffer, lp, lines.length).set(lines);
  new Float64Array(x.memory.buffer, dp, data.length).set(data);
  const ok = x.fx_run_frames(sp, bytes.length, 0, 0, bp, n, 2, 0, 0, 0, cp, named.length, Number.POSITIVE_INFINITY, 0, lp, lines.length, dp, data.length) === 1;
  const text = new TextDecoder().decode(new Uint8Array(x.memory.buffer, x.fx_text_ptr(), x.fx_text_len()));
  const values = [...new Float64Array(x.memory.buffer, x.fx_values_ptr(), x.fx_values_len())];
  [sp, bp, cp, lp, dp].forEach((p, k) => x.fx_free(p, sizes[k]!));
  return { ok, text, values };
}

Deno.test('a timeframe is asked for by name, then read from its own columns', () => {
  const monday = 1_767_571_200_000;
  const bars = (every: number, n: number) => {
    const place = Array.from({ length: n }, (_, i) => i);
    return [place.map((i) => monday + i * every), place, place, place, place, place.map(() => 10), place.map(() => -1)];
  };
  const src = 'fn f() {\n return close\n}\nplot(timeframe("4h", f()), "C")';
  const first = run(src, bars(3_600_000, 12));
  const [frames, late] = [new Set<string>(), new Set<string>()];
  framesOf(first.text, frames, late);
  assertEquals([[...frames], [...late], first.values.every(Number.isNaN)], [['4h'], [], true]);

  const second = runWithFrames(src, bars(3_600_000, 12), '1h', [{ timeframe: '4h', columns: bars(14_400_000, 3) }]);
  assertEquals(second.ok, true, second.text);
  const nan = Number.NaN;
  assertEquals(second.values, [nan, nan, nan, 0, 0, 0, 0, 1, 1, 1, 1, 2]);

  framesOf(runWithFrames(src, bars(3_600_000, 12), '1h', [{ timeframe: '4h', columns: bars(14_400_000, 2) }]).text, frames, late);
  assertEquals([...late], ['4h']);
});

/** One run through `fx_run_frames`, or through `fx_run_session` under `key`. */
function runKeyed(key: number | null, src: string, columns: number[][], series: { timeframe: string; columns: number[][] }[], now: number): { ok: boolean; text: string; values: number[] } {
  const n = columns[0]!.length;
  const spec = series.map((s) => `${s.timeframe}\t${s.columns[0]!.length}`).join('\n');
  const data = series.flatMap((s) => s.columns.flat());
  const [bytes, named, lines] = [src, '1h', spec].map((t) => new TextEncoder().encode(t)) as [Uint8Array, Uint8Array, Uint8Array];
  const sizes = [bytes.length, n * columns.length * 8, named.length, lines.length, data.length * 8];
  const [sp, bp, cp, lp, dp] = sizes.map((s) => x.fx_alloc(s)) as [number, number, number, number, number];
  new Uint8Array(x.memory.buffer, sp, bytes.length).set(bytes);
  new Float64Array(x.memory.buffer, bp, n * columns.length).set(columns.flat());
  new Uint8Array(x.memory.buffer, cp, named.length).set(named);
  new Uint8Array(x.memory.buffer, lp, lines.length).set(lines);
  new Float64Array(x.memory.buffer, dp, data.length).set(data);
  const args = [sp, bytes.length, 0, 0, bp, n, 2, 0, 0, 0, cp, named.length, now, 1, lp, lines.length, dp, data.length] as const;
  const ok = (key === null ? x.fx_run_frames(...args) : x.fx_run_session(key, ...args)) === 1;
  const text = new TextDecoder().decode(new Uint8Array(x.memory.buffer, x.fx_text_ptr(), x.fx_text_len()));
  const values = [...new Float64Array(x.memory.buffer, x.fx_values_ptr(), x.fx_values_len())];
  [sp, bp, cp, lp, dp].forEach((p, k) => x.fx_free(p, sizes[k]!));
  return { ok, text, values };
}

Deno.test('a session answers a tick as a fresh run does, two charts kept apart', () => {
  const monday = 1_767_571_200_000;
  const bars = (every: number, n: number, up: number) => {
    const close = Array.from({ length: n }, (_, i) => up + 100 + (i % 9));
    return [close.map((_, i) => monday + i * every), close, close.map((c) => c + 1), close.map((c) => c - 1), [...close], close.map(() => 10), close.map(() => -1)];
  };
  const src = 'state n = 0\nn = n + 1\nfn f() {\n return ema(close, 3)\n}\nplot(timeframe("4h", f(), forming = true), "F")\nplot(ema(close, 5) + n, "E")\nif islast {\n label(bar, close, str(close))\n}';
  const charts = [{ chart: bars(3_600_000, 40, 0), four: bars(14_400_000, 10, 0) }, { chart: bars(3_600_000, 40, 500), four: bars(14_400_000, 10, 500) }];
  const now = monday + 39.5 * 3_600_000;
  for (let k = 0; k < 10; k += 1) {
    const which = k % 2;
    const c = charts[which]!;
    c.chart[4]![39]! += 0.5;
    c.four[4]![9]! += 0.25;
    const series = [{ timeframe: '4h', columns: c.four }];
    const kept = runKeyed(7 + which, src, c.chart, series, now);
    const fresh = runKeyed(null, src, c.chart, series, now);
    assertEquals([kept.ok, kept.text, kept.values], [true, fresh.text, fresh.values], `tick ${k}`);
  }
});

Deno.test('a described setting carries its tab, section and hint', () => {
  const src = new TextEncoder().encode('tab("A")\nsection("S")\ninput x = 1 "X" hint "why"\nplot(close, "C")');
  const sp = x.fx_alloc(src.length);
  new Uint8Array(x.memory.buffer, sp, src.length).set(src);
  assertEquals((x as unknown as { fx_describe(s: number, l: number): number }).fx_describe(sp, src.length), 1);
  const row = new TextDecoder().decode(new Uint8Array(x.memory.buffer, x.fx_text_ptr(), x.fx_text_len())).split('\n').find((r) => r.startsWith('input\t'))!;
  x.fx_free(sp, src.length);
  assertEquals(row.split('\t').slice(9), ['A', 'S', 'why']);
});

Deno.test('a script looking inside a bar asks for it, then reads the series named intra', () => {
  const hour = 3_600_000;
  const times = [0, hour, 2 * hour];
  const chart = [times, [1, 1, 1], [3, 3, 3], [1, 1, 1], [2, 2, 2], [9, 9, 9], [-1, -1, -1]];
  const src = `plot(intrapoc(${hour}), "p")`;
  const asked = runWithFrames(src, chart, '1h', []);
  const times_ = new Set<number>();
  insideOf(asked.text, times_);
  assertEquals([...times_], [hour]);
  // Two minutes of it: the second traded far more, at 2.5.
  const minutes = [[hour, hour + 60_000], [1, 2.5], [2, 2.5], [1, 2.5], [2, 2.5], [1, 50], [-1, -1]];
  const given = runWithFrames(src, chart, '1h', [{ timeframe: 'intra', columns: minutes }]);
  assertEquals(Math.abs(given.values.at(-1)! - 2.5) < 0.01, true, String(given.values));
});
