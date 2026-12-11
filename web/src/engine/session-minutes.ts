/**
 * The one-minute bars the session volume profiles read (`svp`): the chart's market's, back to the
 * start of the day before the oldest shown, followed as each closes and cut at a replay's cursor.
 * Shaped like vwap-levels.ts.
 */
import { emptyCols, lowerBound, sliceCols, type CandleSeries, type Cols } from './history.ts';

const MINUTE = 60_000;
const DAY = 86_400_000;
/** Past the turn of a minute, for the exchange to have closed its bar. */
const SETTLE_MS = 4_000;
/** A replay further behind than this would page tens of thousands of minutes back: the chart's own cap. */
const MAX_BACK = 60_000;

type Held = { series: CandleSeries; release: () => void };

/** Minutes from the start of the day `days` before today (as of `now`) until `now`. */
export const minutesWanted = (now: number, days: number): number => Math.ceil((now - (Math.floor(now / DAY) - days) * DAY) / MINUTE);

export class MinuteFeed {
  private held: Held | undefined;
  private asked = 0;
  private days = 1;
  private readonly off: (() => void)[] = [];
  private timer: ReturnType<typeof setTimeout> | undefined;
  private stopped = false;

  constructor(
    /** The market's series of this timeframe, loaded `bars` back and kept until released. */
    private readonly hold: (timeframe: string, bars: number) => Promise<Held>,
    /** Where a replay stands, or null. */
    private readonly at: () => number | null,
    private readonly set: (bars: Cols) => void,
    /** Whether the chart shows this market's candles yet: not the last one's, dimmed. */
    private readonly ready: () => boolean = () => true,
  ) {
    this.tick();
  }

  /** The bars as they stand, loaded back far enough for `days` shown (and yesterday's levels). */
  push(days = this.days): void {
    if (this.stopped) return;
    this.days = days;
    const at = this.at();
    if (at !== null && (Date.now() - at) / MINUTE > MAX_BACK) return this.set(emptyCols());
    // A replay reads days before today's: as many again as it stands behind.
    const bars = minutesWanted(at ?? Date.now(), days) + (at === null ? 0 : Math.ceil((Date.now() - at) / MINUTE));
    if (bars > this.asked) {
      this.asked = bars;
      this.hold('1m', bars).then(
        (h) => {
          this.off.push(h.release);
          if (this.stopped) return this.stop();
          if (!this.held) this.off.push(h.series.subscribe(() => this.push()));
          this.held = h;
          this.push();
        },
        // Asked again on the next minute.
        () => (this.asked = 0),
      );
    }
    const c = this.held?.series.cols;
    if (!c || !this.ready()) return;
    // Only what the days shown need, whatever else the series holds for a chart of minutes.
    const from = lowerBound(c.time, (Math.floor((at ?? Date.now()) / DAY) - days) * DAY);
    this.set(sliceCols(c, from, at === null ? c.time.length : lowerBound(c.time, at - MINUTE + 1)));
  }

  /** Each minute, once its bar has closed: the newest bar, and any not yet loaded. */
  private tick(): void {
    this.timer = setTimeout(() => {
      void this.held?.series.refreshTail(true).catch(() => undefined);
      this.push();
      this.tick();
    }, MINUTE - (Date.now() % MINUTE) + SETTLE_MS);
  }

  stop(): void {
    this.stopped = true;
    clearTimeout(this.timer);
    for (const off of this.off.splice(0)) off();
  }
}
