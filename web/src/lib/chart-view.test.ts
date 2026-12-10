/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import { parseView, viewDefaultKey } from './chart-view.ts';

Deno.test('a saved chart view reads back, and anything else is none', () => {
  assertEquals(parseView('6.500,2.00'), [6.5, 2]);
  assertEquals(parseView('12,-340.5'), [12, -340.5], 'scrolled back into history');
  for (const bad of [null, undefined, '', '6', '0,2', '-1,2', 'x,2', '6,y', '6,2,1', '6,Infinity']) assertEquals(parseView(bad), null, String(bad));
});

Deno.test('each chart kind keeps a default of its own, candles where it always was', () => {
  assertEquals(viewDefaultKey('candles'), 'chart.viewDefault');
  assertEquals(viewDefaultKey('tpo'), 'chart.viewDefault.tpo');
  assertEquals(viewDefaultKey('footprint'), 'chart.viewDefault.footprint');
});
