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

/** A chart label's width as the engine draws it: monospace, a character about 0.57 of its size (0.55 to 0.6 across faces), at the chart's text size less one. */
const labelWidth = (text: string): number => text.length * (Number(doc.theme.fontPx ?? 11) - 1) * 0.57;

export default function LiveEntry(props: {
  shape: Shape | undefined;
  market: string;
  y: number;
  /** The plot's left edge, where the position's box starts. */
  plotLeft: number;
  onEnter: () => void;
  onLeave: () => void;
  onDrag: (e: PointerEvent, side: 'tp' | 'sl') => void;
}) {
  // The box starts 12 px into the plot with 7 px of padding and outline each side: the handles go just after it.
  const left = () => props.plotLeft + 12 + labelWidth(props.shape?.label ?? '') + 13;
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
    <div class="live-entry" classList={{ short: props.shape?.style?.long === 0 }} style={{ left: `${left()}px`, top: `${props.y - 21}px` }} onPointerEnter={props.onEnter} onPointerLeave={props.onLeave}>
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
