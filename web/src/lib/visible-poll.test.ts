/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import { FakeTime } from 'jsr:@std/testing@1/time';
import { everyVisible } from './visible-poll.ts';

function page() {
  const listeners = new Set<() => void>();
  return {
    hidden: false,
    addEventListener: (_: string, f: () => void) => void listeners.add(f),
    removeEventListener: (_: string, f: () => void) => void listeners.delete(f),
    flip(hidden: boolean) {
      this.hidden = hidden;
      for (const f of listeners) f();
    },
    listening: () => listeners.size,
  };
}

Deno.test('a hidden page is not polled, and is polled again the moment it shows', () => {
  using time = new FakeTime();
  const doc = page();
  let runs = 0;
  const stop = everyVisible(() => runs++, 5_000, doc as unknown as Document);
  time.tick(5_000);
  assertEquals(runs, 1, 'shown: every five seconds');
  doc.flip(true);
  time.tick(60_000);
  assertEquals(runs, 1, 'hidden: nothing asked');
  doc.flip(false);
  assertEquals(runs, 2, 'back on screen: asked at once');
  stop();
  time.tick(60_000);
  assertEquals(runs, 2, 'stopped');
  assertEquals(doc.listening(), 0);
});
