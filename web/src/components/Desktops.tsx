/**
 * The desktop strip in the top bar: a button a desktop, the one on screen lit,
 * and + for another, up to ten. Alt+1…9 (0 for the tenth) switches;
 * double-click renames one in place, right-click opens its menu. No browser
 * dialogs: some windows answer them with "no" before the reader sees them.
 * Loaded after the page.
 */
import { createSignal, For, onCleanup, Show } from 'solid-js';
import { Portal } from 'solid-js/web';
import { tl, tlf } from '../lib/i18n';
import { addDesktop, freshLayout, removeDesktop, renameDesktop } from '../workspace/desktop-edits';
import { MAX_DESKTOPS } from '../workspace/model';
import { activeDesktop, doc, marketOf, switchDesktop, targetChart, update } from '../workspace/store';

/** A new desktop, one chart on the market in use, and on screen. */
function newDesktop(): void {
  const chart = targetChart();
  let id: string | null = null;
  update((d) => void (id = addDesktop(d, freshLayout(chart ? marketOf(chart) : undefined), Date.now())));
  if (id) switchDesktop(id);
}

/** Gone, the one on screen first giving way to its neighbour. */
function closeDesktop(id: string): void {
  if (id === activeDesktop()) {
    const i = doc.desktops.findIndex((d) => d.id === id);
    const next = doc.desktops[i + 1] ?? doc.desktops[i - 1];
    if (!next) return;
    switchDesktop(next.id);
  }
  update((d) => void removeDesktop(d, id, activeDesktop(), Date.now()));
}

export function Desktops() {
  const [editing, setEditing] = createSignal<string | null>(null);
  const [menu, setMenu] = createSignal<{ id: string; x: number; sure: boolean } | null>(null);
  let field: HTMLInputElement | undefined;
  // A press anywhere else shuts the menu, and keeps a name being typed.
  const shut = (e: PointerEvent) => {
    if (!(e.target as Element).closest?.('.desktop-menu')) setMenu(null);
    const id = editing();
    if (id && field && e.target !== field) commit(id, field.value);
  };
  addEventListener('pointerdown', shut);
  onCleanup(() => removeEventListener('pointerdown', shut));

  const commit = (id: string, value: string) => {
    setEditing(null);
    update((d) => renameDesktop(d, id, value, Date.now()));
  };

  return (
    <span class="desktops" role="tablist" aria-label={tl('Desktops')}>
      <For each={doc.desktops}>
        {(d, i) => {
          const label = () => d.name || String(i() + 1);
          return (
            <Show
              when={editing() === d.id}
              fallback={
                <button
                  role="tab"
                  aria-selected={d.id === activeDesktop()}
                  classList={{ on: d.id === activeDesktop(), named: !!d.name }}
                  data-tip={tlf('Desktop {0} · Alt+{1} · double-click to rename, right-click for more', label(), String((i() + 1) % 10))}
                  onClick={() => switchDesktop(d.id)}
                  onDblClick={() => setEditing(d.id)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    setMenu({ id: d.id, x: e.currentTarget.getBoundingClientRect().left, sure: false });
                  }}
                >
                  {label()}
                </button>
              }
            >
              <input
                class="desktop-name"
                value={d.name}
                placeholder={String(i() + 1)}
                maxLength={24}
                aria-label={tl('Desktop name')}
                ref={(el) => {
                  field = el;
                  queueMicrotask(() => (el.focus(), el.select()));
                }}
                onKeyDown={(e) => {
                  e.stopPropagation();
                  if (e.key === 'Enter') commit(d.id, e.currentTarget.value);
                  if (e.key === 'Escape') setEditing(null);
                }}
                onBlur={(e) => editing() === d.id && commit(d.id, e.currentTarget.value)}
              />
            </Show>
          );
        }}
      </For>
      <Show when={doc.desktops.length < MAX_DESKTOPS}>
        <button class="add" data-tip={tl('Another desktop: its own layout and colours, only the one on screen running')} aria-label={tl('New desktop')} onClick={newDesktop}>
          +
        </button>
      </Show>
      <Show when={menu()}>
        {(m) => (
          <div class="desktop-menu" role="menu" style={{ left: `${m().x}px` }}>
            <button
              role="menuitem"
              onClick={() => {
                setEditing(m().id);
                setMenu(null);
              }}
            >
              {tl('Rename')}
            </button>
            <button
              role="menuitem"
              class="danger"
              disabled={doc.desktops.length <= 1}
              onClick={() => {
                if (!m().sure) return void setMenu({ ...m(), sure: true });
                closeDesktop(m().id);
                setMenu(null);
              }}
            >
              {m().sure ? tl('Close it: its layout goes too') : tl('Close desktop')}
            </button>
          </div>
        )}
      </Show>
    </span>
  );
}

/**
 * A phone's desktops: the one on screen as a monitor with its number in the
 * bottom bar, beside the timeframe, and a sheet from the bottom with every desktop, under the thumb. A sideways
 * swipe stays the chart's own, to scroll it.
 */
export function PhoneDesktops() {
  const [open, setOpen] = createSignal(false);
  const [editing, setEditing] = createSignal<string | null>(null);
  const [closing, setClosing] = createSignal<string | null>(null);
  const label = (id: string) => {
    const i = doc.desktops.findIndex((d) => d.id === id);
    return doc.desktops[i]?.name || String(i + 1);
  };
  /** Its place in the list: the monitor shows the number alone, a name being the sheet's. */
  const place = () => String(doc.desktops.findIndex((d) => d.id === activeDesktop()) + 1);
  const shut = () => {
    setOpen(false);
    setEditing(null);
    setClosing(null);
  };
  return (
    <>
      <button class="mdesk" aria-label={tlf('Desktop {0}: switch desktop', label(activeDesktop()))} onClick={() => setOpen(true)}>
        <svg width="28" height="24" viewBox="0 0 28 24" aria-hidden="true">
          <rect class="glass" x="1.25" y="1.25" width="25.5" height="16" rx="3.25" />
          <path d="M11.6 17.6 10.8 21h6.4l-.8-3.4z" fill="currentColor" opacity=".55" />
          <rect x="8" y="20.6" width="12" height="2" rx="1" fill="currentColor" />
          <text x="14" y="9.6" text-anchor="middle" dominant-baseline="central" fill="currentColor">{place()}</text>
        </svg>
      </button>
      {/* On the page itself: the button sits in a fixed, scrolling bar when two charts share the
          screen, and a phone clipped the sheet to it, or put the charts over it. */}
      <Show when={open()}>
        <Portal>
          <div class="mscrim" onClick={shut} />
          <section class="mdesks" role="dialog" aria-label={tl('Desktops')}>
            <div class="cap">{tl('Desktops')}</div>
            <For each={doc.desktops}>
              {(d, i) => (
                <div class="row" classList={{ cur: d.id === activeDesktop() }}>
                  <Show
                    when={editing() === d.id}
                    fallback={
                      <button
                        class="grow"
                        onClick={() => {
                          switchDesktop(d.id);
                          shut();
                        }}
                      >
                        <b>{i() + 1}</b>
                        <span>{d.name}</span>
                      </button>
                    }
                  >
                    <input
                      class="grow"
                      value={d.name}
                      placeholder={String(i() + 1)}
                      maxLength={24}
                      aria-label={tl('Desktop name')}
                      ref={(el) => queueMicrotask(() => el.focus())}
                      onKeyDown={(e) => e.key === 'Enter' && e.currentTarget.blur()}
                      onBlur={(e) => {
                        setEditing(null);
                        update((x) => renameDesktop(x, d.id, e.currentTarget.value, Date.now()));
                      }}
                    />
                  </Show>
                  <button class="act" onClick={() => setEditing(d.id)}>
                    {tl('Rename')}
                  </button>
                  <Show when={doc.desktops.length > 1}>
                    <button
                      class="act danger"
                      onClick={() => {
                        if (closing() !== d.id) return void setClosing(d.id);
                        setClosing(null);
                        closeDesktop(d.id);
                      }}
                    >
                      {closing() === d.id ? tl('Sure?') : tl('Close')}
                    </button>
                  </Show>
                </div>
              )}
            </For>
            <Show when={doc.desktops.length < MAX_DESKTOPS}>
              <button
                class="add"
                onClick={() => {
                  newDesktop();
                  shut();
                }}
              >
                + {tl('New desktop')}
              </button>
            </Show>
          </section>
        </Portal>
      </Show>
    </>
  );
}
