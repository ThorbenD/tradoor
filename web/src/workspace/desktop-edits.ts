/** Desktops added, closed and named: the strip's, loaded with it after the page. */
import { MAX_DESKTOPS, newPanel, tabsFor, uid, type LayoutNode, type Panel, type WorkspaceDoc } from './model';

type Layout = { root: LayoutNode; panels: Record<string, Panel> };

/** A desktop to start from: one chart, on the market given. */
export function freshLayout(market?: string): Layout {
  const chart = newPanel('chart', market ? { market } : undefined);
  return { root: tabsFor(chart), panels: { [chart.id]: chart } };
}

/** A new desktop at the end of the list, or null at ten. */
export function addDesktop(draft: WorkspaceDoc, layout: Layout, now: number): string | null {
  if (draft.desktops.length >= MAX_DESKTOPS) return null;
  const id = uid('desk');
  draft.desktops.push({ id, name: '', savedAt: now, ...layout, theme: { ...draft.theme } });
  draft.desktopsAt = now;
  return id;
}

/** A desktop gone, but never the last one, nor the one on screen (switch away first). */
export function removeDesktop(draft: WorkspaceDoc, id: string, active: string, now: number): boolean {
  if (id === active || draft.desktops.length <= 1 || !draft.desktops.some((d) => d.id === id)) return false;
  draft.desktops = draft.desktops.filter((d) => d.id !== id);
  draft.desktopsAt = now;
  return true;
}

export function renameDesktop(draft: WorkspaceDoc, id: string, name: string, now: number): void {
  const d = draft.desktops.find((x) => x.id === id);
  if (!d) return;
  d.name = name.trim().slice(0, 24);
  draft.desktopsAt = now;
}
