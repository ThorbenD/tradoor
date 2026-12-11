/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import { paramUi, studyId, studyPlots } from './study-schema.ts';

Deno.test('the visible range profile has its look, colours and names', () => {
  assertEquals(['look', 'tones', 'names'].map((p) => paramUi('vpvr', { name: p } as Parameters<typeof paramUi>[1]).options), [['Separate bars', 'Filled'], ['One', 'Buys and sells'], ['Off', 'On']]);
  const keys = (id: string) => studyPlots(id, []).map((p) => p.key);
  assertEquals(keys('vpvr:24:70:30:0'), ['value', 'profile', 'poc', 'va']);
  assertEquals(keys('vpvr:24:70:30:0:0:1'), ['up', 'down', 'poc', 'va']);
});

Deno.test('a saved visible range profile keeps its name, new inputs written only when changed', () => {
  const def = { kind: 'vpvr', params: [800, 70, 30, 0, 0, 0, 1].map((d, i) => ({ name: String(i), default: d, min: 0, max: 1000 })) };
  assertEquals(studyId(def as never, [24, 70, 30, 0, 0, 0, 1]), 'vpvr:24:70:30:0');
  assertEquals(studyId(def as never, [24, 70, 30, 0, 1, 0, 1]), 'vpvr:24:70:30:0:1');
});
