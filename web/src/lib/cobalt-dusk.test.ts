import { assertEquals } from 'jsr:@std/assert';
import { COBALT_DUSK, fromCobaltNight } from './cobalt-dusk.ts';
import { THEMES, themeOf, withTheme } from './themes.ts';

const night = THEMES.find((t) => t.id === 'cobalt-night')!;

Deno.test('a workspace stored on Cobalt Night opens on Cobalt Dusk, its own switches kept', () => {
  const stored = { ...night.colors, candleBorder: '1', fontPx: '13' };
  const moved = fromCobaltNight(stored);
  assertEquals(themeOf({ ...moved, candleBorder: '0' }), 'cobalt-dusk');
  assertEquals([moved.candleBorder, moved.fontPx], ['1', '13']);
  assertEquals(moved.background, COBALT_DUSK.background);
});

Deno.test('Cobalt Night picked again in Settings stays, and other themes are left alone', () => {
  const picked = withTheme({}, night);
  assertEquals(themeOf(fromCobaltNight(picked)), 'cobalt-night');
  for (const t of THEMES.filter((t) => t.id !== 'cobalt-night')) assertEquals(fromCobaltNight(withTheme({}, t)), withTheme({}, t), t.id);
  assertEquals(fromCobaltNight({}), {});
});
