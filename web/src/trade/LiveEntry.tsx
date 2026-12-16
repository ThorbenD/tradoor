/**
 * An order system line under the pointer. On a position's entry line, just
 * right of its box at the left: TP and SL to drag out (the take profit on the
 * side its price goes, above a long's entry, below a short's) and ✕ to close it
 * at the market. On every line, a grip in the middle of its span: round, of the
 * line's colour, three bars, saying it drags; on an order's (a TP, an SL, a
 * limit, a stop), ✕ beside the grip cancels it. A press on the grip goes through
 * to the chart, which drags the line. Loaded with the first line hovered.
 */
import { createSignal, onCleanup, Show } from 'solid-js';
import { doc } from '../workspace/store';
import type { DrawingShape } from '../engine/protocol';
import { toast } from '../lib/toasts';
import { tl, tlf } from '../lib/i18n';
import { cancel, closePrefs, flatten, trade } from './client';

type Shape = Pick<DrawingShape, 'points' | 'label' | 'style'>;

/** The position's tag as the engine draws it (crates/render drawings, `compact`): monospace at the chart's text size
 *  less one, 0.6 of it a character, 7 px either side, and a point half its height long at its right. */
const tagWidth = (text: string): number => {
  const font = Number(doc.theme.fontPx ?? 11) - 1;
  return text.length * font * 0.6 + 14 + (font + 8) / 2;
};

/** The TP, SL and close buttons' width, about. */
const HANDLES = 90;

export default function LiveEntry(props: {
  shape: Shape | undefined;
  market: string;
  y: number;
  /** The grip shown: not while the line is dragged. */
  grip: boolean;
  /** The line's span on the plot: the tag starts 12 px in from its left, or ends 12 px in from its right when flipped. */
  plotLeft: number;
  plotRight: number;
  onEnter: () => void;
  onLeave: () => void;
  onDrag: (e: PointerEvent, side: 'tp' | 'sl') => void;
}) {
  // The handles go just past the tag's point: after it, or before it when the tag is mirrored at the right.
  // Where the line leaves no room for them (a short span on a narrow chart), they go on the tag's other side.
  const before = () => {
    const room = props.plotRight - props.plotLeft - 12 - tagWidth(props.shape?.label ?? '') - 6 >= HANDLES;
    return (props.shape?.style?.flip === true) === room;
  };
  const left = () => {
    const tag = 12 + tagWidth(props.shape?.label ?? '') + 6;
    return props.shape?.style?.flip === true ? (before() ? props.plotRight - tag : props.plotRight - 6) : before() ? props.plotLeft + 6 : props.plotLeft + tag;
  };
  const [asking, setAsking] = createSignal(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(timer));
  const close = async () => {
    const s = props.shape?.style;
    if (!s?.account || !s.coin) return;
    if (closePrefs().confirm && !asking()) {
      setAsking(true);
      timer = setTimeout(() => setAsking(false), 3000);
      return;
    }
    setAsking(false);
    const no = await flatten(String(s.account), String(s.coin));
    toast(no ? { tone: 'warn', title: tlf('{0} not closed', s.coin), body: no } : { tone: 'info', title: tlf('{0} closed', s.coin), body: tl('At the market') });
  };
  const st = () => props.shape?.style;
  const name = () => String(st()?.name ?? '');
  // A line can be several orders at one price (a ladder's stops): they all go.
  const drop = async () => {
    const s = st();
    if (!s?.account || s.live !== 'order') return;
    const account = String(s.account);
    const ids = String(s.oid).split(',');
    const orders = trade.states()[account]?.orders.filter((o) => ids.includes(String(o.oid))) ?? [];
    const no = orders.length ? await cancel(account, orders.map((o) => ({ coin: o.coin, oid: o.oid }))) : 'That order is gone';
    toast(no ? { tone: 'warn', title: tlf('{0} not changed', s.coin), body: no } : { tone: 'info', title: tlf('{0} {1} cancelled', s.coin, tl(name() || 'order')), body: '' });
  };
  return (
    <>
      <Show when={props.grip}>
        <div class="live-grip" style={{ left: `${(props.plotLeft + props.plotRight) / 2}px`, top: `${props.y}px`, color: String(st()?.color ?? 'currentColor') }}>
          <span class="grip" />
          <Show when={st()?.live === 'order'}>
            <button class="x" data-tip={name() === 'TP' ? 'Cancel the take profit' : name() === 'SL' ? 'Cancel the stop' : 'Cancel the order'} onPointerEnter={props.onEnter} onPointerLeave={props.onLeave} onPointerDown={(e) => e.stopPropagation()} onClick={() => void drop()}>
              ✕
            </button>
          </Show>
        </div>
      </Show>
      <Show when={st()?.live === 'entry'}>
        <div class="live-entry" classList={{ short: props.shape?.style?.long === 0 }} style={{ left: `${left()}px`, top: `${props.y - 10}px`, transform: before() ? 'translateX(-100%)' : undefined }} onPointerEnter={props.onEnter} onPointerLeave={props.onLeave}>
          <button class="tp" data-tip="Drag up or down to where the take profit goes" onPointerDown={(e) => props.onDrag(e, 'tp')}>
            TP
          </button>
          <button class="sl" data-tip="Drag up or down to where the stop goes" onPointerDown={(e) => props.onDrag(e, 'sl')}>
            SL
          </button>
          <button class="close" classList={{ asking: asking() }} data-tip={asking() ? 'Click again to close the position at the market' : 'Close the position at the market'} onPointerDown={(e) => e.stopPropagation()} onClick={() => void close()}>
            {asking() ? tl('Close?') : '✕'}
          </button>
        </div>
      </Show>
    </>
  );
}
