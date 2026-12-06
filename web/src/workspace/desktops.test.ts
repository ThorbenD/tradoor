/// <reference lib="deno.ns" />
import { assert, assertEquals } from 'jsr:@std/assert@1';
import { addDesktop, freshLayout, removeDesktop } from './desktop-edits.ts';
import { aheadOf, keepMarkets, merge, moveTo, pack, unpack } from './desktops.ts';
import { defaultWorkspace, MAX_DESKTOPS, validate, type WorkspaceDoc } from './model.ts';

const stored = (doc: WorkspaceDoc): WorkspaceDoc => validate(JSON.parse(JSON.stringify(doc)))!;
const chartsOf = (doc: WorkspaceDoc) => Object.values(doc.panels).filter((p) => p.type === 'chart').length;

Deno.test('a document from before desktops is one desktop, its layout as it was', () => {
  const old = defaultWorkspace() as Partial<WorkspaceDoc>;
  delete old.desktops;
  delete old.desktopsAt;
  const doc = stored(old as WorkspaceDoc);
  assertEquals(doc.desktops.length, 1);
  assertEquals(Object.keys(doc.desktops[0]!.panels!), Object.keys(doc.panels));
});

Deno.test('a desktop added, switched to and back, each keeps its own layout through a save', () => {
  let { doc, active } = unpack(defaultWorkspace(), null);
  const first = active;
  const second = addDesktop(doc, freshLayout(), 5)!;
  assert(moveTo(doc, active, second));
  active = second;
  assertEquals(chartsOf(doc), 1, 'the new desktop: one chart');
  const back = unpack(stored(pack(doc, active)), first);
  assertEquals(back.active, first);
  assertEquals(Object.keys(back.doc.panels).length, 8, 'the first desktop as it was');
  assertEquals(back.doc.desktops.find((d) => d.id === first)!.root, undefined, 'the one on screen holds no copy');
});

Deno.test('two tabs on two desktops merge, neither undoing the other', () => {
  const base = stored(defaultWorkspace());
  const second = addDesktop(base, freshLayout(), 10)!;
  const a = unpack(structuredClone(base), base.desktops[0]!.id);
  const b = unpack(structuredClone(base), second);
  // Tab A drops a panel from desktop 1 at 20; tab B recolours its desktop 2 at 30.
  const dropped = Object.keys(a.doc.panels)[1]!;
  delete a.doc.panels[dropped];
  a.doc.savedAt = 20;
  a.doc.desktops[0]!.savedAt = 20;
  b.doc.theme = { up: '#0f0' };
  b.doc.savedAt = 30;
  b.doc.desktops[1]!.savedAt = 30;
  const m = merge(pack(a.doc, a.active), pack(b.doc, b.active));
  assert(!(dropped in m.desktops[0]!.panels!), 'tab A’s edit kept');
  assertEquals(m.desktops[1]!.theme, { up: '#0f0' }, 'tab B’s colours, on its desktop alone');
  assertEquals(m.theme, {}, 'desktop 1 keeps its own');
  assertEquals(m.desktops[1]!.savedAt, 30);
  assert(aheadOf(m, pack(b.doc, b.active)), 'B still needs A’s desktop');
});

Deno.test('ten at most; the last one and the one on screen stay', () => {
  const { doc, active } = unpack(defaultWorkspace(), null);
  while (addDesktop(doc, freshLayout(), 1));
  assertEquals(doc.desktops.length, MAX_DESKTOPS);
  assert(!removeDesktop(doc, active, active, 2));
  const one = unpack(defaultWorkspace(), null);
  assert(!removeDesktop(one.doc, one.active, 'other', 2));
});

Deno.test('each desktop keeps its own colours, a new one starting from the one it was made on', () => {
  const { doc, active } = unpack(defaultWorkspace(), null);
  doc.theme = { up: '#0f0' };
  const second = addDesktop(doc, freshLayout(), 5)!;
  moveTo(doc, active, second);
  assertEquals(doc.theme, { up: '#0f0' }, 'copied when made');
  doc.theme = { up: '#00f' };
  const back = unpack(stored(pack(doc, second)), active);
  assertEquals(back.doc.theme, { up: '#0f0' });
  assertEquals(unpack(stored(pack(doc, second)), second).doc.theme, { up: '#00f' });
});

Deno.test('two tabs on one desktop: the layout follows, each keeps its own markets', () => {
  const base = stored(defaultWorkspace());
  const a = unpack(structuredClone(base), null);
  const b = unpack(structuredClone(base), null);
  const [chart, gone] = Object.keys(b.doc.panels);
  b.doc.panels[chart!]!.market = 'binance-perp:ETHUSDT';
  b.doc.links.green.market = 'binance-perp:ETHUSDT';
  delete b.doc.panels[gone!];
  b.doc.savedAt = b.doc.desktops[0]!.savedAt = 30;
  const seen = keepMarkets(unpack(merge(pack(a.doc, a.active), pack(b.doc, b.active)), a.active).doc, a.doc);
  assertEquals(seen.panels[gone!], undefined, 'the dropped panel goes in both');
  assertEquals(seen.panels[chart!]!.market, a.doc.panels[chart!]!.market);
  assertEquals(seen.links.green.market, a.doc.links.green.market);
});
