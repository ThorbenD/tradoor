//! A `Session` must give exactly what a full run gives, however it got there.
use super::*;

pub(super) const HOUR: f64 = 3_600_000.0;
/// 2026-01-05 00:00 UTC, a Monday.
pub(super) const MONDAY: f64 = 1_767_571_200_000.0;

#[derive(Clone)]
pub(super) struct Made {
    pub time: Vec<f64>,
    pub open: Vec<f64>,
    pub high: Vec<f64>,
    pub low: Vec<f64>,
    pub close: Vec<f64>,
    pub volume: Vec<f64>,
    pub buy: Vec<f64>,
}

pub(super) fn made(from: f64, every: f64, n: usize) -> Made {
    let close: Vec<f64> = (0..n).map(|i| 100.0 + 9.0 * (i as f64 / 7.0).sin() + (i % 5) as f64).collect();
    Made {
        time: (0..n).map(|i| from + i as f64 * every).collect(),
        open: close.iter().map(|c| c - 0.5).collect(),
        high: close.iter().map(|c| c + 1.5).collect(),
        low: close.iter().map(|c| c - 1.5).collect(),
        volume: (0..n).map(|i| 10.0 + (i % 11) as f64).collect(),
        buy: vec![6.0; n],
        close,
    }
}

impl Made {
    pub fn bars(&self) -> Bars<'_> {
        Bars { time: &self.time, open: &self.open, high: &self.high, low: &self.low, close: &self.close, volume: &self.volume, buy: &self.buy, others: &[] }
    }

    /// The last bar moved, as a trade moves it.
    pub fn tick(&mut self, k: usize) {
        let i = self.close.len() - 1;
        self.close[i] += [0.7, -1.3, 2.1, -0.2][k % 4];
        self.high[i] = self.high[i].max(self.close[i]);
        self.low[i] = self.low[i].min(self.close[i]);
        self.volume[i] += 1.0;
    }
}

/// Everything a run gave, an error as it said it: equal to the last bit.
#[track_caller]
pub(super) fn same(session: &Result<Output, Error>, full: &Result<Output, Error>) {
    let (a, b) = (format!("{session:?}"), format!("{full:?}"));
    if a != b {
        let at = a.bytes().zip(b.bytes()).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
        let from = at.saturating_sub(200);
        panic!("differs at {at}:\n session …{}\n full    …{}", &a[from..(at + 100).min(a.len())], &b[from..(at + 100).min(b.len())]);
    }
}

pub(super) const BUSY: &str = "pane own\nstate n = 0\nstate xs = list()\nn = n + 1\nxs.push(close)\nif xs.size() > 5 {\n  x = xs.shift()\n}\nstate ids = list()\nif close > close[1] {\n  ids.push(line(bar - 1, close[1], bar, close))\n}\nif ids.size() > 3 {\n  delete(ids.shift())\n}\nplot(ema(close, 9), \"E\")\nplot(highest(high, 20), \"H\")\nplot(n + xs.avg() + cum(volume), \"S\")\nplot(sma(close, 7) + rsi(close, 5) + mfi(hlc3, 14), \"M\")\ntable(\"top right\")\nif islast {\n  label(bar, close, str(close))\n  cell(0, 0, str(n))\n}\nalert(crossover(close, sma(close, 5)), \"x \" + str(close))";

fn full(src: &str, bars: &Bars) -> Result<Output, Error> {
    run_frames(src, &[], bars, &Frames::NONE, 2)
}

#[test]
fn ticks_on_the_last_bar_resume_and_equal_a_full_run() {
    let mut chart = made(MONDAY, HOUR, 300);
    let mut session = Session::new(BUSY, &[]).unwrap();
    for k in 0..50 {
        chart.tick(k);
        same(&session.run(&chart.bars(), &Frames::NONE, 2), &full(BUSY, &chart.bars()));
        assert_eq!(session.resumed(), k > 0, "tick {k}");
    }
    assert!(session.bytes() > 300 * 8, "it holds the outputs so far");
}

#[test]
fn the_same_data_twice_gives_the_same() {
    let chart = made(MONDAY, HOUR, 300);
    let mut session = Session::new(BUSY, &[]).unwrap();
    for _ in 0..3 {
        same(&session.run(&chart.bars(), &Frames::NONE, 2), &full(BUSY, &chart.bars()));
    }
    assert!(session.resumed());
}

#[test]
fn a_closed_bar_changing_or_a_new_bar_runs_whole() {
    let mut chart = made(MONDAY, HOUR, 300);
    let mut session = Session::new(BUSY, &[]).unwrap();
    same(&session.run(&chart.bars(), &Frames::NONE, 2), &full(BUSY, &chart.bars()));
    chart.volume[100] += 1.0;
    same(&session.run(&chart.bars(), &Frames::NONE, 2), &full(BUSY, &chart.bars()));
    assert!(!session.resumed());
    let longer = made(MONDAY, HOUR, 301);
    same(&session.run(&longer.bars(), &Frames::NONE, 2), &full(BUSY, &longer.bars()));
    assert!(!session.resumed());
    let mut ticked = longer.clone();
    ticked.tick(1);
    same(&session.run(&ticked.bars(), &Frames::NONE, 2), &full(BUSY, &ticked.bars()));
    assert!(session.resumed());
}

#[test]
fn other_decimals_or_another_markets_closed_bar_changing_runs_whole() {
    let chart = made(MONDAY, HOUR, 60);
    let src = "plot(close(\"bybit-perp\"), \"B\")\nplot(str(close, decimals) == \"x\" ? 1 : close, \"C\")";
    let mut theirs = made(MONDAY, HOUR, 60);
    let mut session = Session::new(src, &[]).unwrap();
    let mut check = |theirs: &Made, decimals: u8| {
        let others = [Other { market: "bybit-perp", open: &theirs.open, high: &theirs.high, low: &theirs.low, close: &theirs.close, volume: &theirs.volume, buy: &theirs.buy }];
        let bars = Bars { others: &others, ..chart.bars() };
        same(&session.run(&bars, &Frames::NONE, decimals), &run_frames(src, &[], &bars, &Frames::NONE, decimals));
        session.resumed()
    };
    check(&theirs, 2);
    theirs.close[59] += 1.0;
    assert!(check(&theirs, 2), "its forming bar moved");
    theirs.close[10] += 1.0;
    assert!(!check(&theirs, 2), "a closed one");
    assert!(!check(&theirs, 4), "other decimals");
}

#[test]
fn an_error_leaves_no_snapshot() {
    let src = "state xs = list()\nxs.push(close)\nif close > 1000 {\n  x = xs.get(9999)\n}\nplot(xs.size(), \"N\")";
    let mut chart = made(MONDAY, HOUR, 50);
    let mut session = Session::new(src, &[]).unwrap();
    same(&session.run(&chart.bars(), &Frames::NONE, 2), &full(src, &chart.bars()));
    chart.close[49] = 2000.0;
    let failed = session.run(&chart.bars(), &Frames::NONE, 2);
    assert!(failed.is_err());
    same(&failed, &full(src, &chart.bars()));
    chart.close[49] = 100.0;
    same(&session.run(&chart.bars(), &Frames::NONE, 2), &full(src, &chart.bars()));
    assert!(!session.resumed());
}

#[test]
fn the_step_limit_errs_where_a_full_run_would() {
    let src = "total = 0\nfor i = 1 to (close > 1000 ? 9000 : 2) {\n  for j = 1 to 9000 {\n    total = total + 1\n  }\n}\nplot(total, \"T\")";
    let mut chart = made(MONDAY, HOUR, 40);
    let mut session = Session::new(src, &[]).unwrap();
    same(&session.run(&chart.bars(), &Frames::NONE, 2), &full(src, &chart.bars()));
    chart.close[39] = 2000.0;
    let failed = session.run(&chart.bars(), &Frames::NONE, 2);
    assert!(failed.is_err());
    same(&failed, &full(src, &chart.bars()));
}

/// Closed and forming values of longer, shorter and the chart's own timeframe, kept in plots and shapes.
const FRAMED: &str = "pane own\nfn f() {\n  state n = 0\n  n = n + 1\n  return ema(close, 5), n, time\n}\na, b, c = timeframe(\"4h\", f())\nd, e, g = timeframe(\"4h\", f(), forming = true)\nh, i, j = timeframe(\"15m\", f())\nk, l, m = timeframe(\"1h\", f())\nplot(a, \"A\")\nplot(b, \"B\")\nplot(d, \"D\")\nplot(e, \"E\")\nplot(h, \"H\")\nplot(i, \"I\")\nplot(k + l, \"K\")\nplot(cum(nz(a)) + sma(nz(h), 3), \"Sum\")\nif islast {\n  line(barat(c), a, bar, d)\n}\nalert(crossover(close, a), \"over\")";

/// The chart's hourly bars with 4h and 15m series beside them.
#[derive(Clone)]
struct World {
    chart: Made,
    four: Made,
    quarter: Made,
    now: f64,
    forming: bool,
}

impl World {
    fn new(n: usize) -> Self {
        let chart = made(MONDAY, HOUR, n);
        // The four-hour and quarter-hour bars begun by now, the newest still forming.
        let four = made(MONDAY, 4.0 * HOUR, n.div_ceil(4));
        let quarter = made(MONDAY, 0.25 * HOUR, n * 4 - 2);
        let now = MONDAY + (n as f64 - 0.4) * HOUR;
        Self { chart, four, quarter, now, forming: true }
    }

    fn check(&self, session: &mut Session, src: &str) -> bool {
        let frame = |name: &'static str, m: &Made| (name, m.clone());
        let held = [frame("4h", &self.four), frame("15m", &self.quarter)];
        let series: Vec<FrameBars> = held.iter().map(|(name, m)| FrameBars { timeframe: name, time: &m.time, open: &m.open, high: &m.high, low: &m.low, close: &m.close, volume: &m.volume, buy: &m.buy }).collect();
        let frames = Frames { chart: "1h", now: self.now, forming: self.forming, series: &series };
        same(&session.run(&self.chart.bars(), &frames, 2), &run_frames(src, &[], &self.chart.bars(), &frames, 2));
        session.resumed()
    }
}

#[test]
fn ticks_of_chart_and_timeframes_resume_and_equal_full_runs() {
    let mut world = World::new(200);
    let mut session = Session::new(FRAMED, &[]).unwrap();
    world.check(&mut session, FRAMED);
    for k in 0..40 {
        match k % 3 {
            0 => world.chart.tick(k),
            1 => world.four.tick(k),
            _ => world.quarter.tick(k),
        }
        assert!(world.check(&mut session, FRAMED), "tick {k}");
    }
}

#[test]
fn a_closed_chart_bar_reading_the_newest_row_sees_it_change() {
    let mut world = World::new(200);
    // No forming four-hour bar yet: the newest row is read by closed chart bars.
    world.four = made(MONDAY, 4.0 * HOUR, 49);
    let mut session = Session::new(FRAMED, &[]).unwrap();
    world.check(&mut session, FRAMED);
    world.four.tick(0);
    assert!(!world.check(&mut session, FRAMED), "a closed bar reads it: run whole");
}

#[test]
fn time_moving_into_a_new_period_with_the_same_data() {
    let mut world = World::new(200);
    let mut session = Session::new(FRAMED, &[]).unwrap();
    world.check(&mut session, FRAMED);
    for step in [60_000.0, 0.2 * HOUR, 0.25 * HOUR, HOUR, 3.0 * HOUR, -5.0 * HOUR] {
        world.now += step;
        world.check(&mut session, FRAMED);
        world.check(&mut session, FRAMED);
    }
}

#[test]
fn a_timeframe_closing_a_candle_gives_the_same_as_a_full_run() {
    let mut world = World::new(200);
    let mut session = Session::new(FRAMED, &[]).unwrap();
    world.check(&mut session, FRAMED);
    let longer = made(MONDAY, 0.25 * HOUR, world.quarter.time.len() + 1);
    world.quarter = longer;
    world.now += 0.25 * HOUR;
    world.check(&mut session, FRAMED);
    world.quarter.tick(2);
    assert!(world.check(&mut session, FRAMED), "and ticks on from there");
}

/// A small generator of its own, so the walk is the same every time.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

#[test]
fn random_sequences_equal_full_runs() {
    let src = format!("{BUSY}\nfn f() {{\n  return ema(close, 5), time\n}}\na, b = timeframe(\"4h\", f())\nc, d = timeframe(\"15m\", f(), forming = true)\nplot(a, \"FA\")\nplot(c, \"FC\")");
    for seed in [1u64, 20261210, 0x9e37_79b9] {
        let mut rng = Rng(seed);
        let mut world = World::new(80);
        let mut session = Session::new(&src, &[]).unwrap();
        let mut resumed = 0;
        for step in 0..150 {
            match rng.below(12) {
                0..=2 => world.chart.tick(step),
                3 => world.four.tick(step),
                4 | 5 => world.quarter.tick(step),
                6 => {
                    let n = world.chart.time.len() + 1;
                    let ticked = world.chart.close[n - 2];
                    world.chart = made(MONDAY, HOUR, n);
                    world.chart.close[n - 2] = ticked;
                }
                7 => {
                    let n = world.quarter.time.len() + 1;
                    world.quarter = made(MONDAY, 0.25 * HOUR, n);
                }
                8 => {
                    // The exchange's own copy of a closed bar, a little off what streamed.
                    let i = rng.below(world.four.close.len() as u64 - 1) as usize;
                    world.four.close[i] += 0.01;
                }
                9 => world.now += rng.below(5) as f64 * 0.2 * HOUR,
                10 => world.forming = !world.forming,
                _ => {
                    if world.quarter.time.len() > 40 {
                        let drop = |v: &mut Vec<f64>| {
                            v.remove(0);
                        };
                        let q = &mut world.quarter;
                        [&mut q.time, &mut q.open, &mut q.high, &mut q.low, &mut q.close, &mut q.volume, &mut q.buy].into_iter().for_each(drop);
                    }
                }
            }
            resumed += usize::from(world.check(&mut session, &src));
        }
        assert!(resumed > 50, "seed {seed}: only {resumed} of 150 went on from before");
    }
}

#[test]
fn wavetrend_ticks_equal_full_runs() {
    let src = include_str!("../sources/wavetrendmtf.frost");
    let mut world = World::new(400);
    let mut session = Session::new(src, &[]).unwrap();
    world.check(&mut session, src);
    for k in 0..30 {
        match k % 3 {
            0 => world.chart.tick(k),
            1 => world.four.tick(k),
            _ => world.quarter.tick(k),
        }
        assert!(world.check(&mut session, src), "tick {k}");
    }
}

#[test]
fn a_timeframes_steps_pushing_past_the_limit_err_where_a_full_run_would() {
    // The four-hour bar forming takes long once its close is past 1000: what follows then runs out.
    let src = "fn f() {\n  total = 0\n  for i = 1 to (close > 1000 ? 4000 : 2) {\n    for j = 1 to 4000 {\n      total = total + 1\n    }\n  }\n  return total\n}\nfn g() {\n  total = 0\n  for i = 1 to 2000 {\n    total = total + 1\n  }\n  return total\n}\nplot(timeframe(\"4h\", f(), forming = true), \"F\")\nplot(timeframe(\"15m\", g()), \"G\")\nheavy = 0\nfor i = 1 to 3000 {\n  heavy = heavy + 1\n}\nplot(heavy, \"H\")";
    let mut world = World::new(200);
    let mut session = Session::new(src, &[]).unwrap();
    world.check(&mut session, src);
    for push in [1200.0, 0.0] {
        let last = world.four.close.len() - 1;
        world.four.close[last] = push + 100.0;
        world.check(&mut session, src);
    }
}

#[test]
fn a_chart_timeframe_given_as_a_series_after_running_on_the_charts_own_bars() {
    let src = "fn f() {\n  return close\n}\nplot(timeframe(\"1h\", f()), \"A\")";
    let chart = made(MONDAY, HOUR, 50);
    let mut session = Session::new(src, &[]).unwrap();
    let now = MONDAY + 49.5 * HOUR;
    let own = Frames { chart: "1h", now, forming: true, series: &[] };
    same(&session.run(&chart.bars(), &own, 2), &run_frames(src, &[], &chart.bars(), &own, 2));
    // The same bars, now handed in as the 1h series: the newest chart bar reads the last closed one.
    let series = [FrameBars { timeframe: "1h", time: &chart.time, open: &chart.open, high: &chart.high, low: &chart.low, close: &chart.close, volume: &chart.volume, buy: &chart.buy }];
    let given = Frames { chart: "1h", now, forming: true, series: &series };
    same(&session.run(&chart.bars(), &given, 2), &run_frames(src, &[], &chart.bars(), &given, 2));
    same(&session.run(&chart.bars(), &own, 2), &run_frames(src, &[], &chart.bars(), &own, 2));
}

#[test]
fn a_column_ending_early_still_shows_a_closed_bar_changing() {
    let src = "plot(cum(delta()), \"D\")";
    let mut chart = made(MONDAY, HOUR, 50);
    chart.buy.pop();
    let mut session = Session::new(src, &[]).unwrap();
    same(&session.run(&chart.bars(), &Frames::NONE, 2), &full(src, &chart.bars()));
    // The last value it holds is a closed bar's.
    chart.buy[48] += 1.0;
    same(&session.run(&chart.bars(), &Frames::NONE, 2), &full(src, &chart.bars()));
    assert!(!session.resumed());
}

#[test]
fn its_size_counts_what_each_timeframe_keeps() {
    let src = "fn f() {\n  return close, high, low, volume\n}\na, b, c, d = timeframe(\"4h\", f())\ne, g, h, i = timeframe(\"15m\", f())\nplot(a + e, \"A\")";
    let world = World::new(2_000);
    let mut session = Session::new(src, &[]).unwrap();
    world.check(&mut session, src);
    // At the least: each call's rows (7 columns), its values (4 here) kept by the call and
    // again by the chart's machine, and so the places of 2000 chart bars for each of two calls.
    let rows = world.four.time.len() + world.quarter.time.len().min(MAX_FRAME_BARS);
    let least = rows * (7 + 4 + 4) * 8 + 2 * 2 * 2_000 * std::mem::size_of::<Option<usize>>();
    assert!(session.bytes() >= least, "{} bytes, {least} at the least, for {rows} rows", session.bytes());
}
