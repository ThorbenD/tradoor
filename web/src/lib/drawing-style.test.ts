import { assertEquals } from 'jsr:@std/assert';
import { engineKind, factoryStyle, lookOf, visibleOn } from './drawing-style.ts';

Deno.test('a look carries colours and widths, not what the drawing does', () => {
  const style = { color: '#ff0000', width: 3, extendLeft: true, extendRight: true, rightArrow: true, pane: 'rsi', fill: '#00ff0033', stats: true };
  assertEquals(lookOf(style), { color: '#ff0000', width: 3, fill: '#00ff0033' });
});

Deno.test('a preset is its kind drawn a set way', () => {
  assertEquals(engineKind('extended'), 'trendline');
  assertEquals(engineKind('rect'), 'rect');
  assertEquals(factoryStyle('extended'), { color: '#2962ff', width: 1.5, extendLeft: true, extendRight: true });
  assertEquals(lookOf({ tool: 'fibchannel', color: '#ff0000' }), { color: '#ff0000' }, 'the tool is not part of the look');
});

Deno.test('a drawing shows on the timeframes its units and ranges keep', async () => {
  const { onlyOn, withRange, everywhere } = await import('./drawing-options.ts');
  const fib = onlyOn({}, '1h');
  assertEquals(['1h', '3h', '15m', '1d'].map((tf) => visibleOn(fib, tf)), [true, false, false, false]);
  const other = onlyOn({}, '3h');
  assertEquals(['1h', '3h', '4h'].map((tf) => visibleOn(other, tf)), [false, true, false]);
  const hours = withRange({}, 'h', 1, 4);
  assertEquals(['1h', '4h', '6h', '5m', '1d'].map((tf) => visibleOn(hours, tf)), [true, true, false, true, true]);
  // A range up to the unit's top has none: 90m still shows.
  assertEquals(visibleOn(withRange({}, 'm', 15, 59), '90m'), true);
  assertEquals(withRange(hours, 'h', 1, 24).tfRange, '', 'the whole unit keeps nothing');
  assertEquals(['1h', '3h', '1d'].every((tf) => visibleOn(everywhere(fib), tf)), true);
});
