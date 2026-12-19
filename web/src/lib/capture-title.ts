/**
 * A chart picture's title, one line over the chart rather than on it: the
 * market, its timeframe and exchange, the bar's prices, when the picture was
 * taken and, when asked, whose it is — a picture passed on says what it is of. Drawn on
 * the page, in its own font and colours, and only then made a PNG. Loaded
 * with the first picture.
 */
import type { CaptureTitle } from './capture';

/** A theme colour as the canvas can take it: the variable worked out on an element. */
function themed(name: string, fallback: string): string {
  const probe = document.createElement('span');
  probe.style.color = `var(${name}, ${fallback})`;
  document.body.append(probe);
  const color = getComputedStyle(probe).color;
  probe.remove();
  return color || fallback;
}

/** The owl, as the live chart shows it; none if it will not load. */
async function owl(): Promise<HTMLImageElement | null> {
  const img = new Image();
  img.src = '/mark.svg';
  return img.decode().then(() => img, () => null);
}

/** The strip's height over the chart, in CSS pixels. */
const STRIP = 26;

export async function titled({ picture, px }: { picture: ImageBitmap; px: number }, title: CaptureTitle): Promise<Blob> {
  const mark = title.mark ? await owl() : null;
  const canvas = document.createElement('canvas');
  const strip = Math.round(STRIP * px);
  canvas.width = picture.width;
  canvas.height = picture.height + strip;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('this browser will not draw the picture');
  ctx.drawImage(picture, 0, strip);
  const wide = picture.width / px;
  picture.close();
  ctx.scale(px, px);
  const family = getComputedStyle(document.body).fontFamily || 'monospace';
  const text = themed('--text', '#dfe6e0');
  // One line over the chart, nothing on it: the market and the bar on the left, when (and by whom) on the right.
  ctx.fillStyle = themed('--surface', '#0d100e');
  ctx.fillRect(0, 0, wide, STRIP);
  ctx.fillStyle = themed('--border', '#232823');
  ctx.fillRect(0, STRIP - 1, wide, 1);
  type Run = { text: string; size: number; bold?: boolean; color: string; alpha?: number };
  const font = (run: Run) => `${run.bold ? 700 : 400} ${run.size}px ${family}`;
  const measure = (runs: Run[]) =>
    runs.reduce((sum, run) => {
      ctx.font = font(run);
      return sum + ctx.measureText(run.text).width;
    }, 0);
  const symbol: Run = { text: title.symbol, size: 12.5, bold: true, color: text };
  const detail: Run = { text: `  ${title.detail}`, size: 11, color: text, alpha: 0.6 };
  const ohlc: Run = { text: `   ${title.ohlc}`, size: 11, color: text, alpha: 0.6 };
  const change: Run = { text: ` ${title.change}`, size: 11, color: themed(title.up ? '--bull' : '--bear', title.up ? '#aafd35' : '#ff4d5f') };
  const name: Run[] = title.by ? [{ text: `@${title.by}`, size: 11, bold: true, color: text, alpha: 0.85 }] : [];
  const time: Run = { text: title.time, size: 11, color: text, alpha: 0.5 };
  const dot: Run = { text: '  ·  ', size: 11, color: text, alpha: 0.42 };
  const bar = title.ohlc ? [ohlc, change] : [];
  const percent = /\(([^)]+)\)/.exec(title.change)?.[1] ?? '';
  const moved = title.ohlc ? [{ ...change, text: `  ${title.change.trim()}` }] : [];
  const tf: Run = { ...detail, text: `  ${title.detail.split(' · ')[0]}` };
  const pct: Run[] = percent ? [{ ...change, text: `  ${percent}` }] : [];
  const [pad, gap] = [10, 16];
  // A narrow chart (a phone's) gives up the bar's prices first, then the time, the exchange, the move in price for its percent; the market and the name stay.
  const choices: [Run[], Run[]][] = [
    [[symbol, detail, ...bar], [...name, ...(name.length ? [dot] : []), time]],
    [[symbol, detail, ...moved], [...name, ...(name.length ? [dot] : []), time]],
    [[symbol, detail, ...moved], name],
    [[symbol, tf, ...moved], name],
    [[symbol, tf, ...pct], name],
    [[symbol, ...pct], name],
  ];
  const needs = ([l, r]: [Run[], Run[]]) => measure(l) + measure(r) + pad * 2 + gap;
  const found = choices.find((c) => needs(c) <= wide);
  // Narrower still, the last of them made smaller until it fits, never under two thirds.
  const last = choices[choices.length - 1]!;
  const k = found ? 1 : Math.max(2 / 3, (wide - pad * 2 - gap) / (needs(last) - pad * 2 - gap));
  const small = (runs: Run[]) => runs.map((r) => ({ ...r, size: r.size * k }));
  const [left, tail] = found ?? [small(last[0]), small(last[1])];
  const draw = (runs: Run[], x: number) => {
    for (const run of runs) {
      ctx.font = font(run);
      ctx.fillStyle = run.color;
      ctx.globalAlpha = run.alpha ?? 1;
      ctx.fillText(run.text, x, STRIP / 2);
      x += ctx.measureText(run.text).width;
    }
  };
  ctx.textBaseline = 'middle';
  draw(left, pad);
  draw(tail, wide - pad - measure(tail));
  // The owl, where the live chart has it (the engine leaves it out of the picture), and the name beside it.
  ctx.globalAlpha = 1;
  if (mark && title.mark) signed(ctx, mark, title.mark.x, title.mark.y + STRIP, family, text);
  return new Promise((resolve, reject) => canvas.toBlob((blob) => (blob ? resolve(blob) : reject(new Error('the picture was not made'))), 'image/png'));
}

/** The name's sizes in a picture, in CSS pixels. */
const [BIG, SMALL] = [11.5, 7.5];

/**
 * The owl in the 34px box the live chart gives it, and TRADOOR TERMINAL to its
 * right as the top bar writes it: the name bold, TERMINAL spread under it to
 * the same width, the two centred on the owl.
 */
function signed(ctx: CanvasRenderingContext2D, owl: HTMLImageElement, x: number, y: number, family: string, color: string): void {
  const [w, h] = [34, 34 * (1820 / 2320)];
  const middle = y + 17;
  ctx.drawImage(owl, x, middle - h / 2, w, h);
  const left = x + w + 6;
  ctx.textBaseline = 'alphabetic';
  ctx.textAlign = 'left';
  ctx.fillStyle = color;
  // TRADOOR, its letters spaced as the bar's are (0.12em), the last one's space not counted.
  // The two lines together stand as tall as the owl's head and wings.
  ctx.font = `700 ${BIG}px ${family}`;
  const big = [...'TRADOOR'];
  const track = BIG * 0.12;
  const widths = big.map((c) => ctx.measureText(c).width);
  const wide = widths.reduce((a, b) => a + b, 0) + track * (big.length - 1);
  const cap = ctx.measureText('T').actualBoundingBoxAscent;
  ctx.font = `600 ${SMALL}px ${family}`;
  const small = [...'TERMINAL'];
  const smallCap = ctx.measureText('T').actualBoundingBoxAscent;
  const gap = 3;
  const top = middle - (cap + gap + smallCap) / 2;
  ctx.font = `700 ${BIG}px ${family}`;
  let at = left;
  big.forEach((c, i) => {
    ctx.fillText(c, at, top + cap);
    at += widths[i]! + track;
  });
  // TERMINAL: first letter at the left edge, last at the right, the rest spread evenly between.
  ctx.font = `600 ${SMALL}px ${family}`;
  ctx.globalAlpha = 0.75;
  const sw = small.map((c) => ctx.measureText(c).width);
  const space = (wide - sw.reduce((a, b) => a + b, 0)) / (small.length - 1);
  at = left;
  small.forEach((c, i) => {
    ctx.fillText(c, at, top + cap + gap + smallCap);
    at += sw[i]! + space;
  });
  ctx.globalAlpha = 1;
}
