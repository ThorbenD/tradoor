/**
 * A canvas's size in the screen's own pixels. At 125% or 150% Windows scaling,
 * or in a layout that splits the page into fractional widths, a box measured in
 * CSS pixels and rounded ends up a pixel or so off what the screen shows: the
 * browser then stretches the whole canvas to fit and every line and letter
 * comes out soft. Measured as the device pixels the browser lays it on, the
 * canvas holds exactly those pixels and is drawn 1:1.
 *
 * `width`/`height` are in CSS pixels, chosen so that `width * dpr` is the exact
 * device-pixel count. Also called when the page moves to a screen with another
 * scale or is zoomed, where a CSS size alone never changes. Safari has no
 * device-pixel box: there it is the CSS size, as before.
 */
export interface PixelSize {
  width: number;
  height: number;
  dpr: number;
}

export function watchPixels(el: Element, change: (size: PixelSize) => void): () => void {
  const observer = new ResizeObserver((entries) => {
    const px = entries[0]?.devicePixelContentBoxSize?.[0];
    const css = entries[0]?.contentBoxSize?.[0]?.inlineSize ?? 0;
    // The scale the box is laid on, as its own two sizes have it: `devicePixelRatio` can say another (a phone
    // emulated at 2 that lays the page on 1), and taken as the divisor, the chart was drawn at half its width,
    // every letter and line twice as big.
    const dpr = px && css > 0 && px.inlineSize > 0 ? px.inlineSize / css : devicePixelRatio || 1;
    const r = px ? { width: px.inlineSize / dpr, height: px.blockSize / dpr } : el.getBoundingClientRect();
    change({ width: r.width, height: r.height, dpr });
  });
  try {
    observer.observe(el, { box: 'device-pixel-content-box' });
  } catch {
    observer.observe(el);
  }
  return () => observer.disconnect();
}
