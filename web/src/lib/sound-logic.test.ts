/// <reference lib="deno.ns" />
import { assert, assertEquals } from 'jsr:@std/assert@1';
import { liquidationShape, readSoundPrefs, scaleNote, SOUND_DEFAULTS, SoundGate, sizeReach, tradeShape } from './sound-logic.ts';

Deno.test('stored sound settings read back, anything wrong as the default', () => {
  assertEquals(readSoundPrefs(null), SOUND_DEFAULTS);
  assertEquals(readSoundPrefs('junk'), SOUND_DEFAULTS);
  const p = readSoundPrefs({ alerts: { on: false, sound: 'bell', volume: 0.2 }, trades: { on: true, sound: 'nope', volume: 7, minUsd: -1 }, perSecond: 6 });
  assertEquals(p.alerts, { on: false, sound: 'bell', volume: 0.2 });
  assertEquals(p.trades, { ...SOUND_DEFAULTS.trades, on: true });
  assertEquals(p.liquidations, SOUND_DEFAULTS.liquidations);
  assertEquals(p.perSecond, 6);
  assertEquals(readSoundPrefs({ perSecond: 7 }).perSecond, SOUND_DEFAULTS.perSecond);
  assertEquals(readSoundPrefs({ perSecond: 30 }).perSecond, 30);
});

Deno.test('a size reaches from its minimum to a hundred times it', () => {
  assertEquals(sizeReach(5_000, 10_000), 0);
  assertEquals(sizeReach(10_000, 10_000), 0);
  assertEquals(sizeReach(100_000, 10_000), 0.5);
  assertEquals(sizeReach(1_000_000, 10_000), 1);
  assertEquals(sizeReach(1e12, 10_000), 1);
  assertEquals(sizeReach(NaN, 10_000), 0);
  assertEquals(sizeReach(1_000, 0), 0);
});

Deno.test('bigger liquidations play louder and longer, longs lower than shorts', () => {
  const small = liquidationShape(10_000, 10_000, true);
  const big = liquidationShape(1_000_000, 10_000, true);
  assert(big.gain > small.gain && big.length > small.length);
  assertEquals(big.gain, 1);
  assert(liquidationShape(10_000, 10_000, true).pitch < liquidationShape(10_000, 10_000, false).pitch);
});

Deno.test('buys play higher than sells, and bigger trades louder', () => {
  assert(tradeShape(100_000, 100_000, true).pitch > 1);
  assert(tradeShape(100_000, 100_000, false).pitch < 1);
  assert(tradeShape(5_000_000, 100_000, true).gain > tradeShape(200_000, 100_000, true).gain);
  assert(tradeShape(1e9, 100_000, false).gain <= 1);
});

Deno.test('a burst plays all of it, one after another, biggest first', () => {
  const gate = new SoundGate<string>(10);
  for (const [k, w] of [['a', 1], ['b', 5], ['c', 3], ['d', 4]] as const) gate.offer(k, k, w, 0);
  assert(gate.pending);
  assertEquals(gate.take(60), [{ item: 'b', delay: 0 }, { item: 'd', delay: 100 }, { item: 'c', delay: 200 }, { item: 'a', delay: 300 }]);
  assert(!gate.pending);
  // The next batch queues behind the first.
  gate.offer('e', 'e', 2, 100);
  assertEquals(gate.take(160), [{ item: 'e', delay: 300 }]);
});

Deno.test('a burst past the backlog drops its smallest, a big one still plays', () => {
  const gate = new SoundGate<string>(2, 60, 1_000);
  for (let i = 0; i < 5; i++) gate.offer(`k${i}`, `k${i}`, i + 1, 0);
  assertEquals(gate.take(60).map((s) => s.item), ['k4', 'k3', 'k2']);
  gate.offer('small', 'small', 1, 100);
  assertEquals(gate.take(160), []);
  gate.offer('big', 'big', 9, 200);
  assertEquals(gate.take(260), [{ item: 'big', delay: 0 }]);
});

Deno.test('notes sit on one scale, the lower side an octave under', () => {
  const ratios = [0, 0.25, 0.5, 0.75, 1].flatMap((r) => [scaleNote(r, true), scaleNote(r, false)]);
  for (const x of ratios) assert(x >= 0.5 && x < 2);
  assert(scaleNote(1, true) < scaleNote(0, true));
  assert(scaleNote(0, false) < scaleNote(1, true));
});

Deno.test('a key is heard once, whichever panel offers it', () => {
  const gate = new SoundGate<string>(10);
  assert(gate.offer('btc|1|buy', 'x', 1, 0));
  assert(!gate.offer('btc|1|buy', 'y', 1, 10));
  assertEquals(gate.take(60), [{ item: 'x', delay: 0 }]);
});
