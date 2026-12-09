/**
 * The handles on a position's entry line, on hover, just right of its box at
 * the left: TP and SL to drag out (the take profit on the side its price goes,
 * above a long's entry, below a short's) and ✕ to close it at the market.
 * Loaded with the first entry line, not at start.
 */
import { createSignal, onCleanup } from 'solid-js';
import { doc } from '../workspace/store';
import type { DrawingShape } from '../engine/protocol';
import { toast } from '../lib/toasts';
import { tl, tlf } from '../lib/i18n';
import { closePrefs, flatten } from './client';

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
  return (
    <div class="live-entry" classList={{ short: props.shape?.style?.long === 0 }} style={{ left: `${left()}px`, top: `${props.y - 10}px`, transform: before() ? 'translateX(-100%)' : undefined }} onPointerEnter={props.onEnter} onPointerLeave={props.onLeave}>
      <button class="tp" data-tip="Drag up or down to where the take profit goes" onPointerDown={(e) => props.onDrag(e, 'tp')}>
        TP
      </button>
      <button class="sl" data-tip="Drag up or down to where the stop goes" onPointerDown={(e) => props.onDrag(e, 'sl')}>
        SL
      </button>
      <button class="close" classList={{ asking: asking() }} data-tip={asking() ? 'Click again to close the position at the market' : 'Close the position at the market'} onClick={() => void close()}>
        {asking() ? tl('Close?') : '✕'}
      </button>
    </div>
  );
}
