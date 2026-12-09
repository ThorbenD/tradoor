/**
 * Hints in the built page for what its first screen needs beyond the entry's
 * own imports, so the browser fetches them alongside it rather than once it
 * has run: the chart engine's worker and its WebAssembly, the other
 * exchanges' streams (the watchlist's indices and index perpetuals), the
 * panels the default layout opens, and the symbol search, which typing a
 * ticker opens and must not wait for. Every deploy renames them, so a returning
 * visitor loads them afresh after each, and the wait is that of the slowest
 * rather than of them in a row.
 *
 * The dialogs and panels opened later (Settings, a drawing's properties, the
 * order book…) are prefetched: fetched at the browser's idle priority, after
 * all of the above, with the chunks they import, so opening one waits on no
 * request. A prefetch costs the page no script.
 */
import type { HtmlTagDescriptor, Plugin, Rollup } from 'vite';

const MODULES = /^assets\/(worker|streams-more|WatchlistPanel|ValuesPanel|LiquidationsPanel|common|SymbolSearch|controls)-[\w-]+\.js$/;
const WASM = /^assets\/tradoor_wasm_bg-[\w-]+\.wasm$/;
const LATER = /^assets\/(Settings|Help|CommandPalette|IndicatorPicker|LayoutPicker|LayoutsMenu|Desktops|TpoSettings|Referrals|DrawingSettings|StudySettings|AlertStyleSettings|ScaleMenu|TimeframeMenu|LayersPanel|DrawingToolbar|EconPanel|AlertsPanel|LiqMapPanel|FlowPanel|SignalsPanel|DomPanel|TapePanel|NoteInput|capture)-[\w-]+\.js$/;

/** A chunk with every chunk and stylesheet it imports, however deep. */
function closure(bundle: Record<string, unknown>, from: string[], out = new Set<string>()): Set<string> {
  for (const f of from) {
    const c = bundle[f] as Rollup.OutputChunk | undefined;
    if (out.has(f) || c?.type !== 'chunk') continue;
    out.add(f);
    for (const css of c.viteMetadata?.importedCss ?? []) out.add(css);
    closure(bundle, c.imports, out);
  }
  return out;
}

export function preload(): Plugin {
  return {
    name: 'tradoor-preload',
    apply: 'build',
    transformIndexHtml: {
      order: 'post',
      handler(_html, ctx): HtmlTagDescriptor[] {
        const files = Object.keys(ctx.bundle ?? {});
        // The app's panels are the app's: the showcase loads only the engine.
        const app = ctx.path === '/index.html';
        const bundle = ctx.bundle ?? {};
        const early = closure(bundle, files.filter((f) => (bundle[f] as Rollup.OutputChunk).isEntry || (app && MODULES.test(f))));
        const later = app ? [...closure(bundle, files.filter((f) => LATER.test(f)))].filter((f) => !early.has(f)) : [];
        return [
          ...files.filter((f) => app && MODULES.test(f)).map((f): HtmlTagDescriptor => ({ tag: 'link', attrs: { rel: 'modulepreload', href: `/${f}` }, injectTo: 'head' })),
          // Fetched by the worker, so only the browser's cache carries it over; a
          // preload the page itself never uses is warned of, a prefetch is not.
          // No `crossorigin`: Cloudflare refuses a prefetch that sends an Origin
          // (503, `cf-speculation-refused: prefetch refused: not eligible`).
          ...files.filter((f) => WASM.test(f)).map((f): HtmlTagDescriptor => ({ tag: 'link', attrs: { rel: 'prefetch', href: `/${f}`, as: 'fetch' }, injectTo: 'head' })),
          ...later.map((f): HtmlTagDescriptor => ({ tag: 'link', attrs: { rel: 'prefetch', href: `/${f}` }, injectTo: 'head' })),
        ];
      },
    },
  };
}
