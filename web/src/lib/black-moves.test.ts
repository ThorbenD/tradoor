import { assertEquals, assertStrictEquals } from 'jsr:@std/assert';
import { fromOldBlack } from './black-moves.ts';
import { THEMES, themeOf, withTheme } from './themes.ts';

const night = THEMES.find((t) => t.id === 'cobalt-night')!;
/** Bybit as it was stored, on pure black. */
const oldBybit = {
  background: '#000000', border: '#1E1E1E', text: '#9E9E9E', crosshair: '#6B6B6B', labelBackground: '#1E1E1E',
  bull: '#06C167', bear: '#F63649', ribbonFast: '#06C167', ribbonSlow: '#F63649', ema200: '#8A63D2',
  tpo: '#C78500', tpoOutside: '#3A3A3A', tpoPoc: '#EFEFEF', drawing: '#F7A600', drawingSelected: '#FFCB66',
  study0: '#E4AF27', study1: '#E05BB0', study2: '#8A63D2', study3: '#43AFC4', study4: '#E5534B', study5: '#7BC96F',
  grid: '1', gridColor: '#1E1E1E',
  'ui.primary': '#F7A600', 'ui.bg': '#000000', 'ui.surface': '#0B0B0D', 'ui.border': '#1E1E1E', 'ui.text': '#EAEAEA', 'ui.bull': '#06C167', 'ui.bear': '#F63649',
};

Deno.test('a workspace stored on Cobalt Night opens on Cobalt Dusk, its own switches kept', () => {
  const moved = fromOldBlack({ ...night.colors, candleBorder: '1', fontPx: '13' });
  assertEquals(themeOf({ ...moved, candleBorder: '0' }), 'cobalt-dusk');
  assertEquals([moved.candleBorder, moved.fontPx], ['1', '13']);
});

Deno.test('a workspace stored on the old pure-black Bybit opens on Bybit as it is now', () => {
  assertEquals(themeOf(fromOldBlack(oldBybit)), 'bybit');
});

Deno.test('Cobalt Night picked again in Settings stays, and no theme now is on pure black or moved', () => {
  assertEquals(themeOf(fromOldBlack(withTheme({}, night))), 'cobalt-night');
  for (const t of THEMES.filter((t) => t.id !== 'cobalt-night')) {
    const picked = withTheme({}, t);
    assertStrictEquals(fromOldBlack(picked), picked, t.id);
  }
  const own = { background: '#000000', bear: '#123456' };
  assertStrictEquals(fromOldBlack(own), own, 'a black of the user\'s own is left alone');
});
