/**
 * Desktops: up to ten layouts in one workspace, each with its own colours,
 * one on screen at a time. The rest are only their saved layouts, no chart
 * drawn or market streamed, so ten cost what one does; a switch opens the
 * next one's charts from the history cache, as opening a chart does.
 *
 * Which desktop a tab shows is the tab's own, not the workspace's, so two
 * monitors can show two desktops. Two tabs' copies merge desktop by desktop,
 * the newer of each, so one tab's work on desktop 2 never undoes another's on
 * desktop 3.
 *
 * Stored ("packed"), every desktop holds its layout and colours, and the
 * first's are the top-level ones too. In the page ("unpacked"), the one on
 * screen's live in `root`, `panels` and `theme`, and its entry holds none.
 */
import type { Desktop, LinkColor, WorkspaceDoc } from './model';

/** What each desktop has of its own; the rest of the workspace they share. */
type Own = Pick<WorkspaceDoc, 'root' | 'panels' | 'theme'>;
const own = (d: Own): Own => ({ root: d.root, panels: d.panels, theme: d.theme });
const holds = (d: Desktop): d is Desktop & Own => !!(d.root && d.panels && d.theme);
const bare = (d: Desktop): Desktop => ({ id: d.id, name: d.name, savedAt: d.savedAt });

/** The page's document as stored: the desktop on screen back in its entry. */
export function pack(doc: WorkspaceDoc, active: string): WorkspaceDoc {
  const desktops = doc.desktops.map((d) => (d.id === active ? { ...bare(d), ...own(doc) } : d));
  return { ...doc, desktops, ...own(desktops[0] as Desktop & Own) };
}

/** A stored document opened on `wanted`, or on its first desktop when that is gone. */
export function unpack(doc: WorkspaceDoc, wanted: string | null): { doc: WorkspaceDoc; active: string } {
  const on = doc.desktops.find((d) => d.id === wanted) ?? doc.desktops[0]!;
  return { doc: { ...doc, ...own(holds(on) ? on : doc), desktops: doc.desktops.map((d) => (d === on ? bare(d) : d)) }, active: on.id };
}

/**
 * Two stored copies as one: the shared settings and the list of desktops from
 * whichever changed them last, and each desktop's layout and colours from
 * whichever changed that desktop last.
 */
export function merge(a: WorkspaceDoc, b: WorkspaceDoc): WorkspaceDoc {
  const newer = a.savedAt >= b.savedAt ? a : b;
  const [list, other] = a.desktopsAt >= b.desktopsAt ? [a.desktops, b.desktops] : [b.desktops, a.desktops];
  const desktops = list.map((d) => {
    const o = other.find((x) => x.id === d.id);
    return o && o.savedAt > d.savedAt && holds(o) ? { ...d, savedAt: o.savedAt, ...own(o) } : d;
  });
  return { ...newer, savedAt: Math.max(a.savedAt, b.savedAt), desktopsAt: Math.max(a.desktopsAt, b.desktopsAt), desktops, ...own(desktops[0] as Desktop & Own) };
}

/** JSON with every object's keys in order: the server hands a copy back with its keys sorted. */
const stable = (v: unknown): string =>
  JSON.stringify(v, (_k, x: unknown) => (x && typeof x === 'object' && !Array.isArray(x) ? Object.fromEntries(Object.entries(x).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))) : x));

/** Whether two copies, or two parts of them, hold the same. */
export const sameDoc = (a: unknown, b: unknown): boolean => stable(a) === stable(b);

/** One part of two copies, against the copy both began from: the side that changed it, or the newer when both did. */
function pick<T>(ours: T, theirs: T, base: T | undefined, oursNewer: boolean): T {
  if (base !== undefined) {
    if (sameDoc(ours, base)) return theirs;
    if (sameDoc(theirs, base)) return ours;
  }
  return oursNewer ? ours : theirs;
}

const OWN_KEYS = new Set(['root', 'panels', 'theme', 'desktops', 'savedAt', 'desktopsAt']);

/**
 * Two copies as one, against `base`, the last copy this page and the server
 * agreed on: of each shared setting, the list of desktops, and each desktop's
 * layout, colours and every panel, the side that changed it, or the newer
 * copy when both did. So a symbol one PC adds to a watchlist survives another
 * PC switching a chart's market on the same desktop. With no base, `merge`.
 */
export function merge3(ours: WorkspaceDoc, theirs: WorkspaceDoc, base: WorkspaceDoc | null): WorkspaceDoc {
  if (!base) return merge(ours, theirs);
  const newer = ours.savedAt >= theirs.savedAt;
  const out: Record<string, unknown> = { ...(newer ? ours : theirs) };
  const [o, t, b] = [ours, theirs, base] as unknown as Record<string, unknown>[];
  for (const key of new Set([...Object.keys(o!), ...Object.keys(t!)])) {
    if (!OWN_KEYS.has(key)) out[key] = pick(o![key], t![key], b![key], newer);
  }
  const listOf = (d: WorkspaceDoc) => d.desktops.map((x) => ({ id: x.id, name: x.name }));
  const lo = listOf(ours);
  const useOurs = pick(lo, listOf(theirs), listOf(base), ours.desktopsAt >= theirs.desktopsAt) === lo;
  const desktops = (useOurs ? ours : theirs).desktops.map((d) => {
    const od = ours.desktops.find((x) => x.id === d.id);
    const td = theirs.desktops.find((x) => x.id === d.id);
    if (!od || !holds(od)) return td && holds(td) ? { ...td, name: d.name } : d;
    if (!td || !holds(td)) return { ...od, name: d.name };
    const bd = base.desktops.find((x) => x.id === d.id);
    const bb = bd && holds(bd) ? bd : undefined;
    const dNewer = od.savedAt >= td.savedAt;
    const root = pick(od.root, td.root, bb?.root, dNewer);
    // The panels the chosen layout holds, each from the side that changed it.
    const from = root === od.root ? od : td;
    const panels = Object.fromEntries(
      Object.keys(from.panels).map((id) => [id, pick(od.panels[id] ?? td.panels[id]!, td.panels[id] ?? od.panels[id]!, bb?.panels[id], dNewer)]),
    );
    return { id: d.id, name: d.name, savedAt: Math.max(od.savedAt, td.savedAt), root, panels, theme: pick(od.theme, td.theme, bb?.theme, dNewer) };
  });
  return { ...(out as unknown as WorkspaceDoc), savedAt: Math.max(ours.savedAt, theirs.savedAt), desktopsAt: Math.max(ours.desktopsAt, theirs.desktopsAt), desktops, ...own(desktops[0] as Desktop & Own) };
}

/**
 * Another tab's copy opened here with this tab's markets and timeframes kept,
 * so two tabs can watch two markets while the layout and settings still follow.
 */
export function keepMarkets(next: WorkspaceDoc, ours: WorkspaceDoc): WorkspaceDoc {
  const panels = { ...next.panels };
  for (const [id, p] of Object.entries(panels)) {
    const mine = ours.panels[id];
    if (mine) panels[id] = { ...p, market: mine.market, timeframe: mine.timeframe };
  }
  const links = { ...next.links };
  for (const c of Object.keys(links) as LinkColor[]) if (ours.links[c]) links[c] = { ...links[c], market: ours.links[c].market, timeframe: ours.links[c].timeframe };
  return { ...next, panels, links };
}

/** Whether `a` holds anything `b` has not: so a merged copy still needs saving. */
export function aheadOf(a: WorkspaceDoc, b: WorkspaceDoc): boolean {
  if (a.savedAt > b.savedAt || a.desktopsAt > b.desktopsAt) return true;
  return a.desktops.some((d) => d.savedAt > (b.desktops.find((x) => x.id === d.id)?.savedAt ?? -1));
}

/** In an unpacked draft: the layout on screen into its entry, `to`'s out of its own. */
export function moveTo(draft: WorkspaceDoc, from: string, to: string): boolean {
  const next = draft.desktops.find((d) => d.id === to);
  const now = draft.desktops.find((d) => d.id === from);
  if (!next || !holds(next) || !now || from === to) return false;
  Object.assign(now, own(draft));
  Object.assign(draft, own(next));
  const emptied: Desktop = next;
  delete emptied.root;
  delete emptied.panels;
  delete emptied.theme;
  return true;
}
