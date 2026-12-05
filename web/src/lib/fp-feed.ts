/**
 * A chart's footprint fed to its worker: the server's minutes folded into the
 * chart's bars, the bar under way from the exchange's own trades, this
 * browser's recordings where the server keeps none, or the bars either side of
 * a replay's cursor. Run inside the chart's footprint effect, so what it reads
 * is what the effect follows and its timers stop with it; kept out of the chart
 * panel and loaded with the footprint kit, which a layout of plain candles
 * never fetches.
 */
import { createEffect, onCleanup } from 'solid-js';
import { send } from '../engine/client';
import { api } from './api';
import type { Levels, Minute, Settings } from './footprint';
import type * as Kit from './fp-kit';
import { recorderSettings } from './fp-settings';

/** A server-fed footprint as it was when its chart was parked: shown again, it is stitched onto. */
export interface Resume {
  /** What it is of: the market, bar and settings, as `drawing`. */
  key: string;
  shown: Levels[];
  grid: number;
  fitted: boolean;
  by: number;
  /** When it was left. */
  at: number;
  /** What the worker was last sent, and where each bar starts in it: shown again, only what changed goes. */
  sent: Levels[];
  sentAt: number[];
  sentGrid: number;
  sentFitted: boolean;
}

/** Away longer, or more bars missed, and the rows' grid may no longer fit: it is loaded whole. */
const STITCH_AWAY_MS = 2 * 3_600_000;
const STITCH_BARS = 100;
/** A stitched footprint is loaded whole this long after, which mends whatever the stitch got wrong. */
const STITCH_CHECK_MS = 60_000;

export interface FeedChart {
  sid: string;
  market: string;
  barMs: number;
  settings: Settings;
  /** A TPO chart's profiles split by side, rather than a footprint. */
  flow: boolean;
  /** The footprint the worker holds: what it is of. */
  drawn: string;
  replaying(): boolean;
  replayAt(): number | null;
  /** This browser's own recordings, where the server keeps none of the market. */
  browser(): boolean;
  recorded(): Map<string, number>;
  setBars(bars: readonly Levels[]): void;
  setLoading(on: boolean): void;
  setSince(at: number | null): void;
  setNone(none: boolean): void;
  /** What it was when parked, if it was. */
  resume: Resume | null;
  keep(resume: Resume): void;
  /** Hands the chart what loads the bars before the oldest held, for when it is scrolled there. */
  onOlder(load: (before: number) => void): void;
}

/** Gives back what the worker's footprint is now of. */
export function feedFootprint(k: typeof Kit, c: FeedChart): string {
  const { market: market_, barMs, settings, flow } = c;
  // What was drawn is another market's or timeframe's: gone until this one's
  // lands. Going in or out of a replay it is the same bars, and stays, as it
  // does on a chart shown again: fetched afresh behind the cells it still has.
  const drawing = `${market_}|${barMs}|${settings.ticks}|${settings.unit}|${flow}`;
  c.setNone(false);
  if (drawing !== c.drawn) {
    c.setLoading(true);
    c.setSince(null);
    send({ t: 'footprint', id: c.sid, flat: new Float64Array(), grid: 0, fitted: true });
  }
  if (c.replaying()) {
    // Bars either side of the cursor, asked for ahead of it: a replay's next
    // bar is drawn at once, and none past the cursor ever reach the chart.
    const browser = c.browser();
    const hours = k.fromHours(barMs);
    const days = flow ? 30 : Math.min(7, Math.max(1, Math.round((barMs * 400) / 86_400_000)));
    const feed = k.replayFootprint(
      {
        back: browser ? Infinity : hours ? (flow ? 1_000 : 400) * barMs : days * 86_400_000,
        ahead: browser ? Infinity : hours ? 200 * barMs : 86_400_000,
        bars: browser
          ? () => k.recordedFootprint(market_, barMs, Date.now() - recorderSettings().days * 86_400_000, settings)
          : (from, to) => k.fetchFootprint(market_, barMs, from, to, settings, Math.ceil((to - from) / 86_400_000) + 1),
        tick: browser ? 0 : (c.recorded().get(market_) ?? 0),
        minutes: (from, to) => api.footprint(market_, from, to).then((a) => a.bars.map((b) => ({ at: b.at, levels: b.levels }))),
      },
      barMs,
      settings,
      (bars, grid, fitted, any) => {
        c.setBars(bars);
        send({ t: 'footprint', id: c.sid, flat: k.flatten(bars), grid, fitted });
        c.setNone(!any);
        c.setLoading(false);
        c.setSince(bars.find((b) => b.levels.length > 0)?.time ?? null);
      },
    );
    createEffect(() => {
      const at = c.replayAt();
      if (at !== null) feed.moveTo(at);
    });
    onCleanup(feed.stop);
    return drawing;
  }
  if (c.browser()) {
    // This browser's recordings, every day kept, folded again as minutes are
    // written: the last bar alone, or all of it when a gap was filled.
    const from = Date.now() - recorderSettings().days * 86_400_000;
    let dropped = false;
    let by: number | undefined;
    let held = new Map<number, Levels>();
    let busy = false;
    let again: boolean | null = null;
    const load = async (full: boolean) => {
      if (busy) return void (again = (again ?? false) || full);
      busy = true;
      const last = Math.max(from, ...held.keys());
      const fp = await k.recordedFootprint(market_, barMs, full ? from : last, settings, full ? undefined : by);
      busy = false;
      if (dropped) return;
      if (fp) {
        if (full) {
          by = fp.by;
          held = new Map();
        }
        for (const bar of fp.bars) held.set(bar.time, bar);
        const bars = [...held.values()].sort((a, b) => a.time - b.time);
        c.setBars(bars);
        send({ t: 'footprint', id: c.sid, flat: k.flatten(bars), grid: fp.grid, fitted: fp.fitted });
        c.setSince(bars.find((b) => b.levels.length > 0)?.time ?? null);
      } else send({ t: 'footprint', id: c.sid, flat: new Float64Array(), grid: 0, fitted: true });
      c.setLoading(false);
      if (again !== null) {
        const next = again;
        again = null;
        void load(next);
      }
    };
    void load(true);
    const off = k.onRecorded(market_, (full) => void load(full));
    onCleanup(() => {
      dropped = true;
      off();
    });
    return drawing;
  }
  // What the chart can show of it: a screenful of bars back from now, since
  // a chart of fifteen-minute bars covers a day in one screen and a chart of
  // minutes an afternoon.
  const to = Date.now();
  // Hours and days come from the history the server keeps: four hundred bars of
  // it. Shorter bars are minutes, which it keeps a month, and a week is plenty —
  // for a footprint; TPO profiles reach back further, as far as the month goes.
  const hours = k.fromHours(barMs);
  const days = flow ? 30 : Math.min(7, Math.max(1, Math.round((barMs * 400) / 86_400_000)));
  const from = hours ? to - (flow ? 1_000 : 400) * barMs : to - days * 86_400_000;
  let dropped = false;
  // The month a TPO chart reads is asked for once; after that only its last
  // day, folded into what is held.
  let held = new Map<number, Levels>();
  let shown: Levels[] = [];
  let grid = 0;
  let fitted = true;
  // The bar under way, trade by trade: the server's finished minutes of it,
  // and what traded since off the exchange's own socket — the server itself
  // is asked only now and then, and hands out finished minutes alone.
  const tick = c.recorded().get(market_) ?? 0;
  const book = !flow && tick > 0 ? new k.MinuteBook(tick, Date.now()) : null;
  let barMinutes: Minute[] = [];
  let lastServer = 0;
  const seen = new k.SeenBars(barMs);
  const filled = flow ? null : k.filledOver(market_, barMs, settings, tick, () => draw());
  // Nothing is drawn before the first load lands: a trade or a hand fill
  // drawing an empty grid would wipe the cells a chart shown again still has.
  let landed = false;
  const draw = () => {
    if (dropped || !landed) return;
    let bars = shown;
    if (book && grid > 0) {
      const barStart = Math.floor(Date.now() / barMs) * barMs;
      const since = [...book.minutes].filter(([at]) => at > lastServer && at >= barStart).map(([at, levels]) => k.toMinute(at, levels, tick));
      const minutes = [...barMinutes.filter((m) => m.at >= barStart), ...since];
      const bar = minutes.length > 0 ? k.foldMinutes(minutes, tick, barMs, settings, Math.max(1, Math.round(grid / tick))).bars.find((b) => b.time === barStart) : undefined;
      bars = seen.over(shown, bar, barStart);
    }
    if (filled) bars = filled.over(bars, grid);
    c.setBars(bars);
    // The bars the worker already holds as they are, on the same grid, are not sent again:
    // twice a second, days of them were copied for the one bar under way.
    let same = 0;
    if (grid === sentGrid && fitted === sentFitted) while (same < bars.length && same < sent.length && bars[same] === sent[same]) same += 1;
    const flat = k.flatten(bars.slice(same));
    send({ t: 'footprint', id: c.sid, flat, grid, fitted, keep: sentAt[same] ?? 0 }, [flat.buffer]);
    sentAt.length = same + 1;
    for (let i = same; i < bars.length; i++) sentAt[i + 1] = sentAt[i]! + 4 + 3 * bars[i]!.levels.length;
    [sent, sentGrid, sentFitted] = [bars, grid, fitted];
  };
  let sent: Levels[] = [];
  let sentGrid = 0;
  let sentFitted = true;
  /** Where each sent bar starts in what the worker holds. */
  const sentAt = [0];
  // The rows' grouping the last whole load fitted: a refresh folds its few bars onto the same grid.
  let by = 0;
  const load = (span: number, asked = Date.now()) =>
    k.fetchFootprint(market_, barMs, span === days ? from : asked - span * 86_400_000, asked, settings, span).then(
      (fp) => {
        if (dropped) return;
        if ('by' in fp && typeof fp.by === 'number') by = fp.by;
        seen.answered(fp.bars, asked);
        let bars = fp.bars;
        if (flow) {
          held = new Map([...held, ...bars.map((b) => [b.time, b] as const)]);
          bars = [...held.values()].sort((a, b) => a.time - b.time);
        } else if (fp.grid === grid && bars.length > 0) {
          // Bars scrolled back to, before this load's span, stay while they share its grid;
          // on a grid fitted afresh they go, and the chart asks for them again.
          const first = bars[0]!.time;
          bars = [...shown.filter((b) => b.time < first), ...bars];
        }
        if (fp.grid !== grid) olderDone = false;
        shown = bars;
        grid = fp.grid;
        fitted = fp.fitted;
        landed = true;
        draw();
        c.setLoading(false);
      },
      () => c.setLoading(false),
    );
  // A chart of minutes is brought up to date by its last two bars alone: the
  // days of minutes refetched and refolded every twenty seconds held the page
  // up for a quarter to three quarters of a second each time. The whole is
  // read again now and then, which also fits its grid afresh.
  let refreshes = 0;
  const recent = async (asked = Date.now(), since = Math.floor(asked / barMs) * barMs - barMs) => {
    const answer = await api.footprint(market_, since, asked).catch(() => null);
    if (!answer || dropped || by === 0) return;
    const fresh = k.foldMinutes(answer.bars.map((b) => ({ at: b.at, levels: b.levels })), answer.tick > 0 ? answer.tick : grid / by, barMs, settings, by).bars;
    const kept = new Map(shown.map((b) => [b.time, b] as const));
    for (const bar of fresh) kept.set(bar.time, bar);
    shown = [...kept.values()].sort((a, b) => a.time - b.time);
    seen.answered(fresh, asked);
    draw();
  };
  // Shown again soon after it was left: the bars missed meanwhile are asked for
  // from the last one it holds, each replacing its own, and the whole is loaded
  // a minute later all the same. Bars of hours are four hundred and cheap, and
  // always loaded whole.
  const was = c.resume;
  const last = was?.shown.at(-1);
  const resumed = !hours && !!was && !!last && was.key === drawing && (flow || was.by > 0) && to - was.at < STITCH_AWAY_MS && to - last.time <= STITCH_BARS * barMs;
  let check: ReturnType<typeof setTimeout> | undefined;
  if (resumed) {
    ({ shown, grid, fitted, by } = was);
    // The worker still holds what it was sent, unless it was cleared meanwhile.
    if (c.drawn === drawing) {
      ({ sent, sentGrid, sentFitted } = was);
      sentAt.splice(0, sentAt.length, ...was.sentAt);
    }
    if (flow) held = new Map(shown.map((b) => [b.time, b] as const));
    landed = true;
    draw();
    c.setLoading(false);
    if (flow) void load(1);
    else {
      void recent(Date.now(), last.time);
      check = setTimeout(() => void load(days), STITCH_CHECK_MS);
    }
  } else void load(days);
  // Scrolled back past the oldest bar held: the span before it, folded onto the
  // same rows, put in front. The server keeps minutes a month and hours where
  // they were archived; an answer with nothing in it ends the asking.
  let olderBusy = false;
  let olderDone = false;
  c.onOlder((before) => {
    if (olderBusy || olderDone || !landed || c.replaying() || (!flow && !hours && by === 0)) return;
    olderBusy = true;
    const span = hours ? 400 * barMs : Math.min(days, 7) * 86_400_000;
    // Hours come fitted by the server: asked on the rows shown, in ticks of the market.
    const rows = hours && settings.ticks === 0 && tick > 0 ? { ...settings, ticks: Math.round(grid / tick) } : settings;
    const onGrid = grid;
    k.fetchFootprint(market_, barMs, before - span, before - 1, rows, Math.ceil(span / 86_400_000) + 1, by || undefined).then(
      (fp) => {
        olderBusy = false;
        if (dropped || grid !== onGrid) return;
        // Rows of another size cannot stand beside these: none are put in, and none asked for again.
        if (Math.abs(fp.grid - grid) > grid * 1e-9) return void (olderDone = true);
        const older = fp.bars.filter((b) => b.time < before && b.levels.length > 0);
        if (older.length === 0) return void (olderDone = true);
        if (flow) {
          for (const b of older) held.set(b.time, b);
          shown = [...held.values()].sort((a, b) => a.time - b.time);
        } else shown = [...older, ...shown.filter((b) => b.time >= before)].sort((a, b) => a.time - b.time);
        draw();
      },
      () => (olderBusy = false),
    );
  });
  const timer = setInterval(() => {
    refreshes += 1;
    if (!flow && !hours && by > 0 && refreshes % 30 !== 0) void recent();
    else void load(flow && !hours ? 1 : days);
  }, flow || hours ? 60_000 : 20_000);
  let offPrints = () => {};
  let tailTimer: ReturnType<typeof setInterval> | undefined;
  if (book) {
    const tail = async () => {
      const barStart = Math.floor(Date.now() / barMs) * barMs;
      const answer = await api.footprint(market_, barStart, Date.now()).catch(() => null);
      if (!answer || dropped) return;
      barMinutes = answer.bars.map((b) => ({ at: b.at, levels: b.levels }));
      lastServer = Math.max(barStart - 1, ...barMinutes.map((m) => m.at));
      // What the server has now is the server's: the browser's own count of those minutes goes.
      book.take(lastServer + 1);
      draw();
    };
    let pending: ReturnType<typeof setTimeout> | undefined;
    offPrints = k.listenPrints(market_, {
      print(time, price, qty, buy) {
        if (book.add(time, price, qty, buy)) pending ??= setTimeout(() => ((pending = undefined), draw()), 500);
      },
      state() {},
    });
    void tail();
    tailTimer = setInterval(() => void tail(), 15_000);
    onCleanup(() => clearTimeout(pending));
  }
  onCleanup(() => {
    dropped = true;
    if (landed) c.keep({ key: drawing, shown, grid, fitted, by, at: Date.now(), sent, sentAt: [...sentAt], sentGrid, sentFitted });
    clearTimeout(check);
    clearInterval(timer);
    clearInterval(tailTimer);
    offPrints();
    filled?.stop();
  });
  return drawing;
}
