/** Resolve coverage in the shared transparent layer. Magnified strips snap
 * their internal boundaries to device pixels for nearest-neighbour sampling.
 * The outer boundaries keep their area weights so adjacent strips share a
 * partial pixel. Time columns always use nearest-neighbour sampling. */
export function drawPriceRows(
  ctx: OffscreenCanvasRenderingContext2D,
  source: OffscreenCanvas,
  sx: number, sy: number, sw: number, sh: number,
  dx: number, dy: number, dw: number, dh: number,
): void {
  const step = dh / sh;
  const nearest = Math.abs(step) >= 1;
  const height = ctx.canvas.height;
  const top = -dy / step;
  const bottom = (height - dy) / step;
  const first = Math.max(0, Math.floor(Math.min(top, bottom)));
  const end = Math.min(sh, Math.ceil(Math.max(top, bottom)));
  const edge = (r: number) => {
    const y = dy + r * step;
    return nearest && r > 0 && r < sh ? Math.round(y) : y;
  };
  let a = edge(first);
  for (let r = first; r < end; r++) {
    const b = edge(r + 1);
    const lo = Math.max(0, Math.min(a, b));
    const hi = Math.min(height, Math.max(a, b));
    for (let y = Math.floor(lo); y < hi; y++) {
      ctx.globalAlpha = Math.min(hi, y + 1) - Math.max(lo, y);
      ctx.drawImage(source, sx, sy + r, sw, 1, dx, y, dw, 1);
    }
    a = b;
  }
}

/** Apply chart opacity once after resolving partial device pixels. Frames
 * that need no price filtering retain the direct nearest-neighbour path. */
export function drawHeatStrips(
  ctx: OffscreenCanvasRenderingContext2D,
  layer: OffscreenCanvasRenderingContext2D,
  picture: OffscreenCanvas,
  live: OffscreenCanvas,
  ops: Float64Array,
  dpr: number,
): void {
  // WASM emits a single strip on a linear scale. On a log scale it starts at
  // the highest price, where the 16-row strip is shortest in either direction.
  const filtered = Math.abs(ops[7]! * dpr) < ops[3]! - 1e-8;
  const buffer = layer.canvas;
  const { width, height } = ctx.canvas;
  if (filtered) {
    if (buffer.width !== width) buffer.width = width;
    if (buffer.height !== height) buffer.height = height;
    layer.clearRect(0, 0, width, height);
    layer.imageSmoothingEnabled = false;
    layer.globalCompositeOperation = 'lighter';
  }
  ctx.imageSmoothingEnabled = false;
  // Every strip on an inverted axis points upwards. Canvas ignores a
  // negative destination height as a flip, so mirror the direct path once.
  const direction = ops[7]! < 0 ? -1 : 1;
  if (!filtered) ctx.scale(1, direction);
  for (let i = 0; i < ops.length; i += 8) {
    const [sx, sy, sw, sh, dx, dy, dw, dh] = ops.subarray(i, i + 8);
    const source = sx! < 0 ? live : picture;
    const x = Math.max(0, sx!);
    if (filtered) drawPriceRows(layer, source, x, sy!, sw!, sh!, dx! * dpr, dy! * dpr, dw! * dpr, dh! * dpr);
    else ctx.drawImage(source, x, sy!, sw!, sh!, dx!, dy! * direction, dw!, dh! * direction);
  }
  if (filtered) ctx.drawImage(buffer, 0, 0, width / dpr, height / dpr);
  else ctx.scale(1, direction);
}
