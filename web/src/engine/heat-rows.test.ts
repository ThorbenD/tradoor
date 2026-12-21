/// <reference lib="deno.ns" />
/// <reference lib="dom" />
import { assert, assertEquals } from 'jsr:@std/assert@1';
import { drawHeatStrips, drawPriceRows } from './heat-rows.ts';

Deno.test('vertical area filtering preserves an isolated thin row without spreading it across time', () => {
  const source = {} as OffscreenCanvas;
  for (const height of [0.075, -0.075, 0.875, -0.875]) {
    for (const phase of [0, 0.1, 0.5, 0.9, 0.99]) {
      const weights = new Map<number, number>();
      const context = {
        canvas: { height: 6 },
        globalAlpha: 0,
        drawImage(_: OffscreenCanvas, sx: number, sy: number, sw: number, sh: number, dx: number, y: number, dw: number, dh: number) {
          assertEquals([sx, sy, sw, sh, dx, dw, dh], [3, 5, 2, 1, 10, 20, 1]);
          assertEquals(Number.isInteger(y), true);
          weights.set(y, this.globalAlpha);
        },
      };
      drawPriceRows(context as unknown as OffscreenCanvasRenderingContext2D, source, 3, 5, 2, 1, 10, 2 + phase, 20, height);
      assert(weights.size > 0);
      assert(Math.abs([...weights.values()].reduce((a, b) => a + b) - Math.abs(height)) < 1e-10);
    }
  }
});

Deno.test('adjacent mixed log strips cover shared device pixels once in both directions', () => {
  const picture = {} as OffscreenCanvas;
  const above = 12_000 * Math.log(60_090 / 60_010);
  const below = 12_000 * Math.log(60_010 / 59_930);
  for (const direction of [1, -1]) {
    for (const phase of [0, 0.1, 0.25, 0.5, 0.75, 0.9, 0.99]) {
      const boundary = 20 + phase;
      const ops = new Float64Array([
        0, 0, 2, 16, 0, boundary - direction * above, 20, direction * above,
        0, 16, 2, 16, 0, boundary, 20, direction * below,
      ]);
      const coverage = new Float64Array(40);
      const layer = {
        canvas: { width: 20, height: 40 },
        globalAlpha: 0,
        imageSmoothingEnabled: true,
        globalCompositeOperation: 'source-over',
        clearRect() {},
        drawImage(_: OffscreenCanvas, sx: number, _sy: number, sw: number, sh: number, dx: number, y: number, dw: number, dh: number) {
          assertEquals([sx, sw, sh, dx, dw], [0, 2, 1, 0, 20]);
          assertEquals(this.imageSmoothingEnabled, false);
          assertEquals(this.globalCompositeOperation, 'lighter');
          for (let row = y; row < y + dh; row++) coverage[row]! += this.globalAlpha;
        },
      };
      let composites = 0;
      const target = {
        canvas: { width: 20, height: 40 },
        globalAlpha: 0.5,
        drawImage(source: OffscreenCanvas) {
          assertEquals(source, layer.canvas);
          assertEquals(this.globalAlpha, 0.5);
          composites++;
        },
      };
      drawHeatStrips(target as unknown as OffscreenCanvasRenderingContext2D,
        layer as unknown as OffscreenCanvasRenderingContext2D, picture, picture, ops, 1);
      assertEquals(composites, 1);
      for (let y = 18; y < 24; y++) assert(Math.abs(coverage[y]! - 1) < 1e-10);
    }
  }
});

Deno.test('log strips that magnify at DPR 2 copy directly with nearest-neighbour sampling', () => {
  const picture = {} as OffscreenCanvas;
  const ops = new Float64Array([0, 0, 2, 16, 0, 5, 20, 15.98668, 0, 16, 2, 16, 0, 20.98668, 20, 16.008]);
  let copies = 0;
  const target = {
    canvas: { width: 40, height: 80 },
    imageSmoothingEnabled: true,
    scale() {},
    drawImage(source: OffscreenCanvas) {
      assertEquals(source, picture);
      assertEquals(this.imageSmoothingEnabled, false);
      copies++;
    },
  };
  drawHeatStrips(target as unknown as OffscreenCanvasRenderingContext2D,
    { canvas: {} } as OffscreenCanvasRenderingContext2D, picture, picture, ops, 2);
  assertEquals(copies, 2);
});
