/**
 * What a first visit opens, kept apart from the Layouts menu's presets so the
 * page starts without them: two desktops, "Trading" laid out as Trading
 * advanced, then "Main" as Classic.
 */
import { DEFAULT_MARKET } from '../lib/markets';
import { bareChart, defaultWorkspace, newPanel, tabsFor, uid, type ChartPanelState, type LayoutNode, type WorkspaceDoc } from './model';

const split = (dir: 'row' | 'column', sizes: number[], children: LayoutNode[]): LayoutNode => ({ kind: 'split', id: uid('split'), dir, sizes, children });

/**
 * Trading advanced's panels: a five-minute chart beside a fifteen-minute
 * footprint over the positions, the DOM, the order ticket over the tape. All
 * but the footprint on the green link, which it follows by ticker (symbols in
 * step) at its own timeframe.
 */
export function tradingAdvanced(): Pick<WorkspaceDoc, 'root' | 'panels'> {
  const at = { link: 'green' as const, market: DEFAULT_MARKET, timeframe: '5m' };
  const chart: ChartPanelState = { ...bareChart(at), hidden: 'ribbon,ema200', legendShut: false };
  const footprint: ChartPanelState = { ...bareChart({ link: null, market: DEFAULT_MARKET, timeframe: '15m' }), footprint: true };
  const [positions, alerts, dom, trade, tape, watchlist, liquidations] = (['positions', 'alerts', 'dom', 'trade', 'tape', 'watchlist', 'liquidations'] as const).map((type) => newPanel(type, at));
  return {
    root: split('row', [0.57, 0.19, 0.24], [
      split('column', [0.7, 0.3], [split('row', [0.5, 0.5], [tabsFor(chart), tabsFor(footprint)]), tabsFor(positions!, alerts!)]),
      tabsFor(dom!),
      split('column', [0.58, 0.42], [tabsFor(trade!), tabsFor(tape!, watchlist!, liquidations!)]),
    ]),
    panels: Object.fromEntries([chart, footprint, positions!, alerts!, dom!, trade!, tape!, watchlist!, liquidations!].map((p) => [p.id, p])),
  };
}

export function firstWorkspace(): WorkspaceDoc {
  const doc = defaultWorkspace();
  const main = doc.desktops[0]!;
  Object.assign(doc, tradingAdvanced());
  doc.links.green = { market: DEFAULT_MARKET, timeframe: '5m' };
  doc.sync.symbol = true;
  doc.desktops = [{ id: uid('desk'), name: 'Trading', savedAt: 0, root: doc.root, panels: doc.panels, theme: doc.theme }, { ...main, name: 'Main', theme: {} }];
  return doc;
}
