/**
 * The one-minute candles inside single chart bars, for a script's `intrapoc(time)`: loaded for
 * the bars a run asked about, each once (they are closed and do not change), and given back as
 * one series named `intra`.
 */
import { concatCols, type Cols } from './history.ts';

/** As `FrameInput` takes a series: not imported, as formula.ts brings the module with it. */
interface Series {
  timeframe: string;
  cols: Cols;
}

export interface InsideHost {
  /** The chart's market's closed one-minute bars from `start` to `end`, as many as one request gives. */
  load(start: number, end: number): Promise<Cols>;
  /** Candles came in: run the scripts again when they can afford it. */
  due(): void;
}

/** How long after a load failed it is tried again, and how often: some markets have no minute candles. */
const RETRY_MS = 15_000;
const TRIES = 3;
/** Chart bars held at most: past it the ones asked longest ago are let go. */
const MOST = 128;
const MINUTE = 60_000;

export class InsideFeed {
  private readonly held = new Map<number, Cols | null>();
  private readonly failed = new Map<number, { until: number; times: number }>();
  private joined: Series | null = null;

  constructor(private readonly host: InsideHost) {}

  /** The chart bars opening at `times`, `barMs` long. */
  want(times: Iterable<number>, barMs: number): void {
    for (const t of times) {
      const before = this.failed.get(t);
      if (this.held.has(t) || (before && (before.times >= TRIES || Date.now() < before.until))) continue;
      this.held.set(t, null);
      void this.read(t, t + barMs).then(
        (cols) => {
          this.held.set(t, cols);
          this.joined = null;
          this.trim();
          this.host.due();
        },
        () => {
          this.held.delete(t);
          const times = (this.failed.get(t)?.times ?? 0) + 1;
          this.failed.set(t, { until: Date.now() + RETRY_MS, times });
          if (times < TRIES) setTimeout(() => this.host.due(), RETRY_MS);
        },
      );
    }
  }

  /** What is in, oldest first; null while nothing is. */
  series(): Series | null {
    if (this.joined) return this.joined;
    const parts = [...this.held].filter((e): e is [number, Cols] => e[1] !== null).sort((a, b) => a[0] - b[0]);
    if (parts.length === 0) return null;
    this.joined = { timeframe: 'intra', cols: concatCols(parts.map(([, c]) => c)) };
    return this.joined;
  }

  private async read(start: number, end: number): Promise<Cols> {
    const parts: Cols[] = [];
    for (let from = start; from < end; ) {
      const part = await this.host.load(from, end);
      if (part.time.length > 0) parts.push(part);
      const last = part.time[part.time.length - 1];
      if (last === undefined) break;
      from = last + MINUTE;
    }
    // A bar with no trades at all is asked for again later rather than held empty.
    if (parts.length === 0) throw new Error('no candles');
    return concatCols(parts);
  }

  private trim(): void {
    for (const t of this.held.keys()) {
      if (this.held.size <= MOST) return;
      this.held.delete(t);
      this.joined = null;
    }
  }
}
