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

const BOTH: &str = "fn f() {\n return close\n}\nplot(timeframe(\"4h\", f()), \"Closed\")\nplot(timeframe(\"4h\", f(), forming = true), \"Forming\")";

#[test]
fn forming_reads_the_running_bar_on_the_newest_chart_bar_only() {
    let (chart, four) = (made(MONDAY, HOUR, 10), made(MONDAY, 4.0 * HOUR, 3));
    let out = ran(BOTH, &chart, "1h", &[four.frame("4h")], MONDAY + 9.5 * HOUR, true);
    let (closed, forming) = (plotted(&out, "Closed"), plotted(&out, "Forming"));
    assert_eq!((closed[9], forming[9]), (1.0, 2.0));
    same(&forming[..9], &closed[..9]);
}

#[test]
fn without_forming_the_live_bar_does_not_see_a_bar_ending_in_the_future() {
    // 11:30: the chart's 11:00 bar and the 08:00 four-hour bar both end at 12:00.
    let (chart, four) = (made(MONDAY, HOUR, 12), made(MONDAY, 4.0 * HOUR, 3));
    let out = ran(BOTH, &chart, "1h", &[four.frame("4h")], MONDAY + 11.5 * HOUR, true);
    assert_eq!((plotted(&out, "Closed")[11], plotted(&out, "Forming")[11]), (1.0, 2.0));
}

#[test]
fn forming_is_ignored_where_the_caller_says_so() {
    let (chart, four) = (made(MONDAY, HOUR, 10), made(MONDAY, 4.0 * HOUR, 3));
    let out = ran(BOTH, &chart, "1h", &[four.frame("4h")], MONDAY + 9.5 * HOUR, false);
    same(&plotted(&out, "Forming"), &plotted(&out, "Closed"));
}

#[test]
fn a_bar_due_but_not_delivered_reads_na_and_is_noted_late() {
    let (chart, two) = (made(MONDAY, HOUR, 12), made(MONDAY, 4.0 * HOUR, 2));
    let out = ran(SRC, &chart, "1h", &[two.frame("4h")], MONDAY + 12.0 * HOUR, false);
    let c = plotted(&out, "C");
    assert!(c[10] == 1.0 && c[11].is_nan(), "{c:?}");
    assert_eq!(out.late, ["4h"]);
}

#[test]
fn a_running_bar_not_delivered_reads_na_and_is_noted_late() {
    let (chart, two) = (made(MONDAY, HOUR, 10), made(MONDAY, 4.0 * HOUR, 2));
    let out = ran(BOTH, &chart, "1h", &[two.frame("4h")], MONDAY + 9.5 * HOUR, true);
    assert!(plotted(&out, "Forming")[9].is_nan());
    assert_eq!(out.late, ["4h"]);
}

#[test]
fn a_gap_inside_the_series_keeps_the_bar_before() {
    let chart = made(MONDAY, HOUR, 12);
    let mut four = made(MONDAY, 8.0 * HOUR, 2);
    four.close = vec![0.0, 2.0];
    let out = ran(SRC, &chart, "1h", &[four.frame("4h")], f64::INFINITY, false);
    same(&plotted(&out, "C")[3..11], &[0.0; 8]);
}

#[test]
fn no_value_changes_when_more_bars_arrive() {
    let src = "fn f() {\n return ema(close, 3), close\n}\na, b = timeframe(\"4h\", f())\nplot(a, \"A\")\nplot(b, \"B\")";
    let (chart, four) = (made(MONDAY, HOUR, 48), made(MONDAY, 4.0 * HOUR, 12));
    let whole = ran(src, &chart, "1h", &[four.frame("4h")], f64::INFINITY, false);
    for n in 1..=48 {
        // As it stood when chart bar n - 1 closed: the four-hour bars begun by then.
        let cut = made(MONDAY, HOUR, n);
        let four = made(MONDAY, 4.0 * HOUR, n.div_ceil(4));
        let then = ran(src, &cut, "1h", &[four.frame("4h")], MONDAY + n as f64 * HOUR, false);
        same(&plotted(&then, "A"), &plotted(&whole, "A")[..n]);
        same(&plotted(&then, "B"), &plotted(&whole, "B")[..n]);
    }
}

#[test]
fn months_on_weeks_and_two_hours_on_three_follow_close_times() {
    const DAY: f64 = 24.0 * HOUR;
    let src = "fn f() {\n return close\n}\nplot(timeframe(\"1M\", f()), \"M\")";
    // Weeks from Monday 2026-01-05; January 2026 begins 4 days before it, February 27 days after.
    let chart = made(MONDAY, 7.0 * DAY, 5);
    let months = Made { time: vec![MONDAY - 4.0 * DAY, MONDAY + 27.0 * DAY], ..made(0.0, 0.0, 2) };
    let out = ran(src, &chart, "1w", &[months.frame("1M")], f64::INFINITY, false);
    same(&plotted(&out, "M"), &[NA, NA, NA, 0.0, 0.0]);

    let src = "fn f() {\n return close\n}\nplot(timeframe(\"2h\", f()), \"H\")";
    let (chart, two) = (made(MONDAY, 3.0 * HOUR, 2), made(MONDAY, 2.0 * HOUR, 3));
    let out = ran(src, &chart, "3h", &[two.frame("2h")], f64::INFINITY, false);
    same(&plotted(&out, "H"), &[0.0, 2.0]);
}

#[test]
fn reads_timeframes_sees_calls_not_names_or_comments() {
    assert!(reads_timeframes(SRC));
    assert!(reads_timeframes("x = timeframe (\"1d\", f())"));
    assert!(!reads_timeframes("timeframe = 1\nplot(timeframe)"));
    assert!(!reads_timeframes("// timeframe(\"1d\", f())\nplot(close, \"timeframe(\")"));
    assert!(!reads_timeframes("fn timeframe(a) {\n return a\n}\nplot(timeframe(1))"));
    assert!(!reads_timeframes("\"unclosed"));
}

#[test]
fn a_backtest_and_a_server_alert_refuse_timeframes() {
    let chart = made(MONDAY, HOUR, 12);
    let src = "fn f() {\n return close\n}\nx = timeframe(\"4h\", f())\nlong(x > 0)\nalert(x > 0, \"a\")";
    let bars = chart.bars();
    let e = backtest(src, &[], &bars, 2, Settings::default(), Inner { time: &[], open: &[], high: &[], low: &[], close: &[] }, Funding { time: &[], rate: &[] }).expect_err("refused");
    assert!(e.message.contains("the strategy tester does not run timeframe(…) yet"), "{e}");
    let e = run_alerts(src, &[], &bars, 2, ALERT_STEPS).expect_err("refused");
    assert!(e.message.contains("timeframe(…) runs in the page only"), "{e}");
}

#[test]
fn on_price_marks_lines_and_labels() {
    let chart = made(MONDAY, HOUR, 3);
    let src = "pane own\nif islast {\n line(0, 1, 1, 2, on_price = true)\n label(1, 2, \"a\", on_price = true)\n line(0, 1, 1, 2)\n label(1, 2, \"b\")\n}";
    let out = run(src, &[], &chart.bars(), 2).unwrap();
    assert_eq!(out.lines.iter().map(|l| l.on_price).collect::<Vec<_>>(), [true, false]);
    assert_eq!(out.labels.iter().map(|l| l.on_price).collect::<Vec<_>>(), [true, false]);
}

#[test]
fn the_references_example_runs() {
    let page = include_str!("../../../web/public/doc.html");
    let from = page.find("<h2 id=\"timeframes\">").expect("the section");
    let code = &page[from..];
    let code = &code[code.find("<pre><code>").expect("an example") + 11..code.find("</code></pre>").expect("its end")];
    let d = describe(code).unwrap_or_else(|e| panic!("{e}\n{code}"));
    assert!(d.own_pane);
}

#[test]
fn a_bar_just_closed_and_missing_behind_the_running_one_reads_na_and_is_late() {
    // 12:00:30: the 08:00 bar is not in yet, the 12:00 one already streams.
    let chart = made(MONDAY, HOUR, 13);
    let mut four = made(MONDAY, 4.0 * HOUR, 3);
    four.time = vec![MONDAY, MONDAY + 4.0 * HOUR, MONDAY + 12.0 * HOUR];
    let out = ran(SRC, &chart, "1h", &[four.frame("4h")], MONDAY + 12.0 * HOUR + 30_000.0, true);
    same(&plotted(&out, "C")[8..], &[1.0, 1.0, 1.0, NA, NA]);
    assert_eq!(out.late, ["4h"]);
}

#[test]
fn the_charts_own_timeframe_on_the_live_bar_equals_a_direct_call_too() {
    let chart = made(MONDAY, HOUR, 12);
    let src = "fn f() {\n return close\n}\nplot(timeframe(\"1h\", f()), \"A\")\nplot(close, \"B\")";
    let out = ran(src, &chart, "1h", &[], MONDAY + 11.5 * HOUR, true);
    same(&plotted(&out, "A"), &plotted(&out, "B"));
}

#[test]
fn a_timeframe_switched_off_reads_na_and_asks_for_nothing() {
    let chart = made(MONDAY, HOUR, 3);
    let src = "fn f() {\n return close, time\n}\na, b = timeframe(\"\", f())\nplot(a, \"A\")\nplot(b, \"B\")";
    let out = run(src, &[], &chart.bars(), 2).unwrap();
    assert!(plotted(&out, "A").iter().chain(&plotted(&out, "B")).all(|v| v.is_nan()));
    assert!(out.frames.is_empty() && out.late.is_empty());
    // Switched off, it is none of the eight a script may read.
    let eight: String = ["1m", "5m", "15m", "30m", "1h", "2h", "4h", "1d", ""].iter().enumerate().map(|(i, tf)| format!("x{i} = timeframe(\"{tf}\", g())\n")).collect();
    describe(&format!("fn g() {{\n return 1\n}}\n{eight}")).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_table_may_stand_on_the_candles() {
    let chart = made(MONDAY, HOUR, 3);
    let table = |first: &str| run(&format!("pane own\n{first}\ncell(0, 0, \"x\")"), &[], &chart.bars(), 2).unwrap().table.expect("a table");
    assert!(table("table(\"top right\", on_price = true)").on_price);
    assert!(!table("table(\"top right\", on_price = false)").on_price);
    assert!(!table("table(\"bottom left\")").on_price);
}

#[test]
fn history_limits_a_script_to_its_newest_bars() {
    let chart = made(MONDAY, HOUR, 30);
    let src = "history(10)\nstate n = 0\nn = n + 1\nplot(close, \"C\")\nplot(n, \"N\")\nplot(bar, \"B\")\nplot(isfirst ? 1 : 0, \"F\")\nplot(close[1], \"P\")";
    let out = run(src, &[], &chart.bars(), 2).unwrap();
    let c = plotted(&out, "C");
    assert!(c[..20].iter().all(|v| v.is_nan()) && c[20] == 20.0 && c[29] == 29.0, "{c:?}");
    assert_eq!((plotted(&out, "N")[29], plotted(&out, "B")[29]), (10.0, 29.0), "state from there, bar as the chart counts");
    assert_eq!((plotted(&out, "F")[20], plotted(&out, "F")[21]), (1.0, 0.0));
    assert_eq!(plotted(&out, "P")[20], 19.0, "the chart's own values before it are still read");
    // A chart shorter than that is run whole.
    let short = made(MONDAY, HOUR, 5);
    assert_eq!(plotted(&run(src, &[], &short.bars(), 2).unwrap(), "N")[4], 5.0);
}

#[test]
fn history_limits_each_timeframes_bars_too() {
    let (chart, four) = (made(MONDAY, HOUR, 12), made(MONDAY, 4.0 * HOUR, 3));
    let src = "history(100, 2)\nfn f() {\n state n = 0\n n = n + 1\n return n, bar\n}\nn, b = timeframe(\"4h\", f())\nplot(n, \"N\")\nplot(b, \"B\")\nplot(timeframe(\"1h\", f2()), \"Own\")\nfn f2() {\n state n = 0\n n = n + 1\n return n\n}";
    let out = ran(src, &chart, "1h", &[four.frame("4h")], f64::INFINITY, false);
    assert_eq!((plotted(&out, "N")[11], plotted(&out, "B")[11]), (2.0, 1.0));
    let own = plotted(&out, "Own");
    assert!(own[..10].iter().all(|v| v.is_nan()) && own[10] == 1.0 && own[11] == 2.0, "{own:?}");
}

#[test]
fn a_scripts_own_history_function_still_works_and_history_says_what_it_takes() {
    let chart = made(MONDAY, HOUR, 3);
    let own = run("fn history(x) {\n return x\n}\nplot(history(2), \"x\")", &[], &chart.bars(), 2).unwrap();
    assert_eq!(plotted(&own, "x"), [2.0; 3]);
    for src in ["history(close)", "history(0)", "if close > 0 {\n history(10)\n}"] {
        assert!(describe(src).is_err(), "{src}");
    }
}

#[test]
fn settings_carry_their_tab_section_and_hint() {
    let src = "tab(\"A\")\nsection(\"S\")\ninput x = 1 \"X\" hint \"why\"\ninput y = true\ntab(\"B\")\ninput z = 2 min 0 max 9 \"Z\"\nsection(\"T\")\ninput w = #ffffff hint \"colour\" \"W\"\nplot(close, \"C\")";
    let got: Vec<(String, String, String, String)> = describe(src).unwrap_or_else(|e| panic!("{e}")).inputs.into_iter().map(|i| (i.name, i.tab, i.section, i.hint)).collect();
    let s = String::from;
    assert_eq!(got, [(s("x"), s("A"), s("S"), s("why")), (s("y"), s("A"), s("S"), s("")), (s("z"), s("B"), s(""), s("")), (s("w"), s("B"), s("T"), s("colour"))]);
}

#[test]
fn a_scripts_own_tab_and_section_still_work() {
    let chart = made(MONDAY, HOUR, 3);
    let out = run("section = 3\nplot(tab(section), \"x\")\nfn tab(a) {\n return a + 1\n}", &[], &chart.bars(), 2).unwrap();
    assert_eq!(plotted(&out, "x"), [4.0; 3]);
    for src in ["tab(close)", "if close > 0 {\n section(\"a\")\n}", "tab()"] {
        assert!(describe(src).is_err(), "{src}");
    }
}

#[test]
fn plots_and_hlines_may_stay_out_of_the_legend() {
    let chart = made(MONDAY, HOUR, 3);
    let out = run("plot(close, \"A\")\nplot(close, \"B\", legend = false)\nhline(1, \"C\", legend = false)\nhline(2, \"D\")", &[], &chart.bars(), 2).unwrap();
    assert_eq!(out.quiet, [1, 2]);
}

#[test]
fn a_table_takes_a_text_size() {
    let chart = made(MONDAY, HOUR, 3);
    let size = |first: &str| run(&format!("{first}\ncell(0, 0, \"x\")"), &[], &chart.bars(), 2).unwrap().table.expect("a table").size;
    assert_eq!(size("table(\"top right\")"), None);
    assert_eq!(size("table(\"top right\", size = small)"), Some(0));
    assert_eq!(size("input s = \"large\" from \"small\", \"normal\", \"large\"\ntable(\"top right\", size = s, on_price = true)"), Some(2));
}
