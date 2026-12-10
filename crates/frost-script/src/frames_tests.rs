//! `timeframe(…)`: a function of the script's run on another timeframe's bars.
use super::*;

const HOUR: f64 = 3_600_000.0;
/// 2026-01-05 00:00 UTC, a Monday.
const MONDAY: f64 = 1_767_571_200_000.0;

/// Bars of `every` ms from `from`, `close` each one's place among them.
struct Made {
    time: Vec<f64>,
    close: Vec<f64>,
    high: Vec<f64>,
    low: Vec<f64>,
    volume: Vec<f64>,
}

fn made(from: f64, every: f64, n: usize) -> Made {
    let close: Vec<f64> = (0..n).map(|i| i as f64).collect();
    Made { time: (0..n).map(|i| from + i as f64 * every).collect(), high: close.iter().map(|c| c + 1.0).collect(), low: close.iter().map(|c| c - 1.0).collect(), volume: vec![10.0; n], close }
}

impl Made {
    fn bars(&self) -> Bars<'_> {
        Bars { time: &self.time, open: &self.close, high: &self.high, low: &self.low, close: &self.close, volume: &self.volume, buy: &[], others: &[] }
    }

    fn frame<'a>(&'a self, timeframe: &'a str) -> FrameBars<'a> {
        FrameBars { timeframe, time: &self.time, open: &self.close, high: &self.high, low: &self.low, close: &self.close, volume: &self.volume, buy: &[] }
    }
}

fn ran(src: &str, chart: &Made, tf: &str, series: &[FrameBars], now: f64, forming: bool) -> Output {
    run_frames(src, &[], &chart.bars(), &Frames { chart: tf, now, forming, series }, 2).unwrap_or_else(|e| panic!("{src}: {e}"))
}

fn plotted(out: &Output, title: &str) -> Vec<f64> {
    out.plots.iter().find(|p| p.title == title).unwrap_or_else(|| panic!("no plot {title}")).values.clone()
}

/// Equal, a missing value to a missing value.
#[track_caller]
fn same(got: &[f64], want: &[f64]) {
    assert!(got.len() == want.len() && got.iter().zip(want).all(|(g, w)| g == w || (g.is_nan() && w.is_nan())), "got {got:?}, want {want:?}");
}

const NA: f64 = f64::NAN;
const SRC: &str = "fn f() {\n return close, time\n}\nc, t = timeframe(\"4h\", f())\nplot(c, \"C\")\nplot(t, \"T\")";

#[test]
fn a_higher_timeframe_gives_the_last_closed_bar_at_each_chart_bar() {
    let (chart, four) = (made(MONDAY, HOUR, 12), made(MONDAY, 4.0 * HOUR, 3));
    let out = ran(SRC, &chart, "1h", &[four.frame("4h")], f64::INFINITY, false);
    same(&plotted(&out, "C"), &[NA, NA, NA, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 2.0]);
    assert_eq!(plotted(&out, "T")[7], MONDAY + 4.0 * HOUR, "time is the timeframe bar's open");
    assert_eq!(out.frames, ["4h"], "still read: the caller keeps it");
    assert!(out.late.is_empty());
}

#[test]
fn a_timeframe_not_given_is_asked_for_and_reads_na() {
    let chart = made(MONDAY, HOUR, 12);
    let out = run(SRC, &[], &chart.bars(), 2).unwrap();
    assert_eq!(out.frames, ["4h"]);
    assert!(plotted(&out, "C").iter().all(|v| v.is_nan()));
}

#[test]
fn the_charts_own_timeframe_needs_no_series_and_equals_a_direct_call() {
    let chart = made(MONDAY, HOUR, 12);
    let src = "fn e() {\n return ema(close, 3)\n}\nplot(timeframe(\"1h\", e()), \"A\")\nplot(ema(close, 3), \"B\")";
    let out = ran(src, &chart, "1h", &[], f64::INFINITY, false);
    same(&plotted(&out, "A"), &plotted(&out, "B"));
    assert!(out.frames.is_empty());
}

#[test]
fn state_and_windows_inside_count_the_timeframes_bars() {
    let (chart, four) = (made(MONDAY, HOUR, 12), made(MONDAY, 4.0 * HOUR, 3));
    let src = "fn f(len) {\n state n = 0\n n = n + 1\n return n, sma(close, len), close[1], bar\n}\nn, m, back, i = timeframe(\"4h\", f(2))\nplot(n, \"N\")\nplot(m, \"M\")\nplot(back, \"B\")\nplot(i, \"I\")";
    let out = ran(src, &chart, "1h", &[four.frame("4h")], f64::INFINITY, false);
    assert_eq!([plotted(&out, "N")[11], plotted(&out, "M")[11], plotted(&out, "B")[11], plotted(&out, "I")[11]], [3.0, 1.5, 1.0, 2.0]);
}

#[test]
fn a_function_inside_reads_settings_and_calls_others() {
    let (chart, four) = (made(MONDAY, HOUR, 12), made(MONDAY, 4.0 * HOUR, 3));
    let src = "input add = 100 \"Add\"\nfn g(x) {\n return x + add\n}\nfn f() {\n return g(close)\n}\nplot(timeframe(\"4h\", f()), \"C\")";
    let out = ran(src, &chart, "1h", &[four.frame("4h")], f64::INFINITY, false);
    assert_eq!(plotted(&out, "C")[11], 102.0);
}

#[test]
fn a_short_history_starts_later_without_error() {
    let (chart, third) = (made(MONDAY, HOUR, 12), made(MONDAY + 8.0 * HOUR, 4.0 * HOUR, 1));
    let out = ran(SRC, &chart, "1h", &[third.frame("4h")], f64::INFINITY, false);
    let c = plotted(&out, "C");
    assert!(c[..11].iter().all(|v| v.is_nan()) && c[11] == 0.0, "{c:?}");
}

#[test]
fn what_a_function_may_not_do_says_so() {
    let fails = |body: &str, says: &str| {
        let src = format!("fn f() {{\n {body}\n}}\nplot(timeframe(\"4h\", f()), \"x\")");
        let e = describe(&src).expect_err(&src);
        assert!(e.message.contains(says), "{src}: {e}");
    };
    fails("plot(close, \"y\")\n return 1", "outside if, for, while and functions");
    fails("line(0, 0, 1, 1)\n return 1", "not used inside timeframe");
    fails("cell(0, 0, \"a\")\n return 1", "not used inside timeframe");
    fails("long(true)\n return 1", "not used inside timeframe");
    fails("return close(\"bybit-perp\")", "not used inside timeframe");
    fails("return timeframe(\"1d\", f())", "inside timeframe");
    fails("return \"a text\"", "numbers");
    let check = |src: &str, says: &str| {
        let e = describe(src).expect_err(src);
        assert!(e.message.contains(says), "{src}: {e}");
    };
    check("fn f() {\n return 1\n}\nx = timeframe(\"4x\", f())", "takes a timeframe");
    check("fn f() {\n return 1\n}\nx = timeframe(\"15s\", f())", "takes a timeframe");
    check("fn f(a) {\n return a\n}\nx = timeframe(\"4h\", f(close))", "settings and numbers");
    check("y = close\nfn f() {\n return y\n}\nx = timeframe(\"4h\", f())", "not known");
    check("x = timeframe(\"4h\", close)", "a function of the script's");
    let nine: String = ["1m", "5m", "15m", "30m", "1h", "2h", "4h", "1d", "1w"].iter().enumerate().map(|(i, tf)| format!("x{i} = timeframe(\"{tf}\", f())\n")).collect();
    check(&format!("fn f() {{\n return 1\n}}\n{nine}"), "8 timeframes");
}

#[test]
fn a_scripts_own_timeframe_function_and_variable_still_work() {
    let chart = made(MONDAY, HOUR, 3);
    let own = run("fn timeframe(a, b) {\n return b\n}\nplot(timeframe(1, 2), \"x\")", &[], &chart.bars(), 2).unwrap();
    assert_eq!(plotted(&own, "x"), [2.0; 3]);
    let named = run("timeframe = 3\nplot(timeframe, \"y\")", &[], &chart.bars(), 2).unwrap();
    assert_eq!(plotted(&named, "y"), [3.0; 3]);
    assert!(named.frames.is_empty());
}

#[test]
fn steps_inside_count_against_the_budget() {
    let (chart, many) = (made(MONDAY, HOUR, 4), made(MONDAY - 5000.0 * 4.0 * HOUR, 4.0 * HOUR, 5000));
    let src = "fn f() {\n s = 0\n for i = 1 to 9000 {\n  s = s + i\n }\n return s\n}\nplot(timeframe(\"4h\", f()), \"x\")";
    let e = run_frames(src, &[], &chart.bars(), &Frames { chart: "1h", now: f64::INFINITY, forming: false, series: &[many.frame("4h")] }, 2).expect_err("too long");
    assert!(e.message.contains("too long"), "{e}");
}
