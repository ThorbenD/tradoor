/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import { weightsSent } from './pane-weights.ts';

Deno.test("heights nobody set are marked as the page's own defaults", () => {
  assertEquals(weightsSent('', ['price', 'fx0'], null, []), 'price:~3,fx0:~1');
});

Deno.test('saved heights go as they are, in the saved order, a newer pane after them', () => {
  assertEquals(weightsSent('fx0:2,price:5', ['price', 'fx0', 'vol'], null, []), 'fx0:2,price:5,vol:~1');
});

Deno.test("a maximized or folded pane is the reader's own doing", () => {
  assertEquals(weightsSent('', ['price', 'fx0'], 'fx0', []), 'price:0,fx0:50');
  assertEquals(weightsSent('', ['price', 'fx0'], null, ['fx0']), 'price:~3,fx0:0.1');
});
