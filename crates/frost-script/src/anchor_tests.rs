//! Anchor Levels against the owner's screenshot of the reference (testdata/anchor_reference.csv), and
//! on Binance spot hours (testdata/btcusdt_pvsra_1h.csv) where more than one picture is needed.

use crate::*;

const SOURCE: &str = include_str!("../sources/anchorlevels.frost");
const HOUR: f64 = 3_600_000.0;

#[derive(Clone, Default)]
struct Made {
    time: Vec<f64>,
    open: Vec<f64>,
    high: Vec<f64>,
    low: Vec<f64>,
    close: Vec<f64>,
    volume: Vec<f64>,
    buy: Vec<f64>,
}

impl Made {
    fn bars(&self) -> Bars<'_> {
        Bars { time: &self.time, open: &self.open, high: &self.high, low: &self.low, close: &self.close, volume: &self.volume, buy: &self.buy, others: &[] }
    }

    fn frame<'a>(&'a self, timeframe: &'a str) -> FrameBars<'a> {
        FrameBars { timeframe, time: &self.time, open: &self.open, high: &self.high, low: &self.low, close: &self.close, volume: &self.volume, buy: &self.buy }
    }

    fn push(&mut self, v: [f64; 7]) {
        for (column, v) in [&mut self.time, &mut self.open, &mut self.high, &mut self.low, &mut self.close, &mut self.volume, &mut self.buy].into_iter().zip(v) {
            column.push(v);
        }
    }

    fn span(&self, from: usize, to: usize) -> Made {
        let cut = |v: &Vec<f64>| v[from..to].to_vec();
        Made { time: cut(&self.time), open: cut(&self.open), high: cut(&self.high), low: cut(&self.low), close: cut(&self.close), volume: cut(&self.volume), buy: cut(&self.buy) }
    }

    /// Folded into bars `every` long, the first opening `shift` after a whole one.
    fn folded(&self, every: f64, shift: f64) -> Made {
        let mut out = Made::default();
        for i in 0..self.time.len() {
            let start = ((self.time[i] - shift) / every).floor() * every + shift;
            if out.time.last() == Some(&start) {
                let k = out.time.len() - 1;
                out.high[k] = out.high[k].max(self.high[i]);
                out.low[k] = out.low[k].min(self.low[i]);
                out.close[k] = self.close[i];
                out.volume[k] += self.volume[i];
                out.buy[k] += self.buy[i];
            } else {
                out.push([start, self.open[i], self.high[i], self.low[i], self.close[i], self.volume[i], self.buy[i]]);
            }
        }
        out
    }
}

fn read(csv: &str) -> Made {
    let mut made = Made::default();
    for line in csv.lines().skip(1) {
        let v: Vec<f64> = line.split(',').map(|x| x.parse().expect("a number")).collect();
        made.push([v[0], v[1], v[2], v[3], v[4], v[5], v[6]]);
    }
    made
}

fn four() -> Made {
    read(include_str!("../testdata/btcusdt_anchor_4h.csv"))
}

fn hours() -> Made {
    read(include_str!("../testdata/btcusdt_pvsra_1h.csv"))
}

fn reference(name: &str) -> (f64, f64) {
    let line = include_str!("../testdata/anchor_reference.csv").lines().find(|l| l.split(',').next() == Some(name)).unwrap_or_else(|| panic!("{name}"));
    let f: Vec<&str> = line.split(',').collect();
    (f[1].parse().unwrap(), f[2].parse().unwrap())
}

fn settings(set: &[(&str, f64)]) -> Vec<f64> {
    let inputs = describe(SOURCE).unwrap_or_else(|e| panic!("{e}")).inputs;
    let mut values: Vec<f64> = inputs.iter().map(|i| i.value).collect();
    for (name, value) in set {
        let at = inputs.iter().position(|i| i.name == *name).unwrap_or_else(|| panic!("no setting {name}"));
        values[at] = *value;
    }
    values
}

/// `chart` with the hours and weeks a host gives beside it, made from `all` up to the chart's end.
fn hosted(chart: &Made, tf: &str, all: &Made, set: &[(&str, f64)]) -> Output {
    let n = all.time.iter().take_while(|&&t| t <= *chart.time.last().unwrap()).count();
    let held = all.span(0, n);
    // Weeks open on Monday; 1 January 1970 was a Thursday.
    let weeks = held.folded(168.0 * HOUR, 96.0 * HOUR);
    let series = [held.frame("1h"), weeks.frame("1w")];
    run_frames(SOURCE, &settings(set), &chart.bars(), &Frames { chart: tf, now: f64::INFINITY, forming: true, series: &series }, 1).unwrap_or_else(|e| panic!("{e}"))
}

/// The 4h reference chart.
fn ran(set: &[(&str, f64)]) -> Output {
    let made = four();
    hosted(&made, "4h", &made, set)
}

fn values<'a>(out: &'a Output, title: &str) -> &'a [f64] {
    &out.plots.iter().find(|p| p.title == title).unwrap_or_else(|| panic!("no plot {title}")).values
}

fn newest(out: &Output, title: &str) -> f64 {
    *values(out, title).last().expect("bars")
}

const SWING: u32 = 0xb2b5_beff;

#[test]
fn period_vwaps_match_the_reference() {
    let out = ran(&[]);
    for (title, name) in [("Day VWAP", "vwap_d"), ("Week VWAP", "vwap_w"), ("Month VWAP", "vwap_m")] {
        assert!((newest(&out, title) - reference(name).1).abs() < 1.0, "{title}: {} against {}", newest(&out, title), reference(name).1);
        assert!(out.priced.contains(&out.plots.iter().position(|p| p.title == title).unwrap()), "{title} on the candles");
    }
}

/// The swing VWAP's lines: where each begins and what it reads at its end, by beginning.
fn swings(out: &Output, made: &Made) -> Vec<(f64, f64)> {
    let lines: Vec<_> = out.lines.iter().filter(|l| l.color == SWING && l.on_price).collect();
    let mut found = Vec::new();
    // A line is a chain of pieces: one begins where no other ends.
    for l in &lines {
        if lines.iter().any(|o| o.x2 == l.x1 && o.y2 == l.y1) {
            continue;
        }
        let mut at = *l;
        while let Some(next) = lines.iter().find(|o| o.x1 == at.x2 && o.y1 == at.y2 && o.x2 > o.x1) {
            at = next;
        }
        found.push((made.time[l.x1 as usize], at.y2));
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found
}

#[test]
fn swing_vwaps_start_where_the_reference_starts() {
    let (made, out) = (four(), ran(&[]));
    let got = swings(&out, &made);
    let want = [("swing_low_anchor", "swing_vwap_low"), ("swing_high_anchor", "swing_vwap_high")];
    assert_eq!(got.len(), 2, "{got:?}");
    for ((anchor, value), got) in want.iter().zip(&got) {
        assert_eq!(got.0, reference(anchor).0, "{anchor}");
        assert!((got.1 - reference(value).1).abs() < 1.0, "{value}: {} against {}", got.1, reference(value).1);
    }
    assert!(swings(&ran(&[("vwapSwing", 0.0)]), &made).is_empty());
}

#[test]
fn a_chart_of_a_few_hours_still_has_the_weeks_and_all_time_vwaps() {
    // As a 1m chart does: its own bars begin long after the week, the month and the all-time anchors.
    let all = hours();
    let n = all.time.len();
    let (long, short) = (hosted(&all, "1h", &all, &[]), hosted(&all.span(n - 5, n), "1h", &all, &[]));
    for title in ["Day VWAP", "Week VWAP", "Month VWAP", "ATH VWAP", "ATL VWAP"] {
        let (a, b) = (newest(&long, title), newest(&short, title));
        assert!(a.is_finite() && (a - b).abs() < 1e-6 * a, "{title}: {a} against {b}");
    }
}

#[test]
fn without_volume_there_is_no_vwap() {
    let mut made = four();
    made.volume.iter_mut().for_each(|v| *v = 0.0);
    let out = hosted(&made, "4h", &made, &[]);
    for title in ["Day VWAP", "Week VWAP", "Month VWAP", "ATH VWAP", "ATL VWAP"] {
        assert!(values(&out, title).iter().all(|v| v.is_nan()), "{title}");
    }
    assert!(swings(&out, &made).is_empty() && out.labels.iter().all(|l| !l.text.contains("NaN")));
}

#[test]
fn no_vwap_knows_a_later_bar() {
    let made = four();
    let n = made.time.len();
    let early = hosted(&made.span(0, n - 100), "4h", &made, &[]);
    let late = ran(&[]);
    for title in ["Day VWAP", "Week VWAP", "Month VWAP", "ATH VWAP", "ATL VWAP"] {
        let (a, b) = (values(&early, title), values(&late, title));
        let same = |i: usize| (a[i].is_nan() && b[i].is_nan()) || a[i] == b[i];
        assert!((n - 1500..n - 101).all(same), "{title}");
    }
}

/// The lines of a colour on the candles: start time, price.
fn levels(out: &Output, made: &Made, colour: u32) -> Vec<(f64, f64)> {
    let mut found: Vec<(f64, f64)> = out.lines.iter().filter(|l| l.color == colour && l.on_price && l.y1 == l.y2).map(|l| (made.time[l.x1 as usize], l.y1)).collect();
    found.sort_by(|a, b| a.1.total_cmp(&b.1));
    found
}

const FIB: u32 = 0x5cff_d6ff;
const OPEN: u32 = 0x64b5_ffff;

#[test]
fn fib_levels_match_the_reference() {
    let (made, out) = (four(), ran(&[]));
    let got = levels(&out, &made, FIB);
    assert_eq!(got.len(), 2, "{got:?}");
    // The lower is the deeper retracement after a rise.
    for ((start, price), name) in got.iter().zip(["fib786", "fib618"]) {
        assert!((price - reference(name).1).abs() < 1.0, "{name}: {price}");
        assert_eq!(*start, reference("swing_low_anchor").0, "from the older of the two swings");
    }
    assert!(out.labels.iter().any(|l| l.text == ".618") && out.labels.iter().any(|l| l.text == ".786"));
    assert!(levels(&ran(&[("showFib", 0.0)]), &made, FIB).is_empty());
}

#[test]
fn fib_follows_the_direction_of_the_last_move() {
    // A rise to a high, then a fall to a low: the retracements are counted up from the low.
    let mut made = Made::default();
    for i in 0..80 {
        let p: f64 = match i {
            0..=19 => 150.0 - i as f64,
            20..=39 => 130.0 + (i - 19) as f64 * 3.0,
            40..=59 => 190.0 - (i - 39) as f64 * 4.0,
            _ => 110.0 + (i - 59) as f64,
        };
        made.push([i as f64 * 4.0 * HOUR, p, p + 1.0, p - 1.0, p, 10.0, 5.0]);
    }
    let out = hosted(&made, "4h", &made, &[]);
    let got = levels(&out, &made, FIB);
    // High 191 at bar 39, low 109 at bar 59: 0.618 and 0.786 of 82 up from the low.
    assert_eq!(got.len(), 2, "{got:?}");
    assert!((got[0].1 - (109.0 + 0.618 * 82.0)).abs() < 1e-9 && (got[1].1 - (109.0 + 0.786 * 82.0)).abs() < 1e-9, "{got:?}");
}

#[test]
fn emas_match_the_reference() {
    let out = ran(&[]);
    for (title, name) in [("EMA 21", "ema21"), ("EMA 50", "ema50"), ("EMA 200", "ema200")] {
        assert!((newest(&out, title) - reference(name).1).abs() < 1.0, "{title}: {}", newest(&out, title));
    }
    assert!(values(&out, "Own EMA 1").iter().all(|v| v.is_nan()));
    let own = ran(&[("ema1On", 1.0), ("ema1Len", 50.0)]);
    assert_eq!(newest(&own, "Own EMA 1"), newest(&own, "EMA 50"));
}

#[test]
fn the_daily_open_and_each_switch() {
    let (made, out) = (four(), ran(&[]));
    // 11 December 00:00 UTC: its candle's open.
    let day = made.time.iter().position(|&t| t == 1_796_947_200_000.0).expect("the day's first bar");
    assert_eq!(levels(&out, &made, OPEN), [(made.time[day], made.open[day])]);
    assert!(levels(&ran(&[("showDO", 0.0)]), &made, OPEN).is_empty());
    let named = |set: &[(&str, f64)], text: &str| ran(set).labels.iter().any(|l| l.text == text);
    assert!(named(&[], "dO") && !named(&[("doLabel", 0.0)], "dO"));
    assert!(named(&[], "21 EMA") && !named(&[("emaLabels", 0.0)], "21 EMA"));
    assert!(named(&[], "VWAP W") && !named(&[("vwapLabels", 0.0)], "VWAP W"));
    for (setting, title) in [("ema21", "EMA 21"), ("ema50", "EMA 50"), ("ema200", "EMA 200"), ("vwapD", "Day VWAP"), ("vwapAtl", "ATL VWAP")] {
        assert!(values(&ran(&[(setting, 0.0)]), title).iter().all(|v| v.is_nan()), "{setting}");
    }
}

/// The gaps drawn: start time, bottom, top.
fn gaps(out: &Output, made: &Made) -> Vec<(f64, f64, f64)> {
    let mut found: Vec<(f64, f64, f64)> = out.boxes.iter().filter(|b| b.on_price).map(|b| (made.time[b.x1 as usize], b.y1.min(b.y2), b.y1.max(b.y2))).collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found
}

#[test]
fn the_shown_gaps_are_the_references() {
    let (made, out) = (four(), ran(&[]));
    let got = gaps(&out, &made);
    let want = ["fvg_up", "fvg_down"].map(|n| (reference(&format!("{n}_bottom")).0, reference(&format!("{n}_bottom")).1, reference(&format!("{n}_top")).1));
    assert_eq!(got.len(), 2, "{got:?}");
    for (got, want) in got.iter().zip(want) {
        assert_eq!(got.0, want.0);
        assert!((got.1 - want.1).abs() < 0.2 && (got.2 - want.2).abs() < 0.2, "{got:?} against {want:?}");
    }
}

#[test]
fn gap_counts_each_way_are_kept_apart() {
    let made = four();
    let n = |set: &[(&str, f64)]| gaps(&ran(set), &made).len();
    assert_eq!((n(&[("fvgUp", 0.0)]), n(&[("fvgDown", 0.0)]), n(&[("showFvg", 0.0)])), (1, 1, 0));
    assert_eq!(n(&[("fvgUp", 2.0), ("fvgDown", 2.0)]), 4);
}

#[test]
fn a_filled_gap_goes_and_a_part_filled_one_shrinks() {
    // A rising gap between 101 and 109, then a candle down to 105, then one down to 100.
    let bar = |made: &mut Made, h: f64, l: f64| {
        let i = made.time.len() as f64;
        made.push([i * 4.0 * HOUR, l, h, l, h, 10.0, 5.0]);
    };
    let mut made = Made::default();
    bar(&mut made, 101.0, 99.0);
    bar(&mut made, 110.0, 100.0);
    bar(&mut made, 112.0, 109.0);
    let held = |made: &Made| gaps(&hosted(made, "4h", made, &[]), made);
    assert_eq!(held(&made), [(0.0, 101.0, 109.0)]);
    bar(&mut made, 111.0, 105.0);
    assert_eq!(held(&made), [(0.0, 101.0, 105.0)]);
    // Filled to the end; the drop itself leaves a falling gap from the third bar.
    bar(&mut made, 106.0, 100.0);
    assert_eq!(held(&made), [(2.0 * 4.0 * HOUR, 106.0, 109.0)]);
}

#[test]
fn gaps_follow_their_looks() {
    let made = four();
    let last = made.time.len() - 1;
    let out = ran(&[]);
    assert!(out.boxes.iter().all(|b| b.x2 as usize == last), "run to the newest bar");
    assert!(ran(&[("fvgExtend", 0.0)]).boxes.iter().all(|b| b.x2 == b.x1 + 2.0));
    let alpha = |o: &Output| (o.boxes[0].fill & 0xff, o.boxes[0].border & 0xff);
    assert_eq!(alpha(&out), (51, 191), "80% and 25% see-through");
    assert_eq!(alpha(&ran(&[("fvgFill", 0.0), ("fvgBorder", 100.0)])), (255, 0));
}

fn delta(made: &Made, i: usize) -> f64 {
    2.0 * made.buy[i] - made.volume[i]
}

#[test]
fn the_sum_starts_again_each_day_week_or_month() {
    let made = four();
    let n = made.time.len();
    let day = |i: usize| (made.time[i] / (24.0 * HOUR)).floor() as i64;
    let out = ran(&[]);
    assert_eq!(out.overlay, Some((20.0, 5.0)), "a strip in the chart as it comes");
    let sum = values(&out, "CVD");
    let mut total = 0.0;
    for i in n - 400..n {
        total = if day(i) != day(i - 1) { delta(&made, i) } else { total + delta(&made, i) };
        if i > n - 390 {
            assert!((sum[i] - total).abs() < 1e-6, "bar {i}: {} against {total}", sum[i]);
        }
    }
    let never = ran(&[("cvdReset", 3.0)]);
    let starts = (n - 400..n).filter(|&i| (values(&never, "CVD")[i] - delta(&made, i)).abs() < 1e-9).count();
    assert!(starts < 3, "never started again");
}

#[test]
fn candles_run_from_the_sum_before_to_the_sum_after() {
    let out = ran(&[("cvdStyle", 1.0)]);
    let line = ran(&[]);
    let bars = &out.candles.as_ref().expect("candles").bars;
    let sum = values(&line, "CVD");
    let made = four();
    for i in made.time.len() - 100..made.time.len() {
        let [o, h, l, c] = bars[i];
        assert!((c - sum[i]).abs() < 1e-9 && (c - o - delta(&made, i)).abs() < 1e-6 && h == o.max(c) && l == o.min(c), "bar {i}");
    }
    assert!(values(&out, "CVD").iter().all(|v| v.is_nan()), "no line over them");
    assert!(line.candles.as_ref().is_none_or(|c| c.bars.iter().all(|b| b[3].is_nan())));
}

#[test]
fn off_draws_nothing_below_and_takes_no_room() {
    let out = ran(&[("cvdPlace", 2.0)]);
    assert_eq!(out.overlay, Some((0.0, 0.0)));
    for title in ["CVD", "Zero"] {
        assert!(values(&out, title).iter().all(|v| v.is_nan()), "{title}");
    }
    let own = ran(&[("cvdPlace", 1.0)]);
    assert!(own.overlay.is_none() && own.own_pane);
    assert_eq!(ran(&[("cvdHeight", 35.0)]).overlay, Some((35.0, 5.0)));
}

#[test]
fn where_the_cvd_stands_changes_no_level() {
    let priced = |set: &[(&str, f64)]| {
        let out = ran(set);
        let plots: Vec<_> = out.priced.iter().map(|&p| format!("{:?}", out.plots[p].values)).collect();
        (plots, format!("{:?}{:?}{:?}", out.lines, out.boxes, out.labels))
    };
    let usual = priced(&[]);
    assert!(priced(&[("cvdPlace", 1.0)]) == usual && priced(&[("cvdPlace", 2.0)]) == usual && priced(&[("cvdStyle", 1.0)]) == usual);
}

#[test]
fn every_setting_has_its_tab_and_section() {
    let inputs = describe(SOURCE).unwrap_or_else(|e| panic!("{e}")).inputs;
    let mut tabs: Vec<&str> = Vec::new();
    for i in &inputs {
        assert!(!i.tab.is_empty() && !i.section.is_empty(), "{} stands nowhere", i.name);
        if tabs.last() != Some(&i.tab.as_str()) {
            tabs.push(&i.tab);
        }
        assert!(i.label.chars().count() <= 40 && i.hint.chars().count() <= 200, "{}", i.name);
    }
    assert_eq!(tabs, ["VWAP", "Levels", "EMA", "FVG", "CVD"]);
}

#[test]
fn everything_on_keeps_under_the_limits() {
    let all = hours();
    let inputs = describe(SOURCE).unwrap().inputs;
    let mut set: Vec<(&str, f64)> = inputs.iter().filter(|i| i.kind == InputKind::Bool).map(|i| (i.name.as_str(), 1.0)).collect();
    set.extend([("fvgUp", 20.0), ("fvgDown", 20.0), ("cvdStyle", 1.0)]);
    let out = hosted(&all, "1h", &all, &set);
    assert!(out.lines.len() < MAX_LINES && out.labels.len() < MAX_LABELS && out.boxes.len() < MAX_BOXES, "{} lines, {} labels, {} boxes", out.lines.len(), out.labels.len(), out.boxes.len());
    let has = |t: &str| out.labels.iter().any(|l| l.text == t);
    assert!(has("VWAP ATH") && has("dO") && has(".618") && has("200 EMA"));
}

#[test]
fn no_setting_is_dead() {
    let made = four();
    let n = made.time.len();
    let worlds = [made.span(n - 700, n), made.span(n - 2100, n)];
    let inputs = describe(SOURCE).unwrap().inputs;
    let ticked: Vec<(&str, f64)> = inputs.iter().filter(|i| i.kind == InputKind::Bool).map(|i| (i.name.as_str(), 1.0)).collect();
    let text = |w: &Made, set: &[(&str, f64)]| format!("{:?}", hosted(w, "4h", &made, set));
    let mut dead = Vec::new();
    for i in &inputs {
        let tries: Vec<f64> = match i.kind {
            InputKind::Bool => vec![1.0 - i.value],
            InputKind::Choice => (0..i.options.len()).map(|v| v as f64).filter(|v| *v != i.value).collect(),
            InputKind::Colour => vec![f64::from(i.value as u32 ^ 0x00ff_ff00)],
            _ => [i.min, i.max, Some(i.value + 1.0)].into_iter().flatten().filter(|v| *v != i.value).collect(),
        };
        // As it comes, then beside every tick, for what shows only with another.
        let alive = worlds.iter().any(|w| {
            let plain = text(w, &[]);
            tries.iter().any(|&v| text(w, &[(i.name.as_str(), v)]) != plain)
                || {
                    let mut base: Vec<(&str, f64)> = ticked.iter().filter(|(name, _)| *name != i.name).copied().collect();
                    if i.kind == InputKind::Bool {
                        base.push((i.name.as_str(), 1.0));
                    }
                    let before = text(w, &base);
                    tries.iter().any(|&v| {
                        let mut with: Vec<(&str, f64)> = base.iter().filter(|(name, _)| *name != i.name).copied().collect();
                        with.push((i.name.as_str(), if i.kind == InputKind::Bool { 0.0 } else { v }));
                        text(w, &with) != before
                    })
                }
        });
        if !alive {
            dead.push(i.name.clone());
        }
    }
    assert!(dead.is_empty(), "change nothing: {dead:?}");
}

/// The volume-weighted hlc3 of bars `from..=to`.
fn vwap_of(made: &Made, from: usize, to: usize) -> f64 {
    let (mut pv, mut v) = (0.0, 0.0);
    for i in from..=to {
        pv += (made.high[i] + made.low[i] + made.close[i]) / 3.0 * made.volume[i];
        v += made.volume[i];
    }
    pv / v
}

#[test]
fn no_average_is_worked_out_from_part_of_its_period() {
    // As the app gives a chart: its newest 1500 hours, and no more hours than those beside it.
    let all = hours();
    let n = all.time.len();
    for (chart, tf) in [(all.span(n - 1500, n), "1h"), (all.span(n - 3000, n).folded(2.0 * HOUR, 0.0), "2h")] {
        let held = all.span(n - 3000, n);
        let out = hosted(&chart, tf, if tf == "1h" { &chart } else { &held }, &[]);
        for (title, hours_in) in [("Week VWAP", 168.0), ("Month VWAP", 0.0), ("Day VWAP", 24.0)] {
            let values = values(&out, title);
            for i in 0..chart.time.len() {
                if values[i].is_nan() {
                    continue;
                }
                // Where a line stands, it is the whole period's: from the first hour of it in the data.
                let t = chart.time[i];
                let start = if hours_in > 0.0 {
                    let shift = if hours_in == 168.0 { 96.0 * HOUR } else { 0.0 };
                    ((t - shift) / (hours_in * HOUR)).floor() * hours_in * HOUR + shift
                } else {
                    let day = (t / (24.0 * HOUR)).floor() as i64;
                    let mut first = day;
                    while month_of(first - 1) == month_of(day) {
                        first -= 1;
                    }
                    first as f64 * 24.0 * HOUR
                };
                let from = all.time.iter().position(|&x| x >= start).unwrap();
                let upto = all.time.iter().rposition(|&x| x < t + if tf == "1h" { HOUR } else { 2.0 * HOUR }).unwrap();
                let want = vwap_of(&all, from, upto);
                // A 2h chart averages its own bars, a little off the hours'; a part period is off by 1% and more.
                let slack = if tf == "1h" { 1e-9 } else { 0.005 };
                assert!((values[i] - want).abs() <= want * slack, "{tf} {title} bar {i}: {} against {want}", values[i]);
            }
        }
    }
}

fn month_of(days: i64) -> i64 {
    let z = days + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    if mp < 10 { mp + 3 } else { mp - 9 }
}

#[test]
fn an_all_time_average_begins_on_the_hour_of_its_extreme_where_the_hours_reach_it() {
    // The lowest price of these hours was made days ago.
    let all = hours();
    let n = all.time.len();
    let out = hosted(&all, "1h", &all, &[]);
    let lowest = (n - 3000..n).min_by(|&a, &b| all.low[a].total_cmp(&all.low[b])).unwrap();
    assert!(all.low.iter().all(|&l| l >= all.low[lowest]), "the lowest of all the data");
    let want = vwap_of(&all, lowest, n - 1);
    assert!((newest(&out, "ATL VWAP") - want).abs() < 1e-6 * want, "{} against {want}", newest(&out, "ATL VWAP"));
}

#[test]
fn a_chart_of_weeks_shows_no_day_or_month_levels() {
    let all = hours();
    let weeks = all.folded(168.0 * HOUR, 96.0 * HOUR);
    let series = [all.frame("1h"), weeks.frame("1w")];
    let out = run_frames(SOURCE, &settings(&[]), &weeks.bars(), &Frames { chart: "1w", now: f64::INFINITY, forming: true, series: &series }, 1).unwrap_or_else(|e| panic!("{e}"));
    for title in ["Day VWAP", "Month VWAP"] {
        assert!(values(&out, title).iter().all(|v| v.is_nan()), "{title}");
    }
    assert!(values(&out, "Week VWAP").iter().any(|v| v.is_finite()));
    assert!(out.labels.iter().all(|l| l.text != "dO") && levels(&out, &weeks, OPEN).is_empty());
}
