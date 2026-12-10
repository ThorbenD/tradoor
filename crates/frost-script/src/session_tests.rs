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
