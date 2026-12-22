/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import { VENUES } from './markets.ts';
import { autoVenues, colormap, columnWidth, completeBooks, fillSources, HEAT_DEFAULTS, heatArchive, heatStep, isLight, lutWords, MID, parseHeatBound, ramp, readHeat, ROWS, sample, short, sideStops, writeHeat } from './heatmap.ts';

Deno.test('a source dropping out cannot turn an aggregate sample into a partial sum', () => {
  const book = { synced: true, bids: new Map([[99, 2]]), asks: new Map([[101, 2]]) };
  const own = { state: { book: 'live' }, book };
  const other = { state: { book: 'live' }, book: { ...book } };
  assertEquals(completeBooks([own, other]), [book, other.book]);
  other.book.synced = false;
  assertEquals(completeBooks([own, other]), undefined);
  assertEquals(completeBooks([own]), [book]);
  other.book.synced = true;
  assertEquals(completeBooks([own, other]), [book, other.book]);
});

Deno.test('automatic aggregation selects the chart venue and its listed twin', () => {
  const listed = VENUES.slice(0, 38).map((venue) => ({ venue }));
  assertEquals(autoVenues('binance-perp', listed), new Set(['binance-perp', 'binance-spot']));
  assertEquals(autoVenues('bybit-spot', listed), new Set(['bybit-spot', 'bybit-perp']));
  assertEquals(autoVenues('coinbase-spot', listed), new Set(['coinbase-spot']));
  assertEquals(autoVenues('okx-perp', []), new Set(['okx-perp']));
});

Deno.test('aggregated tapes can only use history recorded under their complete key', () => {
  const market = 'binance-perp:BTCUSDT';
  const aggregate = `wide/${market}+bybit-perp:BTCUSDT`;
  assertEquals(fillSources(market), { server: true, stored: [market] });
  assertEquals(fillSources(`wide/${market}`), { server: true, stored: [`wide/${market}`] });
  assertEquals(fillSources(aggregate), { server: false, stored: [aggregate] });
});

Deno.test('heatmap columns take the largest available width that divides the candle', () => {
  for (const [seconds, width] of [[1, 3], [2, 3], [3, 3], [15, 15], [60, 60], [180, 60], [300, 300], [600, 300], [1800, 900], [3600, 3600], [14400, 3600]] as const) {
    assertEquals(columnWidth(seconds * 1000), width * 1000);
  }
});

Deno.test('rows are a round step near 0.008% of the price, never finer than a tick', () => {
  assertEquals(heatStep(60_000), 5);
  assertEquals(heatStep(3_000), 0.25);
  assertEquals(heatStep(0.5), 0.00005);
  assertEquals(heatStep(60_000, 50), 50);
  assertEquals(heatStep(0), 0);
});

Deno.test('decimal tick prices on a row boundary go in that row', () => {
  const c = sample([{ bids: [[3_000.2, 1]], asks: [[3_000.4, 2]] }], 0.2, 3_000.3);
  assertEquals([c.base, c.sizes[MID], c.sizes[MID + 1], c.bid], [15_001 - MID, 1, 2, 1]);
});

Deno.test('a sample sums both sides into rows around the price', () => {
  const c = sample([{ bids: [[59_990, 1], [59_980, 2], [10_000, 9]], asks: [[60_010, 3], [60_020, 1]] }], 25, 60_000);
  assertEquals(c.base, 2_400 - ROWS / 2);
  assertEquals(c.sizes[2_399 - c.base], 3);
  assertEquals(c.sizes[2_400 - c.base], 4);
  assertEquals([...c.sizes].reduce((a, b) => a + b, 0), 7);
  // The price's row, 60,000 to 60,025, holds asks alone here; 59,990 is the row under it.
  assertEquals([MID, c.bid], [2_400 - c.base, 0]);
  // Bid and ask both in the price's row: how much of it is bids.
  const both = sample([{ bids: [[60_000, 2], [59_990, 1]], asks: [[60_010, 3]] }], 25, 60_005);
  assertEquals([both.sizes[MID], both.bid], [5, 2]);
});

Deno.test('the wider range records distant bid and ask walls using the same number of rows', () => {
  const book = { bids: [[59_995, 1], [51_000, 10]], asks: [[60_005, 1], [70_000, 12]] } satisfies { bids: [number, number][]; asks: [number, number][] };
  const standard = sample([book], heatStep(60_000), 60_000);
  const wideStep = heatStep(60_000, 0, 'wide');
  assertEquals(wideStep, 20);
  const wide = sample([book], wideStep, 60_000);
  assertEquals(standard.sizes.reduce((a, b) => a + b), 2);
  assertEquals(wide.sizes.length, ROWS);
  assertEquals([wide.sizes[51_000 / wideStep - wide.base], wide.sizes[70_000 / wideStep - wide.base]], [10, 12]);
});

Deno.test('a wide Spot archive uses its own depth, and wide Perpetuals can fall back to standard history', () => {
  const spot = 'binance-spot:BTCUSDT';
  const perp = 'binance-perp:BTCUSDT';
  const steps = new Map([[spot, 5], [`wide/${spot}`, 20], [perp, 5]]);
  assertEquals(heatArchive(`wide/${spot}`, steps), { market: `wide/${spot}`, step: 20, target: 20 });
  assertEquals(heatArchive(`wide/${perp}`, steps), { market: perp, step: 5, target: 20 });
  assertEquals(heatArchive(spot, steps), { market: spot, step: 5, target: 5 });
  assertEquals(heatArchive('binance-spot:ETHUSDT', steps), undefined);
});

Deno.test("a side's ramp runs dark to its colour to near white", () => {
  const stops = sideStops('#20c060');
  assertEquals(stops[3], 0x20c060);
  assertEquals(stops[0]! < 0x101010 * 4, true);
  const r = ramp(stops);
  assertEquals(r.length, 256);
  assertEquals(r[255]!.slice(0, 3).every((c) => c > 190), true);
});

Deno.test('aggregated books retain levels outside their shared depth', () => {
  const c = sample([{ bids: [[59_990, 1]], asks: [[60_010, 3]] }, { bids: [[59_995, 2]], asks: [[60_030, 5]] }], 25, 60_000);
  assertEquals([c.sizes[2_399 - c.base], c.sizes[2_400 - c.base], c.sizes[2_401 - c.base]], [3, 3, 5]);
  assertEquals(c.reach, [59_995, 60_010]);
  const shallow = sample([{ bids: [[59_000, 4], [59_990, 1]], asks: [[60_010, 3], [61_000, 6]] }, { bids: [[59_950, 2], [59_990, 1]], asks: [[60_010, 1]] }], 25, 60_000);
  assertEquals(shallow.reach, [59_950, 60_010]);
  assertEquals([shallow.sizes[2_360 - shallow.base], shallow.sizes[2_399 - shallow.base], shallow.sizes[2_400 - shallow.base], shallow.sizes[2_440 - shallow.base]], [4, 2, 4, 6]);
  // One book alone: no reach to mark.
  assertEquals(sample([{ bids: [[59_990, 1]], asks: [[60_010, 3]] }], 25, 60_000).reach, undefined);
});

Deno.test('disjoint books still contribute, with no price interval covered by both', () => {
  const c = sample([{ bids: [[59_990, 1]], asks: [[60_010, 3]] }, { bids: [[60_095, 2]], asks: [[60_110, 5]] }], 25, 60_000);
  assertEquals(c.reach, undefined);
  assertEquals([c.sizes[MID + 3], c.sizes[MID + 4]], [2, 5]);
});

Deno.test('settings read back what was written, and ignore what they do not know', () => {
  const s = { ...HEAT_DEFAULTS, sides: 'apart' as const, colormap: 'ice', min: 120_000, max: 4e6, gamma: 0.6, resolution: 'sd' as const, lensGrid: 5 as const, quote: false, extend: 'bars' as const, extendBars: 25, askColor: '#00ff88', bidColor: 'rgba(255,0,0,0.8)', exchanges: 'bybit-perp,okx-spot' };
  assertEquals(readHeat(writeHeat(s)), s);
  const odd = readHeat('colormap=nope;sides=both;show=x;bogus=1;gamma=99;min=-5;lensGrid=4;usd=0;askColor=url(x);exchanges=bybit-perp,../x,okx-spot');
  assertEquals(odd.sides, 'together');
  assertEquals([odd.colormap, odd.show, odd.gamma, odd.min, odd.lensGrid, odd.quote, odd.askColor, odd.exchanges], ['abyss', 'both', 1, 0, 3, false, '', 'bybit-perp,okx-spot']);
});

Deno.test('old default maps migrate once and other selections survive', () => {
  const old = readHeat('mode=split;spot.colormap=fire;perp.colormap=ice;colormap=ember');
  assertEquals([old.look, old.sources.spot.colormap, old.sources.perp.colormap, old.colormap], [2, 'abyss', 'abyss', 'abyss']);
  assertEquals(readHeat('mode=split;spot.colormap=gold').sources.spot.colormap, 'gold');
  const saved = readHeat('look=2;spot.colormap=fire;perp.colormap=ice;colormap=ember');
  assertEquals([saved.sources.spot.colormap, saved.sources.perp.colormap, saved.colormap], ['fire', 'ice', 'ember']);
  assertEquals(readHeat(writeHeat(saved)), saved);
});

Deno.test('every exchange can be chosen at once', () => {
  const all = Array.from({ length: 30 }, (_, i) => `x${String.fromCharCode(97 + (i % 26))}${i >= 26 ? 'z' : ''}-${i % 2 ? 'spot' : 'perp'}`);
  assertEquals(readHeat(writeHeat({ ...HEAT_DEFAULTS, exchanges: [...all, all[0]].join(',') })).exchanges.split(',').length, 30);
});

Deno.test('Spot and Perpetual scales and visibility survive a workspace reload independently', () => {
  const settings = readHeat(undefined);
  assertEquals(settings.mode, 'split');
  settings.sources.spot = { colormap: 'gold', priceRange: 'wide', min: 60_500, max: 5_400_000, visible: false };
  settings.sources.perp = { colormap: 'ice', priceRange: 'standard', min: 1_400_000, max: 19_500_000, visible: true };
  settings.exchanges = '';
  assertEquals(readHeat(writeHeat(settings)), settings);
  assertEquals(HEAT_DEFAULTS.sources.spot.visible, true);
});

Deno.test('existing heatmaps keep their combined settings and can use automatic venues in split mode', () => {
  const old = readHeat('colormap=gold;min=60;max=500;exchanges=');
  assertEquals([old.mode, old.colormap, old.min, old.max, old.exchanges], ['combined', 'gold', 60, 500, 'auto']);
  const malformed = readHeat('mode=split;spot.colormap=constructor;perp.min=-1;perp.max=Infinity;spot.visible=0');
  assertEquals(malformed.sources, { ...HEAT_DEFAULTS.sources, spot: { ...HEAT_DEFAULTS.sources.spot, visible: false } });
});

Deno.test('a saved Book now view also draws the past heatmap', () => {
  assertEquals(readHeat(undefined).show, 'heat');
  assertEquals(readHeat('mode=split;show=both').show, 'both');
  assertEquals(readHeat('mode=split;show=profile').show, 'both');
  assertEquals(readHeat('mode=split;show=heat').show, 'heat');
});

Deno.test('typed heatmap bounds support raw and compact values with either decimal separator', () => {
  for (const [text, value] of [
    ['650000', 650_000], ['660.0K', 660_000], ['6,2 M', 6_200_000], ['4,1M', 4_100_000], ['1.234K', 1_234], ['1.25b', 1_250_000_000],
    ['650.000', 650_000], ['1,234,567.50', 1_234_567.5], ['1.234.567,50', 1_234_567.5], ['1 234,50', 1_234.5], ['0,125', 0.125],
    ['', 0], ['0', 0], ['-1M', null], ['1.2.3', null], ['1 2', null], ['NaN', null], ['10000000B', null],
  ] as const) assertEquals(parseHeatBound(text), value, text);
});

Deno.test('a light chart takes colours whose faint end all but vanishes', () => {
  const [dark, light] = [colormap('ember'), colormap('ember', true)];
  assertEquals(light[0]![3]! < dark[0]![3]!, true);
  assertEquals(light[255]![3], 255);
  assertEquals([isLight('#ffffff'), isLight('#f0f3fa'), isLight('#0f0f0f'), isLight('#131722'), isLight('nope')], [true, true, false, false, false]);
});

Deno.test('Abyss runs from dark navy with high opacity to white', () => {
  const c = colormap('abyss');
  assertEquals(c.length, 256);
  assertEquals(colormap('nope'), c);
  const luma = ([r, g, b]: number[]) => 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
  assertEquals(luma(c[0]!) < 25 && luma(c[255]!) > 240, true);
  assertEquals([c[0]![3], c[255]![3]], [217, 255]);
  assertEquals(c[255], [255, 255, 255, 255]);
  // ImageData words: red in the lowest byte.
  assertEquals(lutWords('abyss')[255]! & 255, c[255]![0]);
});

Deno.test('sizes are short', () => {
  assertEquals(short(12_345_678), '12M');
  assertEquals(short(1_234_567), '1.2M');
  assertEquals(short(850_000), '850K');
  assertEquals(short(4.21), '4.2');
  assertEquals(short(0.0123), '0.012');
});
