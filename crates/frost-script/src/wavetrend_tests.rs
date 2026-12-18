//! WaveTrend MTF (sources/wavetrendmtf.frost), checked against what the paid
//! original showed on BINANCE BTCUSDT.P, 1h, in November 2026: the candles in
//! testdata/ are Binance's own, the expected dots read off a screenshot.
use super::*;

const HOUR: f64 = 3_600_000.0;
/// 2026-11-01 00:00 UTC.
const NOV1: f64 = 1_793_491_200_000.0;
const SOURCE: &str = include_str!("../sources/wavetrendmtf.frost");

/// A moment in November 2026, UTC.
fn nov(day: u32, hour: u32) -> f64 {
    NOV1 + f64::from(day - 1) * 24.0 * HOUR + f64::from(hour) * HOUR
}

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

    fn push(&mut self, row: [f64; 7]) {
        for (column, v) in [&mut self.time, &mut self.open, &mut self.high, &mut self.low, &mut self.close, &mut self.volume, &mut self.buy].into_iter().zip(row) {
            column.push(v);
        }
    }

    /// The first `n` bars.
    fn first(&self, n: usize) -> Made {
        let cut = |v: &Vec<f64>| v[..n].to_vec();
        Made { time: cut(&self.time), open: cut(&self.open), high: cut(&self.high), low: cut(&self.low), close: cut(&self.close), volume: cut(&self.volume), buy: cut(&self.buy) }
    }

    fn at(&self, time: f64) -> usize {
        self.time.iter().position(|&t| t == time).unwrap_or_else(|| panic!("no bar at {time}"))
    }
}

fn fixture() -> Made {
    let mut made = Made::default();
    for line in include_str!("../testdata/btcusdt_perp_1h_2026-11.csv").lines().skip(1) {
        let v: Vec<f64> = line.split(',').map(|x| x.parse().expect("a number")).collect();
        made.push([v[0], v[1], v[2], v[3], v[4], v[5], v[6]]);
    }
    made
}

/// Bars folded into ones `hours` long, whole ones only.
fn fold(of: &Made, hours: f64) -> Made {
    let long = hours * HOUR;
    let mut out = Made::default();
    let mut i = 0;
    while i < of.time.len() {
        let start = (of.time[i] / long).floor() * long;
        let j = (i..of.time.len()).take_while(|&k| of.time[k] < start + long).last().unwrap_or(i);
        if of.time[i] == start && (j - i + 1) as f64 == hours {
            let high = of.high[i..=j].iter().copied().fold(f64::MIN, f64::max);
            let low = of.low[i..=j].iter().copied().fold(f64::MAX, f64::min);
            out.push([start, of.open[i], high, low, of.close[j], of.volume[i..=j].iter().sum(), of.buy[i..=j].iter().sum()]);
        }
        i = j + 1;
    }
    out
}

/// The script's settings, those named set as given.
fn settings(set: &[(&str, f64)]) -> Vec<f64> {
    let inputs = describe(SOURCE).unwrap_or_else(|e| panic!("{e}")).inputs;
    for (name, _) in set {
        assert!(inputs.iter().any(|i| i.name == *name), "no setting {name}");
    }
    inputs.iter().map(|i| set.iter().find(|(n, _)| *n == i.name).map_or(i.value, |(_, v)| *v)).collect()
}

fn run_on(chart: &Made, tf: &str, set: &[(&str, f64)], series: &[FrameBars], now: f64) -> Output {
    run_frames(SOURCE, &settings(set), &chart.bars(), &Frames { chart: tf, now, forming: true, series }, 1).unwrap_or_else(|e| panic!("{e}"))
}

/// Over the whole fixture, every bar closed.
fn ran(set: &[(&str, f64)], series: &[FrameBars]) -> Output {
    run_on(&fixture(), "1h", set, series, f64::INFINITY)
}

fn values<'a>(out: &'a Output, title: &str) -> &'a [f64] {
    &out.plots.iter().find(|p| p.title == title).unwrap_or_else(|| panic!("no plot {title}")).values
}

const DOTS: [&str; 4] = ["Long", "Short", "Strong long", "Strong short"];

/// Every chart dot from 8 November 12:00 to the screenshot's last bar: when, and which.
fn dots(out: &Output, made: &Made) -> Vec<(f64, &'static str)> {
    let mut found = Vec::new();
    for i in 0..made.time.len() {
        if made.time[i] < nov(8, 12) {
            continue;
        }
        for name in DOTS {
            if !values(out, name)[i].is_nan() {
                found.push((made.time[i], name));
            }
        }
    }
    found
}

#[test]
fn the_screenshots_seven_chart_dots_and_no_others() {
    let out = ran(&[], &[]);
    assert_eq!(
        dots(&out, &fixture()),
        [(nov(8, 16), "Short"), (nov(9, 0), "Long"), (nov(9, 9), "Strong long"), (nov(10, 18), "Long"), (nov(11, 22), "Short"), (nov(12, 16), "Strong long"), (nov(13, 6), "Strong long")]
    );
}

#[test]
fn the_wave_and_signal_match_the_screenshot() {
    let (out, made) = (ran(&[], &[]), fixture());
    let signal = values(&out, "Signal");
    assert!((signal[made.at(nov(13, 6))] + 88.1).abs() < 1.5, "{}", signal[made.at(nov(13, 6))]);
    assert!((signal[made.at(nov(11, 22))] - 57.1).abs() < 1.5, "{}", signal[made.at(nov(11, 22))]);
    // The dot sits on the signal line.
    assert_eq!(values(&out, "Short")[made.at(nov(11, 22))], signal[made.at(nov(11, 22))]);
}

#[test]
fn the_live_bar_previews_a_dot_instead_of_plotting_it() {
    let made = fixture();
    let cut = made.first(made.at(nov(13, 6)) + 1);
    let out = run_on(&cut, "1h", &[], &[], nov(13, 6) + 0.5 * HOUR);
    let last = cut.time.len() - 1;
    assert!(DOTS.iter().all(|name| values(&out, name)[last].is_nan()));
    assert_eq!(out.labels.iter().filter(|l| l.text == "○").count(), 1);
    let off = run_on(&cut, "1h", &[("showPreview", 0.0)], &[], nov(13, 6) + 0.5 * HOUR);
    assert!(off.labels.iter().all(|l| l.text != "○"));
}

#[test]
fn switched_off_parts_draw_nothing() {
    let out = ran(&[("showLong", 0.0)], &[]);
    assert_eq!(dots(&out, &fixture()), [(nov(8, 16), "Short"), (nov(11, 22), "Short")]);
    let plain = ran(&[("showStrong", 0.0)], &[]);
    assert!(dots(&plain, &fixture()).iter().all(|(_, n)| !n.starts_with("Strong")));
    assert_eq!(dots(&plain, &fixture()).len(), 7, "strong ones are drawn as plain ones then");
}

const RAILS: [&str; 5] = ["15m", "1h", "4h", "1d", "1w"];

/// Every bar from 8 November 12:00 where a rail plot has a value: when, and the value.
fn rail(out: &Output, made: &Made, title: &str) -> Vec<(f64, f64)> {
    let v = values(out, title);
    (0..made.time.len()).filter(|&i| made.time[i] >= nov(8, 12) && !v[i].is_nan()).map(|i| (made.time[i], v[i])).collect()
}

#[test]
fn the_screenshots_two_4h_dots_on_the_long_rail() {
    let made = fixture();
    let four = fold(&made, 4.0);
    let out = ran(&[], &[four.frame("4h")]);
    assert_eq!(rail(&out, &made, "4h"), [(nov(9, 16), -98.0), (nov(11, 4), -98.0)]);
    assert_eq!(dots(&out, &made).len(), 7, "the chart's own dots are as before");
}

#[test]
fn rails_switched_off_ask_for_no_timeframe() {
    assert_eq!(ran(&[], &[]).frames, ["15m", "4h", "1d", "1w"], "1h is the chart's own timeframe");
    let off: Vec<(&str, f64)> = ["rail15m", "rail1h", "rail4h", "rail1d", "rail1w", "div15m", "div1h", "div4h", "showPanel", "showDiv"].iter().map(|n| (*n, 0.0)).collect();
    assert!(ran(&off, &[]).frames.is_empty());
}

#[test]
fn lower_timeframes_and_the_charts_own_draw_no_rail_dots() {
    let made = fixture();
    let (day, four) = (fold(&made, 24.0), fold(&made, 4.0));
    let out = run_on(&day, "1d", &[], &[four.frame("4h"), made.frame("1h")], f64::INFINITY);
    for tf in ["15m", "1h", "4h", "1d"] {
        assert!(values(&out, tf).iter().all(|v| v.is_nan()), "{tf}");
    }
    assert_eq!(out.plots.iter().filter(|p| RAILS.contains(&p.title.as_str())).count(), 5);
}

/// A divergence: its pivots' bars, the bars of their prices, and whether bearish.
#[derive(Clone, Copy, Debug)]
struct Diverged {
    pivots: (usize, usize),
    prices: (usize, usize),
    bear: bool,
}

/// The measured rule, written out again here: from the signal line and the fixture's highs
/// and lows, each divergence of either zone, the outer zone's where both find one.
fn expected_divergences(out: &Output, made: &Made) -> Vec<Diverged> {
    let sig = values(out, "Signal");
    let mut found: Vec<Diverged> = Vec::new();
    for bear in [true, false] {
        let side = if bear { 1.0 } else { -1.0 };
        let price = if bear { &made.high } else { &made.low };
        // Where the price of the pivot at `i` was: the furthest of it and the three before, the newest on a tie.
        let tip = |i: usize| (0..4).map(|k| i - k).fold(i, |best, j| if side * price[j] > side * price[best] { j } else { best });
        // The inner zone first, so that the outer one's replaces it.
        for zone in [53.0, if bear { 45.0 } else { 65.0 }] {
            let mut last: Option<(usize, usize)> = None;
            for i in 3..sig.len().saturating_sub(2) {
                let v = sig[i];
                if ![i - 2, i - 1, i + 1, i + 2].iter().all(|&j| side * sig[j] < side * v) || side * v < zone {
                    continue;
                }
                let at = tip(i);
                if let Some((first, from)) = last
                    && i - first <= 60
                    && side * price[at] > side * price[from]
                    && side * v < side * sig[first]
                {
                    found.retain(|d| !(d.bear == bear && d.pivots.1 == i));
                    found.push(Diverged { pivots: (first, i), prices: (from, at), bear });
                }
                last = Some((i, at));
            }
        }
    }
    found.sort_by_key(|d| (d.pivots.1, d.bear));
    found
}

fn sorted_lines(mut v: Vec<(usize, usize, bool)>) -> Vec<(usize, usize, bool)> {
    v.sort_by_key(|d| (d.1, d.2, d.0));
    v
}

/// The divergence lines a run drew in its pane (`false`) or on the candles (`true`).
fn drawn(out: &Output, on_price: bool) -> Vec<(usize, usize, bool)> {
    let mut found: Vec<_> = out.lines.iter().filter(|l| l.on_price == on_price && l.style != 2).map(|l| (l.x1 as usize, l.x2 as usize, l.color >> 24 > 0x80)).collect();
    found.sort_by_key(|d| (d.1, d.2, d.0));
    found
}

#[test]
fn divergences_are_where_the_rule_says_in_the_pane_and_on_the_candles() {
    let (made, out) = (fixture(), ran(&[], &[]));
    let want = expected_divergences(&out, &made);
    assert!(want.iter().any(|d| d.bear) && want.iter().any(|d| !d.bear), "the fixture has both kinds: {want:?}");
    // The newest 30 of each kind are kept.
    assert_eq!(drawn(&out, false), sorted_lines(want.iter().map(|d| (d.pivots.0, d.pivots.1, d.bear)).collect()));
    assert_eq!(drawn(&out, true), sorted_lines(want.iter().map(|d| (d.prices.0, d.prices.1, d.bear)).collect()));
    for l in out.lines.iter().filter(|l| l.on_price) {
        let bear = l.color >> 24 > 0x80;
        let price = if bear { &made.high } else { &made.low };
        assert_eq!((l.y1, l.y2), (price[l.x1 as usize], price[l.x2 as usize]));
    }
    let said = |start: &str| out.labels.iter().filter(|l| l.on_price && l.text.starts_with(start)).count();
    assert_eq!((said("Bear div"), said("Bull div")), (want.iter().filter(|d| d.bear).count(), want.iter().filter(|d| !d.bear).count()));
}

#[test]
fn a_divergence_alerts_on_the_bar_that_confirms_it() {
    let (made, out) = (fixture(), ran(&[], &[]));
    for (text, bear) in [("Bullish divergence", false), ("Bearish divergence", true)] {
        let alert = out.alerts.iter().enumerate().find(|(i, _)| *i == if bear { 5 } else { 4 }).expect(text).1;
        let hits: Vec<usize> = out.marks[alert.mark].hits.iter().enumerate().filter(|(_, h)| **h).map(|(i, _)| i).collect();
        let want: Vec<usize> = expected_divergences(&out, &made).iter().filter(|d| d.bear == bear).map(|d| d.pivots.1 + 2).collect();
        assert_eq!(hits, want, "{text}");
    }
}

#[test]
fn an_unconfirmed_divergence_is_previewed_dotted_on_the_live_bar_only() {
    let made = fixture();
    let preview = |n: usize, set: &[(&str, f64)]| {
        let cut = made.first(n);
        let now = cut.time[n - 1] + 0.5 * HOUR;
        run_on(&cut, "1h", set, &[], now).lines.iter().filter(|l| l.style == 2).map(|l| (l.x2 as usize, l.on_price)).collect::<Vec<_>>()
    };
    let enabled = [("divPreview", 1.0), ("divForecast", 1.0)];
    let n = (700..made.time.len()).find(|&n| !preview(n, &enabled).is_empty()).expect("some bar previews one");
    assert!(preview(n, &[]).is_empty(), "the chart shows only confirmed divergences by default");
    assert!(preview(n, &enabled).iter().all(|(x2, _)| x2 + 2 >= n), "at the newest bars");
    // The pane's and the candles' each have their own switch.
    assert!(preview(n, &[enabled[1]]).iter().all(|(_, on_price)| *on_price));
    assert!(preview(n, &[enabled[0]]).iter().all(|(_, on_price)| !on_price));
}

#[test]
fn divergences_do_not_repaint() {
    let made = fixture();
    let whole = drawn(&ran(&[("divPreview", 0.0)], &[]), false);
    for n in (600..made.time.len()).step_by(37) {
        let then = drawn(&run_on(&made.first(n), "1h", &[("divPreview", 0.0)], &[], f64::INFINITY), false);
        assert!(then.iter().all(|d| whole.contains(d)), "at {n}: {then:?}");
    }
}

#[test]
fn without_history_only_the_latest_of_each_kind_stays() {
    let out = ran(&[("divKeep", 0.0), ("divPreview", 0.0)], &[]);
    let kept = drawn(&out, false);
    assert_eq!((kept.iter().filter(|d| d.2).count(), kept.iter().filter(|d| !d.2).count()), (1, 1));
    assert!(ran(&[("showDiv", 0.0)], &[]).lines.is_empty());
}

/// 4h's colour, which its divergences are drawn in where timeframes keep their own.
const FOUR: u32 = 0xe040_fbff;

#[test]
fn a_4h_divergence_is_drawn_between_its_two_candles_on_the_1h_chart() {
    // The fixture's four weeks hold none on 4h: swings long enough to leave some.
    let made = swinging(4_000, HOUR);
    let four = fold(&made, 4.0);
    // As the script reads it on a 4h chart: its own divergences there, by the candles' open times.
    let own = run_on(&four, "4h", &[], &[], f64::INFINITY);
    let want: Vec<(usize, usize, f64, f64)> = own
        .lines
        .iter()
        .filter(|l| l.on_price && l.style != 2)
        .map(|l| (made.at(four.time[l.x1 as usize]), made.at(four.time[l.x2 as usize]), l.y1, l.y2))
        .collect();
    assert!(!want.is_empty(), "these 4h candles have a divergence");
    let out = run_on(&made, "1h", &[("htfByColour", 1.0)], &[four.frame("4h")], f64::INFINITY);
    let got: Vec<(usize, usize, f64, f64)> = out.lines.iter().filter(|l| l.on_price && l.color == FOUR).map(|l| (l.x1 as usize, l.x2 as usize, l.y1, l.y2)).collect();
    let sorted = |mut v: Vec<(usize, usize, f64, f64)>| {
        v.sort_by_key(|d| (d.1, d.0));
        v
    };
    // Another timeframe keeps the newest 15 of each kind on the candles; a bearish line rises.
    let want = sorted(want);
    let newest = |rising: bool| want.iter().rev().filter(move |d| (d.3 > d.2) == rising).take(15).copied();
    assert_eq!(sorted(got), sorted(newest(true).chain(newest(false)).collect()));
    assert!(out.labels.iter().any(|l| l.text.contains("Bear div 4h") || l.text.contains("Bull div 4h")));
}

/// The bars alert `which` of the script held on.
fn alerted(out: &Output, which: usize) -> Vec<usize> {
    out.marks[out.alerts[which].mark].hits.iter().enumerate().filter(|(_, h)| **h).map(|(i, _)| i).collect()
}

#[test]
fn timeframes_diverging_together_raise_the_multiple_alert_once() {
    assert_eq!(describe(SOURCE).unwrap().alerts, 8);
    let made = fixture();
    let off = [("div15m", 0.0), ("div1h", 0.0), ("div4h", 0.0)];
    // The chart alone, one enough: where a divergence is confirmed with none in the 12 bars before.
    let mut one = off.to_vec();
    one.push(("multiMin", 1.0));
    let out = ran(&one, &[]);
    for (confirmed, multiple) in [(4, 6), (5, 7)] {
        let all = alerted(&out, confirmed);
        let fresh: Vec<usize> = all.iter().enumerate().filter(|&(k, &i)| k == 0 || i - all[k - 1] > 13).map(|(_, &i)| i).collect();
        assert_eq!(alerted(&out, multiple), fresh);
    }
    // Two needed: never with the chart alone, sometimes with 4h beside it.
    let alone = ran(&off, &[]);
    assert!(alerted(&alone, 6).is_empty() && alerted(&alone, 7).is_empty());
    // The chart's own candles given as 4h ones too, each ending as its chart bar does: both then
    // diverge on the very same bar, so two being enough, it fires exactly where the chart confirms one.
    let mut long = made.clone();
    long.time.iter_mut().for_each(|t| *t -= 3.0 * HOUR);
    let two = ran(&[("div15m", 0.0), ("div1h", 0.0)], &[long.frame("4h")]);
    for (confirmed, multiple) in [(4, 6), (5, 7)] {
        assert!(!alerted(&two, multiple).is_empty());
        // Once as it becomes so: one confirmed within 12 bars of the last adds nothing.
        let all = alerted(&two, confirmed);
        let fresh: Vec<usize> = all.iter().enumerate().filter(|&(k, &i)| k == 0 || i - all[k - 1] > 13).map(|(_, &i)| i).collect();
        assert_eq!(alerted(&two, multiple), fresh);
    }
}

const PANEL_ON: (&str, f64) = ("showPanel", 1.0);

// A hidden panel also avoids loading its optional rows.
#[test]
fn the_panel_is_off_by_default() {
    let out = ran(&[], &[]);
    assert!(out.table.is_none());
    assert!(!out.frames.contains(&"5m".to_string()));
}

/// The panel's cells, a row a list of its columns' texts.
fn panel(out: &Output) -> Vec<Vec<String>> {
    let cells = &out.table.as_ref().expect("a panel").cells;
    let rows = cells.iter().map(|c| c.row).max().unwrap_or(0);
    (0..=rows)
        .map(|r| {
            let mut row: Vec<&Cell> = cells.iter().filter(|c| c.row == r).collect();
            row.sort_by_key(|c| c.col);
            row.iter().map(|c| c.text.clone()).collect()
        })
        .collect()
}

#[test]
fn the_panel_stands_in_its_pane_with_a_row_for_each_ticked_timeframe() {
    let out = ran(&[PANEL_ON], &[]);
    assert!(out.table.as_ref().is_some_and(|t| !t.on_price), "in the oscillator's pane by default");
    let rows = panel(&out);
    assert!(rows[0][0].starts_with("Day ") && rows[0][1].starts_with("Swing "), "{:?}", rows[0]);
    assert_eq!(rows[1], ["TF", "Trend", "Timing", "Signals"]);
    let first: Vec<&str> = rows[2..8].iter().map(|r| r[0].as_str()).collect();
    assert_eq!(first, ["1w", "1d", "4h", "1h", "15m", "5m"]);
    assert!(out.table.unwrap().cells.iter().all(|c| c.col < 4 && c.row < 16));
    assert!(ran(&[PANEL_ON, ("panelPlace", 0.0)], &[]).table.expect("a panel").on_price, "on the candles where chosen");
    let compact = panel(&ran(&[PANEL_ON, ("panelStyle", 1.0)], &[]));
    assert_eq!(compact[1], ["1w", "—", ""]);
}

#[test]
fn a_row_switched_off_asks_for_no_timeframe() {
    assert!(ran(&[PANEL_ON], &[]).frames.contains(&"5m".to_string()), "the panel's 5m row");
    let out = ran(&[PANEL_ON, ("row5m", 0.0)], &[]);
    assert!(!out.frames.contains(&"5m".to_string()), "{:?}", out.frames);
    assert!(ran(&[PANEL_ON, ("rowA", 1.0)], &[]).frames.contains(&"30m".to_string()));
}

#[test]
fn day_waits_while_4h_and_1h_disagree() {
    let made = fixture();
    let four = fold(&made, 4.0);
    // 1h falling and 4h rising, or the other way, at some bar of the fixture; and agreeing at another.
    let mut seen = Vec::new();
    for n in (700..made.time.len()).step_by(9) {
        let cut = made.first(n);
        let h4 = fold(&cut, 4.0);
        let out = run_on(&cut, "1h", &[PANEL_ON], &[h4.frame("4h")], cut.time[n - 1] + HOUR);
        let rows = panel(&out);
        let arrow = |tf: &str| rows.iter().find(|r| r[0] == tf).map(|r| r[1].chars().next().unwrap_or(' ')).expect(tf);
        let want = match (arrow("4h"), arrow("1h")) {
            ('▲', '▲') => "Day LONG",
            ('▼', '▼') => "Day SHORT",
            _ => "Day WAIT",
        };
        assert_eq!(rows[0][0], want, "at {n}");
        seen.push(want);
    }
    let _ = four;
    assert!(["Day LONG", "Day SHORT", "Day WAIT"].iter().all(|v| seen.contains(v)), "{seen:?}");
}

/// The flip price of the chart's own row, from a run writing `decimals` of them.
fn flip(made: &Made, decimals: u8) -> (String, f64) {
    let out = run_frames(SOURCE, &settings(&[PANEL_ON]), &made.bars(), &Frames { chart: "1h", now: f64::INFINITY, forming: true, series: &[] }, decimals).unwrap_or_else(|e| panic!("{e}"));
    let text = panel(&out).iter().find(|r| r[0] == "1h").expect("the 1h row")[1].clone();
    let price = text.split_whitespace().nth(1).unwrap_or_else(|| panic!("no flip price in {text}")).parse().expect("a number");
    (text, price)
}

#[test]
fn at_the_flip_price_the_wave_meets_its_signal() {
    let whole = fixture();
    for n in [800, 900, 985] {
        let mut made = whole.first(n);
        let (_, price) = flip(&made, 12);
        let last = n - 1;
        made.close[last] = price;
        made.high[last] = made.high[last].max(price);
        made.low[last] = made.low[last].min(price);
        let out = run_on(&made, "1h", &[], &[], f64::INFINITY);
        let gap = values(&out, "WaveTrend")[last] - values(&out, "Signal")[last];
        assert!(gap.abs() < 1e-6, "at {n}: {gap} at {price}");
    }
}

#[test]
fn the_flip_price_of_a_cheap_coin_keeps_its_decimals() {
    let mut made = fixture();
    for column in [&mut made.open, &mut made.high, &mut made.low, &mut made.close] {
        column.iter_mut().for_each(|v| *v /= 5_000_000.0);
    }
    let (text, price) = flip(&made, 6);
    assert!(price > 0.005 && price < 0.02, "{text}");
    assert_eq!(text.split_whitespace().nth(1).and_then(|p| p.split('.').nth(1)).map(str::len), Some(6), "{text}");
}

/// Each market's total and taker-buy volume per bar, in base units.
fn with_markets(set: &[(&str, f64)], spot: Option<(f64, f64)>, perp: (f64, f64)) -> Output {
    let made = fixture();
    let n = made.time.len();
    let (spot_volume, spot_buy) = spot.map(|(volume, buy)| (vec![volume; n], vec![buy; n])).unwrap_or_default();
    let (perp_volume, perp_buy) = (vec![perp.0; n], vec![perp.1; n]);
    fn market<'a>(name: &'static str, volume: &'a [f64], buy: &'a [f64], like: &'a [f64]) -> Other<'a> {
        Other { market: name, open: like, high: like, low: like, close: like, volume, buy }
    }
    let others = [
        market("binance-spot", &spot_volume, &spot_buy, if spot.is_some() { &made.close } else { &[] }),
        market("binance-perp", &perp_volume, &perp_buy, &made.close),
    ];
    let bars = Bars { others: &others, ..made.bars() };
    run_frames(SOURCE, &settings(set), &bars, &Frames { chart: "1h", now: f64::INFINITY, forming: true, series: &[] }, 1).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn the_strip_line_compares_buy_shares_around_zero() {
    let on = [("showStrip", 1.0), ("stripFrom", 0.0), ("stripFull", 1.0)];
    for (perp_buy, expected, color) in [(120.0, 5.0, 0x26a6_9aff), (135.0, 0.0, 0x8a8a_8aff), (150.0, -5.0, 0xab47_bcff)] {
        let out = with_markets(&on, Some((100.0, 45.0)), (300.0, perp_buy));
        let strip = plot_of(&out, "Strip");
        assert_eq!(strip.style, PlotStyle::Line);
        assert!(strip.values.iter().all(|v| (v - expected).abs() < 1e-9));
        assert!(strip.colors.as_ref().expect("coloured").iter().all(|&c| c == color));
        assert_eq!(values(&out, "Mid")[0], 0.0);
    }
}

#[test]
fn the_neutral_band_keeps_small_buy_share_differences_visible() {
    let on = [("showStrip", 1.0)];
    let small = with_markets(&on, Some((100.0, 46.0)), (300.0, 135.0));
    let strip = plot_of(&small, "Strip");
    assert!(strip.values.iter().all(|v| (v - 1.0).abs() < 1e-9));
    assert!(strip.colors.as_ref().unwrap().iter().all(|&c| c == 0x8a8a_8aff));
    let bigger = with_markets(&on, Some((100.0, 50.0)), (300.0, 135.0));
    let color = plot_of(&bigger, "Strip").colors.as_ref().unwrap()[0];
    assert_eq!(color >> 8, 0x26a69a);
    assert!((1..255).contains(&(color & 0xff)));
}

#[test]
fn the_plain_buy_share_line_takes_precedence_over_the_highlighted_one() {
    let out = with_markets(&[("showStrip", 1.0), ("showSpread", 1.0)], Some((100.0, 45.0)), (300.0, 120.0));
    assert!(values(&out, "Strip").iter().all(|v| v.is_nan()));
    assert!(values(&out, "Spot - Perp").iter().all(|v| (v - 5.0).abs() < 1e-9));
}

#[test]
fn switched_off_the_buy_share_lines_ask_for_no_market() {
    assert!(ran(&[], &[]).wanted.is_empty());
    assert_eq!(ran(&[("showStrip", 1.0)], &[]).wanted, ["binance-spot", "binance-perp"]);
}

#[test]
fn a_coin_with_no_spot_market_draws_the_rest() {
    let out = with_markets(&[("showStrip", 1.0), ("showSpread", 1.0)], None, (100.0, 50.0));
    assert!(values(&out, "Strip").iter().all(|v| v.is_nan()) && values(&out, "Spot - Perp").iter().all(|v| v.is_nan()));
    assert_eq!(dots(&out, &fixture()).len(), 7);
}

#[test]
fn settings_and_plots_fit_the_limits() {
    let d = describe(SOURCE).unwrap_or_else(|e| panic!("{e}"));
    assert!(d.inputs.len() <= MAX_INPUTS && d.plots.len() <= MAX_PLOTS && SOURCE.len() <= MAX_SOURCE, "{} settings, {} plots, {} characters", d.inputs.len(), d.plots.len(), SOURCE.len());
}

/// `n` bars `every` ms long ending where the fixture ends, swinging.
fn swinging(n: usize, every: f64) -> Made {
    let end = nov(13, 10);
    let mut out = Made::default();
    for i in 0..n {
        let x = i as f64;
        let c = 60_000.0 + 900.0 * (x / 17.0).sin() + 300.0 * (x / 5.0).sin() + 120.0 * (x / 2.3).sin();
        let o = c - 40.0 * (x / 3.0).cos();
        out.push([end - (n - i) as f64 * every, o, o.max(c) + 60.0, o.min(c) - 60.0, c, 100.0 + (x % 29.0) * 7.0, 55.0]);
    }
    out
}

#[test]
fn everything_on_over_60_000_bars_stays_within_the_steps() {
    let made = swinging(60_000, HOUR);
    let frames: Vec<(&str, Made)> = [("5m", 300_000.0), ("15m", 900_000.0), ("4h", 14_400_000.0), ("1d", 86_400_000.0), ("1w", 604_800_000.0), ("30m", 1_800_000.0), ("2h", 7_200_000.0)].into_iter().map(|(tf, every)| (tf, swinging(5_000, every))).collect();
    let series: Vec<FrameBars> = frames.iter().map(|(tf, m)| m.frame(tf)).collect();
    // Every box ticked.
    let inputs = describe(SOURCE).unwrap().inputs;
    let all: Vec<f64> = inputs.iter().map(|i| if i.kind == InputKind::Bool { 1.0 } else { i.value }).collect();
    let out = run_frames(SOURCE, &all, &made.bars(), &Frames { chart: "1h", now: f64::INFINITY, forming: true, series: &series }, 1).unwrap_or_else(|e| panic!("{e}"));
    assert!(out.table.is_some() && !out.lines.is_empty());
}

#[test]
fn no_value_changes_when_more_bars_arrive() {
    let made = fixture();
    let four = fold(&made, 4.0);
    let quiet = [("showPreview", 0.0), ("divPreview", 0.0)];
    let whole = ran(&quiet, &[four.frame("4h")]);
    for n in (600..made.time.len()).step_by(97) {
        let cut = made.first(n);
        let h4 = fold(&cut, 4.0);
        let then = run_on(&cut, "1h", &quiet, &[h4.frame("4h")], cut.time[n - 1] + HOUR);
        for (a, b) in then.plots.iter().zip(&whole.plots) {
            // The cut run's own last bar is its forming one: dots wait there for the close.
            for i in 0..n - 1 {
                assert!(a.values[i] == b.values[i] || (a.values[i].is_nan() && b.values[i].is_nan()), "{} at bar {i} of {n}: {} became {}", a.title, a.values[i], b.values[i]);
            }
        }
    }
}

#[test]
fn a_divergence_is_only_dotted_while_the_bar_confirming_it_still_forms() {
    let made = fixture();
    let whole = expected_divergences(&ran(&[], &[]), &made);
    for &Diverged { pivots: (first, second), prices: (from, to), .. } in whole.iter().filter(|d| d.pivots.1 > 400) {
        // The confirming bar is the live one.
        let cut = made.first(second + 3);
        let out = run_on(&cut, "1h", &[PANEL_ON, ("divPreview", 1.0), ("divForecast", 1.0)], &[], cut.time[second + 2] + 0.3 * HOUR);
        let ends = |solid: bool| {
            let along = |on_price: bool, a: usize, b: usize| out.lines.iter().any(|l| l.on_price == on_price && l.x1 as usize == a && l.x2 as usize == b && (l.style != 2) == solid);
            usize::from(along(false, first, second)) + usize::from(along(true, from, to))
        };
        assert_eq!((ends(true), ends(false)), (0, 2), "bars {first} to {second}");
        assert!(out.labels.iter().all(|l| l.x as usize != to || whole.iter().any(|d| d.prices.1 == to && d.pivots.1 < second)), "no name until it is confirmed");
        let row = panel(&out).into_iter().find(|r| r[0] == "1h").expect("the 1h row");
        assert!(row[3].contains('◇') && !row[3].contains('◆'), "forming in the panel too: {row:?}");
    }
}

#[test]
fn only_longer_timeframes_divergences_are_drawn_and_counted() {
    let made = fixture();
    let day = fold(&made, 24.0);
    let out = run_on(&day, "1d", &[("multiMin", 1.0)], &[made.frame("1h")], f64::INFINITY);
    assert!(out.labels.iter().all(|l| !l.text.contains(" div 1h")), "{:?}", out.labels.iter().map(|l| &l.text).collect::<Vec<_>>());
    assert!(out.lines.iter().all(|l| l.x1 != l.x2), "no line of no length");
}

#[test]
fn the_window_sliding_on_changes_no_dot_past_its_warm_up() {
    let made = swinging(7_000, HOUR);
    let (now, then) = (run_on(&made, "1h", &[], &[], f64::INFINITY), run_on(&made.first(6_999), "1h", &[], &[], f64::INFINITY));
    // Worked out over the newest 6000, so from bar 1000 and from bar 999: past 200 bars of warm-up they agree.
    for name in DOTS {
        let (a, b) = (values(&now, name), values(&then, name));
        assert!(a[..1000].iter().all(|v| v.is_nan()), "nothing before the window");
        for i in 1200..6998 {
            assert_eq!(a[i].is_nan(), b[i].is_nan(), "{name} at {i}");
        }
    }
    assert!(DOTS.iter().any(|n| values(&now, n)[1200..].iter().any(|v| !v.is_nan())), "there are dots to compare");
}

#[test]
fn a_rail_switched_off_changes_no_star_and_no_alert() {
    let made = fixture();
    let four = fold(&made, 4.0);
    let day = fold(&made, 24.0);
    let off: Vec<(&str, f64)> = ["rail15m", "rail1h", "rail4h", "rail1d", "rail1w"].iter().map(|n| (*n, 0.0)).collect();
    // On the 4h chart's daily frame the next longer timeframe is 1d: the point its rail brought.
    // A long swinging series too, with many divergences, some confirmed once the longer wave has turned.
    let long = swinging(3_000, HOUR);
    let long_four = fold(&long, 4.0);
    for (chart, tf, series) in [(&made, "1h", vec![four.frame("4h")]), (&four, "4h", vec![day.frame("1d")]), (&long, "1h", vec![long_four.frame("4h")])] {
        // One timeframe enough and a least score asked: a point lost anywhere shows in the alerts.
        for least in 1..=6 {
            let least = [("multiMin", 1.0), ("multiScore", f64::from(least))];
            let mut quiet = off.clone();
            quiet.extend(least);
            let (with, without) = (run_on(chart, tf, &least, &series, f64::INFINITY), run_on(chart, tf, &quiet, &series, f64::INFINITY));
            let said = |o: &Output| o.labels.iter().filter(|l| l.text.contains("div")).map(|l| (l.x as usize, l.text.clone())).collect::<Vec<_>>();
            assert_eq!(said(&with), said(&without), "{tf}");
            for which in 0..8 {
                assert_eq!(alerted(&with, which), alerted(&without, which), "{tf} alert {which} at {least:?}");
            }
        }
    }
}

#[test]
fn a_flip_price_with_no_answer_is_a_dash() {
    let mut made = fixture();
    let n = made.time.len();
    // A jump no usual candle explains, on the candle before the forming one.
    made.high[n - 2] *= 40.0;
    made.close[n - 2] *= 40.0;
    let out = run_on(&made, "1h", &[PANEL_ON], &[], f64::INFINITY);
    let cells = &out.table.as_ref().expect("a panel").cells;
    assert!(cells.iter().all(|c| !c.text.contains("NaN")), "{:?}", cells.iter().map(|c| &c.text).collect::<Vec<_>>());
    assert!(panel(&out).iter().any(|r| r.len() > 1 && r[0] == "1h" && r[1].ends_with('—')), "{:?}", panel(&out));
}

#[test]
fn the_panel_says_which_rules_are_its_own() {
    let rows = panel(&ran(&[PANEL_ON], &[]));
    let text = rows.concat().join(" ");
    assert!(text.contains("own rules") && text.contains("not tested for profit"), "{text}");
    assert!(rows.len() <= 16);
}

#[test]
fn the_longer_timeframes_wave_turning_counts_a_point() {
    let long = swinging(3_000, HOUR);
    // Four-hour candles of their own, not folded from the hourly ones: folded, the longer
    // wave still runs the old way when a divergence is confirmed, and the point never comes.
    let four = swinging(1_000, 4.0 * HOUR);
    // Where 4h is not to be had, no divergence gets its point: with it, some do.
    let counts = |series: &[FrameBars]| -> Vec<usize> {
        (1..=6)
            .map(|least| {
                let set = [("multiMin", 1.0), ("multiScore", f64::from(least)), ("div15m", 0.0), ("div1h", 0.0), ("div4h", 0.0)];
                let out = run_on(&long, "1h", &set, series, f64::INFINITY);
                alerted(&out, 6).len() + alerted(&out, 7).len()
            })
            .collect()
    };
    assert_ne!(counts(&[four.frame("4h")]), counts(&[]));
}

#[test]
fn the_longer_timeframe_is_read_for_the_stars_with_its_rail_off() {
    let off: Vec<(&str, f64)> = ["rail15m", "rail1h", "rail4h", "rail1d", "rail1w", "div15m", "div1h", "div4h", "showPanel"].iter().map(|n| (*n, 0.0)).collect();
    let frames = ran(&off, &[]).frames;
    assert!(frames.contains(&"4h".to_string()), "{frames:?}");
}

/// The bars a script alert in the page runs over (web/src/lib/rule-watch LOOKBACK).
const ALERT_DEPTH: usize = 1_000;

/// The last `n` of `of`'s bars.
fn newest(of: &Made, n: usize) -> Made {
    let from = of.time.len().saturating_sub(n);
    let cut = |v: &Vec<f64>| v[from..].to_vec();
    Made { time: cut(&of.time), open: cut(&of.open), high: cut(&of.high), low: cut(&of.low), close: cut(&of.close), volume: cut(&of.volume), buy: cut(&of.buy) }
}

/// Which alerts held on the newest bar, run as an alert (`forming` off) or as the chart,
/// over `depth` chart bars, each timeframe as deep as the app loads it for them.
fn newest_alerts(chart: &Made, depth: usize, forming: bool) -> Vec<bool> {
    let bars = newest(chart, depth);
    let first = bars.time[0];
    let end = bars.time[bars.time.len() - 1] + HOUR;
    let held: Vec<(&str, Made)> = [("4h", 4.0), ("1d", 24.0)]
        .into_iter()
        .map(|(name, hours)| {
            let all = fold(chart, hours);
            let rows = (((end - first) / (hours * HOUR)).ceil() as usize + 1000).min(5000);
            (name, newest(&all, rows))
        })
        .collect();
    let series: Vec<FrameBars> = held.iter().map(|(n, m)| m.frame(n)).collect();
    let out = run_on(&bars, "1h", &[], &series, end);
    let out = if forming { out } else { run_frames(SOURCE, &settings(&[]), &bars.bars(), &Frames { chart: "1h", now: end, forming: false, series: &series }, 1).unwrap_or_else(|e| panic!("{e}")) };
    (0..8).map(|which| out.marks[out.alerts[which].mark].hits.last() == Some(&true)).collect()
}

#[test]
fn an_alert_at_alert_depth_equals_the_chart_on_the_newest_bar() {
    // Cut where something is said, or there is nothing to compare: on 9000 swinging bars past
    // the 7000th, so the chart's 6000 are all there, and on the real candles.
    let long = swinging(9_000, HOUR);
    let made = fixture();
    let mut said = [0usize; 8];
    for (chart, from, shallow) in [(&long, 7_000, ALERT_DEPTH), (&made, 400, 300)] {
        let whole = newest(chart, 6_000);
        let out = run_on(&whole, "1h", &[], &[], f64::INFINITY);
        let skipped = chart.time.len() - whole.time.len();
        // A few bars of each alert.
        let told: std::collections::BTreeSet<usize> = (0..8).flat_map(|w| alerted(&out, w).into_iter().map(|i| i + skipped).filter(|&i| i >= from).take(3).collect::<Vec<_>>()).collect();
        for i in told {
            let cut = chart.first(i + 1);
            let (alert, shown) = (newest_alerts(&cut, shallow, false), newest_alerts(&cut, 6_000, true));
            assert_eq!(alert, shown, "at bar {i}");
            shown.iter().enumerate().for_each(|(w, &hit)| said[w] += usize::from(hit));
        }
    }
    assert!(said[..6].iter().all(|&n| n > 0), "every dot and divergence alert compared somewhere: {said:?}");
}

/// The settings that may change what is signalled; every other one changes only what is shown.
const SIGNAL_SETTINGS: [&str; 12] = ["showLong", "showShort", "divChart", "div5m", "div15m", "div1h", "div4h", "div1d", "div1w", "multiMin", "multiScore", "barsBack"];

const TABS: [&str; 6] = ["Wave", "Divergences", "Higher TF", "Panel", "Spot/Perp", "Colours"];

#[test]
fn every_setting_has_its_tab_and_section() {
    let inputs = describe(SOURCE).unwrap().inputs;
    let mut tabs: Vec<&str> = Vec::new();
    for i in &inputs {
        assert!(!i.tab.is_empty() && !i.section.is_empty(), "{} stands nowhere", i.name);
        if tabs.last() != Some(&i.tab.as_str()) {
            tabs.push(&i.tab);
        }
        assert!(i.label.chars().count() <= 40 && i.hint.chars().count() <= 200, "{}", i.name);
    }
    assert_eq!(tabs, TABS, "each tab's settings together, in this order");
}

#[test]
fn only_the_waves_and_money_flow_are_in_the_legend() {
    let out = ran(&[], &[]);
    let shown: Vec<&str> = out.plots.iter().enumerate().filter(|(i, _)| !out.quiet.contains(i)).map(|(_, p)| p.title.as_str()).collect();
    assert_eq!(shown, ["WaveTrend", "Signal", "MFI up", "MFI down", "Spot - Perp"]);
}

#[test]
fn labels_of_other_timeframes_stand_apart() {
    let made = swinging(4_000, HOUR);
    let four = fold(&made, 4.0);
    let out = run_on(&made, "1h", &[], &[four.frame("4h")], f64::INFINITY);
    let own: Vec<&str> = out.labels.iter().filter(|l| l.on_price && !l.text.contains(" 4h")).map(|l| l.text.as_str()).collect();
    let theirs: Vec<&str> = out.labels.iter().filter(|l| l.on_price && l.text.contains(" 4h")).map(|l| l.text.as_str()).collect();
    assert!(own.iter().all(|t| !t.contains('\n')) && !theirs.is_empty(), "{theirs:?}");
    assert!(theirs.iter().all(|t| t.starts_with("\n\n\n\nBull") || t.ends_with("\n\n\n\n")), "{theirs:?}");
}

/// Everything signalled: each alert's bars, and the bars with a long or a short dot of either size.
fn signalled(out: &Output) -> (Vec<Vec<usize>>, Vec<usize>, Vec<usize>) {
    let alerts = (0..8).map(|w| alerted(out, w)).collect();
    let dots = |a: &str, b: &str| (0..values(out, a).len()).filter(|&i| !values(out, a)[i].is_nan() || !values(out, b)[i].is_nan()).collect();
    (alerts, dots("Long", "Strong long"), dots("Short", "Strong short"))
}

/// A setting changed to something else it takes.
fn other(i: &InputSpec) -> f64 {
    match i.kind {
        InputKind::Bool => 1.0 - i.value,
        InputKind::Choice => (i.value as usize + 1) as f64 % i.options.len() as f64,
        InputKind::Colour => f64::from(i.value as u32 ^ 0x00ff_ff00),
        _ => {
            let up = i.value + if i.value.abs() < 5.0 { 1.0 } else { (i.value.abs() / 3.0).round() };
            if i.max.is_none_or(|m| up <= m) { up } else { i.min.unwrap_or(0.0) }
        }
    }
}

#[test]
fn display_settings_change_no_signal() {
    let made = fixture();
    let (four, day) = (fold(&made, 4.0), fold(&made, 24.0));
    let long = swinging(3_000, HOUR);
    let long_four = swinging(900, 4.0 * HOUR);
    // One timeframe enough and some stars asked: what feeds a score shows in an alert.
    let base = [("multiMin", 1.0), ("multiScore", 3.0)];
    let inputs = describe(SOURCE).unwrap().inputs;
    for (chart, series) in [(&made, vec![four.frame("4h"), day.frame("1d")]), (&long, vec![long_four.frame("4h")])] {
        let said = signalled(&run_on(chart, "1h", &base, &series, f64::INFINITY));
        for i in inputs.iter().filter(|i| !SIGNAL_SETTINGS.contains(&i.name.as_str()) && i.name != "tfBarsBack") {
            let mut set = base.to_vec();
            set.push((i.name.as_str(), other(i)));
            assert!(said == signalled(&run_on(chart, "1h", &set, &series, f64::INFINITY)), "{} changes a signal", i.name);
        }
        // And with everything that only shows switched off at once.
        let mut set = base.to_vec();
        set.extend(inputs.iter().filter(|i| i.kind == InputKind::Bool && !SIGNAL_SETTINGS.contains(&i.name.as_str())).map(|i| (i.name.as_str(), 0.0)));
        assert!(said == signalled(&run_on(chart, "1h", &set, &series, f64::INFINITY)), "all display ticks off");
    }
}

#[test]
fn between_4_and_13_november_no_divergence_is_drawn_as_the_original_drew_none() {
    let (made, out) = (fixture(), ran(&[], &[]));
    let in_view: Vec<(f64, f64)> = out.lines.iter().filter(|l| l.style != 2).map(|l| (made.time[l.x1 as usize], made.time[l.x2 as usize])).filter(|(_, x2)| *x2 >= nov(4, 0)).collect();
    assert!(in_view.is_empty(), "{:?}", in_view.iter().map(|(a, b)| ((a - NOV1) / HOUR, (b - NOV1) / HOUR)).collect::<Vec<_>>());
}

#[test]
fn rails_and_the_45_lines_are_solid_and_the_money_flow_draws_no_line_along_zero() {
    let out = ran(&[], &[]);
    for title in ["Upper line", "Lower line", "Short rail", "Long rail"] {
        let level = out.plots.iter().find(|p| p.title == title).expect(title);
        assert_eq!(level.style, PlotStyle::Line, "{title}: solid");
    }
    for (title, up) in [("MFI up", true), ("MFI down", false)] {
        let plot = out.plots.iter().find(|p| p.title == title).expect(title);
        let colours = plot.colors.as_ref().expect("a colour a bar");
        assert!(plot.values.iter().zip(colours).all(|(v, c)| *v != 0.0 || *c == 0), "{title}: no line where its side is empty ({up})");
    }
}

/// Long swings on 1h with their 4h candles: both kinds of divergence on both.
fn diverging() -> (Made, Made) {
    let made = swinging(4_000, HOUR);
    let four = fold(&made, 4.0);
    (made, four)
}

fn with_four(set: &[(&str, f64)]) -> Output {
    let (made, four) = diverging();
    run_on(&made, "1h", set, &[four.frame("4h")], f64::INFINITY)
}

/// 4h's price divergence lines, told apart by its colour.
fn four_price_lines(out: &Output) -> usize {
    out.lines.iter().filter(|l| l.on_price && l.color == FOUR && l.style != 2).count()
}

fn labelled(out: &Output, text: &str) -> usize {
    out.labels.iter().filter(|l| !l.on_price && l.text == text).count()
}

const BY_COLOUR: (&str, f64) = ("htfByColour", 1.0);

#[test]
fn unticking_chart_takes_its_candle_lines_and_its_count_but_not_its_alerts() {
    let (made, _) = diverging();
    let run = |set: &[(&str, f64)]| run_on(&made, "1h", set, &[], f64::INFINITY);
    let base = [("multiMin", 1.0)];
    let (on, off) = (run(&base), run(&[base[0], ("divChart", 0.0)]));
    assert!(on.lines.iter().any(|l| l.on_price) && !off.lines.iter().any(|l| l.on_price));
    assert!(!off.labels.iter().any(|l| l.text.contains(" div")), "its names go with its lines");
    assert!(off.lines.iter().any(|l| !l.on_price), "the pane keeps its own");
    for which in [4, 5] {
        assert!(!alerted(&on, which).is_empty());
        assert_eq!(alerted(&on, which), alerted(&off, which));
    }
    assert!(!alerted(&on, 6).is_empty() && alerted(&off, 6).is_empty() && alerted(&off, 7).is_empty());
}

#[test]
fn a_rail_side_switched_off_draws_none() {
    let long = swinging(4_000, HOUR);
    let four = fold(&long, 4.0);
    let rails = |set: &[(&str, f64)]| {
        let out = run_on(&long, "1h", set, &[four.frame("4h")], f64::INFINITY);
        let at = |y: f64| values(&out, "4h").iter().filter(|v| **v == y).count();
        (at(-98.0), at(98.0))
    };
    let (l, s) = rails(&[]);
    assert!(l > 0 && s > 0);
    assert_eq!(rails(&[("railLong", 0.0)]), (0, s));
    assert_eq!(rails(&[("railShort", 0.0)]), (l, 0));
    assert_eq!(rails(&[("htfDots", 0.0)]), (0, 0));
}

#[test]
fn a_confirmed_daily_divergence_on_a_4h_chart_stays_off_the_wave() {
    let chart = swinging(3_600, 4.0 * HOUR);
    let daily = swinging(900, 24.0 * HOUR);
    let out = run_on(&chart, "4h", &[BY_COLOUR, ("div1d", 1.0)], &[daily.frame("1d")], f64::INFINITY);
    let daily_colour = 0xff_ff_ff_ff;
    assert!(out.lines.iter().any(|l| l.on_price && l.color == daily_colour), "the daily signals still have price lines");
    assert!(!out.lines.iter().any(|l| !l.on_price && l.color == daily_colour), "the daily signal is not the wave in this pane");
    assert!(out.lines.iter().any(|l| !l.on_price), "the 4h wave still has its own divergence lines");
    let markers: Vec<_> = out.labels.iter().filter(|l| !l.on_price && l.text == "◆ 1d").collect();
    assert!(!markers.is_empty(), "the daily confirmation is marked with its timeframe");
    assert!(markers.iter().all(|l| l.y.abs() == 98.0), "the markers sit on the rails");
    let own = run_on(&daily, "1d", &[], &[], f64::INFINITY);
    let confirmed: Vec<_> = [4, 5].into_iter().flat_map(|i| alerted(&own, i)).map(|i| daily.time[i] + 24.0 * HOUR).collect();
    assert!(markers.iter().all(|l| confirmed.contains(&chart.time[l.x as usize])), "no marker before the daily confirmation candle closes");
}

#[test]
fn rail_divergence_markers_and_price_lines_follow_separate_ticks() {
    let on = with_four(&[BY_COLOUR]);
    assert!(labelled(&on, "◆ 4h") > 0 && four_price_lines(&on) > 0);
    for off in [("line4h", 0.0), ("htfLines", 0.0)] {
        let out = with_four(&[BY_COLOUR, off]);
        assert_eq!((labelled(&out, "◆ 4h"), four_price_lines(&out)), (0, four_price_lines(&on)), "{off:?}");
    }
    let out = with_four(&[BY_COLOUR, ("div4h", 0.0)]);
    assert_eq!((labelled(&out, "◆ 4h"), four_price_lines(&out)), (labelled(&on, "◆ 4h"), 0));
}

#[test]
fn a_rail_divergence_marker_can_show_its_symbol_or_timeframe() {
    let count = labelled(&with_four(&[BY_COLOUR]), "◆ 4h");
    assert!(count > 0);
    assert_eq!(labelled(&with_four(&[("htfEnds", 0.0)]), "4h"), count);
    assert_eq!(labelled(&with_four(&[("htfTag", 0.0)]), "◆"), count);
    let triangles = with_four(&[("htfStyle", 0.0)]);
    assert_eq!(labelled(&triangles, "▲ 4h") + labelled(&triangles, "▼ 4h"), count);
}

#[test]
fn old_longer_divergence_markers_are_dropped_unless_kept() {
    let latest = labelled(&with_four(&[BY_COLOUR]), "◆ 4h");
    let kept = labelled(&with_four(&[BY_COLOUR, ("htfKeep", 1.0)]), "◆ 4h");
    assert!(latest <= 2, "the latest of each kind");
    assert!(kept > latest);
}

#[test]
fn a_forming_longer_divergence_only_has_a_preview_in_its_panel_row() {
    let (made, four) = diverging();
    let n = (300..four.time.len())
        .find(|&n| run_on(&four.first(n), "4h", &[("divPreview", 1.0)], &[], four.time[n - 1] + HOUR)
            .lines.iter().any(|l| !l.on_price && l.style == 2))
        .expect("a warning somewhere in these swings");
    let chart = made.first(made.at(four.time[n - 1]) + 1);
    let now = four.time[n - 1] + HOUR;
    let run = |forecast| run_on(&chart, "1h", &[BY_COLOUR, PANEL_ON, ("divPreview", 0.0), ("htfForecast", forecast)], &[four.first(n).frame("4h")], now);
    let forming = |out: &Output| panel(out).iter().any(|row| row[0] == "4h" && row[3].contains('◇'));
    let shown = run(1.0);
    assert!(!shown.lines.iter().any(|l| !l.on_price && l.color == FOUR && l.style == 2), "the 4h wave is absent from the 1h pane");
    assert!(forming(&shown), "the preview has a home in the 4h row");
    assert!(!forming(&run(0.0)), "the panel preview can be switched off");
}

#[test]
fn everything_on_keeps_under_the_shape_limits() {
    let long = swinging(6_000, HOUR / 60.0);
    let longer: Vec<(&str, Made)> = [("5m", HOUR / 12.0), ("15m", HOUR / 4.0), ("1h", HOUR), ("4h", 4.0 * HOUR), ("1d", 24.0 * HOUR), ("1w", 168.0 * HOUR)].iter().map(|(t, every)| (*t, swinging(2_000, *every))).collect();
    let series: Vec<FrameBars> = longer.iter().map(|(t, m)| m.frame(t)).collect();
    let all = [("div5m", 1.0), ("div1d", 1.0), ("div1w", 1.0), ("htfKeep", 1.0)];
    let out = run_on(&long, "1m", &all, &series, f64::INFINITY);
    assert!(out.lines.len() < 500 && out.labels.len() < 500, "{} lines, {} labels", out.lines.len(), out.labels.len());
}

const STANDARD: f64 = 0.0;
const MINIMAL: f64 = 1.0;
const MOBILE: f64 = 2.0;
const SYMBOLS: f64 = 3.0;

fn view(style: f64) -> Vec<Vec<String>> {
    panel(&ran(&[PANEL_ON, ("panelStyle", style)], &[]))
}

fn row_of(rows: &[Vec<String>], tf: &str) -> Vec<String> {
    rows.iter().find(|r| r[0] == tf).unwrap_or_else(|| panic!("no row {tf}: {rows:?}")).clone()
}

#[test]
fn each_panel_view_shows_its_own_cells() {
    let full = view(STANDARD);
    let (head, h1) = (full[0].clone(), row_of(&full, "1h"));
    let arrow: String = h1[1].chars().take(1).collect();

    let minimal = view(MINIMAL);
    assert_eq!(minimal[0], [format!("{} *", head[0]), head[1].clone()]);
    assert_eq!(row_of(&minimal, "1h"), ["1h".to_string(), arrow.clone(), h1[3].clone()]);
    assert_eq!(minimal.len(), 7, "a header and six rows: no titles, no aid");

    let mobile = view(MOBILE);
    assert_eq!(row_of(&mobile, "1h"), ["1h".to_string(), format!("{} {}", h1[1], h1[3]).trim().to_string()]);
    assert_eq!(mobile.len(), 7);

    let symbols = view(SYMBOLS);
    assert!(symbols[0][0].starts_with("D ") && symbols[0][0].ends_with('*') && symbols[0][1].starts_with("S "), "{:?}", symbols[0]);
    assert!(symbols.concat().iter().all(|c| !c.contains("LONG") && !c.contains("SHORT") && !c.contains("WAIT")), "no words: {symbols:?}");
    assert_eq!(row_of(&symbols, "1h"), ["1h".to_string(), arrow, h1[3].clone()]);
}

#[test]
fn each_part_of_the_standard_panel_can_be_left_out() {
    let full = view(STANDARD);
    let without = |name: &str| panel(&ran(&[PANEL_ON, (name, 0.0)], &[]));
    let (h1, text) = (row_of(&full, "1h"), |rows: &[Vec<String>]| rows.concat().join(" "));
    assert!(!text(&without("panelHeader")).contains("Day "));
    assert_eq!(without("panelHeader")[0], ["TF", "Trend", "Timing", "Signals"]);
    assert!(!text(&without("panelTitles")).contains("Signals"));
    assert_eq!(row_of(&without("panelFlip"), "1h")[1], h1[1].chars().take(1).collect::<String>());
    assert_eq!(without("panelTiming")[1], ["TF", "Trend", "Signals"]);
    assert_eq!(row_of(&without("panelTiming"), "1h"), [h1[0].clone(), h1[1].clone(), h1[3].clone()]);
    assert_eq!(without("panelSignals")[1], ["TF", "Trend", "Timing"]);
    assert!(!text(&without("panelAid")).contains("wave/signal"));
    for name in ["panelHeader", "panelTitles", "panelFlip", "panelTiming", "panelSignals", "panelAid"] {
        assert!(text(&without(name)).contains("not tested for profit"), "{name}: the warning stays");
        assert!(without(name).len() <= 16);
    }
}

#[test]
fn the_stars_can_be_left_out_of_the_panel() {
    let made = fixture();
    let starred = |n: usize, set: &[(&str, f64)]| {
        let cut = made.first(n);
        let mut with = vec![PANEL_ON, ("signalAge", 100.0)];
        with.extend_from_slice(set);
        let out = run_on(&cut, "1h", &with, &[], cut.time[n - 1] + HOUR);
        panel(&out).iter().filter(|r| r[0] == "1h").any(|r| r.iter().any(|c| c.contains('★') || c.contains('☆')))
    };
    let n = (400..made.time.len()).find(|&n| starred(n, &[])).expect("a starred divergence at some bar");
    assert!(!starred(n, &[("panelStars", 0.0)]));
}

#[test]
fn every_view_fits_with_all_rows_and_with_none_left_on_a_daily_chart() {
    let days = swinging(900, 24.0 * HOUR);
    for style in [STANDARD, MINIMAL, MOBILE, SYMBOLS] {
        let all = ran(&[PANEL_ON, ("panelStyle", style), ("rowA", 1.0), ("rowB", 1.0)], &[]);
        let cells = &all.table.as_ref().expect("a panel").cells;
        assert!(cells.iter().all(|c| c.col < 4 && c.row < 16));
        let few = [PANEL_ON, ("panelStyle", style), ("row1w", 0.0), ("row4h", 0.0), ("row15m", 0.0), ("row5m", 0.0)];
        let out = run_on(&days, "1d", &few, &[], f64::INFINITY);
        let rows = panel(&out);
        assert!(rows.iter().all(|r| !r.is_empty()), "no gaps: {rows:?}");
        assert!(rows.concat().iter().all(|c| !c.contains("NaN")), "{rows:?}");
    }
}

#[test]
fn the_panels_text_takes_a_size() {
    assert_eq!(ran(&[PANEL_ON], &[]).table.expect("a panel").size, Some(1));
    assert_eq!(ran(&[PANEL_ON, ("panelSize", 2.0)], &[]).table.expect("a panel").size, Some(2));
}

fn level(out: &Output, title: &str) -> f64 {
    values(out, title)[0]
}

fn plot_of<'a>(out: &'a Output, title: &str) -> &'a Plot {
    out.plots.iter().find(|p| p.title == title).unwrap_or_else(|| panic!("no plot {title}"))
}

#[test]
fn strong_dots_the_45_lines_and_the_widths_take_their_own_settings() {
    let red = f64::from(0xff00_00ffu32);
    let out = ran(&[("colLong2", red), ("colShort2", red), ("colLine45", red)], &[]);
    for title in ["Strong long", "Strong short", "Upper line", "Lower line"] {
        assert_eq!(plot_of(&out, title).color, Some(0xff00_00ff), "{title}");
    }
    assert_ne!(plot_of(&out, "Long").color, Some(0xff00_00ff));
    let wide = with_markets(&[("showStrip", 1.0), ("showSpread", 1.0), ("stripWidth", 9.0), ("spreadWidth", 3.0)], Some((100.0, 60.0)), (100.0, 50.0));
    assert_eq!((plot_of(&wide, "Strip").width, plot_of(&wide, "Spot - Perp").width), (9.0, 3.0));
}

#[test]
fn moving_a_level_line_moves_no_signal() {
    let moved = ran(&[("lvl53", 70.0), ("lvl60", 80.0), ("lvl45", 30.0), ("lvl98", 105.0)], &[]);
    assert_eq!([level(&moved, "Short zone"), level(&moved, "Long zone"), level(&moved, "Short zone 2"), level(&moved, "Upper line"), level(&moved, "Lower line"), level(&moved, "Short rail"), level(&moved, "Long rail")], [70.0, -70.0, 80.0, 30.0, -30.0, 105.0, -105.0]);
    assert!(signalled(&moved) == signalled(&ran(&[], &[])));
}

#[test]
fn the_colour_strip_can_follow_4h() {
    let (made, four) = diverging();
    let run = |set: &[(&str, f64)]| run_on(&made, "1h", set, &[four.frame("4h")], f64::INFINITY);
    let here = run(&[("showRibbon", 1.0)]);
    let there = run(&[("showRibbon", 1.0), ("stripShows", 1.0)]);
    assert_ne!(plot_of(&here, "MFI strip").colors, plot_of(&there, "MFI strip").colors);
    assert_eq!(values(&here, "MFI up")[3000..], values(&there, "MFI up")[3000..], "the area stays this chart's");
}

#[test]
fn the_newest_bars_agree_whatever_the_depth() {
    let long = swinging(7_000, HOUR);
    let four = swinging(2_500, 4.0 * HOUR);
    let run = |set: &[(&str, f64)]| run_on(&long, "1h", set, &[four.frame("4h")], f64::INFINITY);
    let (deep, shallow) = (run(&[]), run(&[("barsBack", 1000.0), ("tfBarsBack", 500.0)]));
    assert!(values(&deep, "WaveTrend")[1500].is_finite() && values(&shallow, "WaveTrend")[1500].is_nan(), "less is worked out");
    let n = long.time.len();
    // Less of the longer timeframe leaves its older dots out.
    let rails = |o: &Output| values(o, "4h")[..n - 2_100].iter().filter(|v| v.is_finite()).count();
    assert!(rails(&deep) > rails(&shallow));
    for title in ["WaveTrend", "Signal", "MFI up", "4h"] {
        let (a, b) = (&values(&deep, title)[n - 300..], &values(&shallow, title)[n - 300..]);
        assert!(a.iter().zip(b).all(|(a, b)| (a.is_nan() && b.is_nan()) || (a - b).abs() < 1e-6), "{title}");
    }
    for which in 0..8 {
        let newest = |o: &Output| alerted(o, which).into_iter().filter(|i| *i >= n - 300).collect::<Vec<_>>();
        assert_eq!(newest(&deep), newest(&shallow), "alert {which}");
    }
}

/// A chart of `tf` with every longer timeframe the script may ask for, and both of Binance's markets.
fn world(tf: &str, every: f64, set: &[(&str, f64)]) -> String {
    let chart = swinging(1_200, every);
    let longer: Vec<(&str, Made)> = [("1m", 1.0), ("3m", 3.0), ("5m", 5.0), ("15m", 15.0), ("30m", 30.0), ("1h", 60.0), ("2h", 120.0), ("4h", 240.0), ("6h", 360.0), ("12h", 720.0), ("1d", 1440.0), ("3d", 4320.0), ("1w", 10_080.0)].iter().map(|(t, minutes)| (*t, swinging(900, minutes * HOUR / 60.0))).collect();
    let series: Vec<FrameBars> = longer.iter().filter(|(t, _)| *t != tf).map(|(t, m)| m.frame(t)).collect();
    let spot: Vec<f64> = (0..chart.time.len()).map(|i| 50.0 + 20.0 * (i as f64 / 9.0).sin()).collect();
    let perp: Vec<f64> = (0..chart.time.len()).map(|i| 50.0 + 15.0 * (i as f64 / 23.0).cos()).collect();
    let volume = vec![100.0; chart.time.len()];
    let market = |name, buy| Other { market: name, open: &chart.close, high: &chart.close, low: &chart.close, close: &chart.close, volume: &volume, buy };
    let others = [market("binance-spot", &spot[..]), market("binance-perp", &perp[..])];
    let bars = Bars { others: &others, ..chart.bars() };
    // The last candle still forming.
    let now = chart.time[chart.time.len() - 1] + every / 2.0;
    format!("{:?}", run_frames(SOURCE, &settings(set), &bars, &Frames { chart: tf, now, forming: true, series: &series }, 1).unwrap_or_else(|e| panic!("{e}")))
}

#[test]
fn no_setting_is_dead() {
    let inputs = describe(SOURCE).unwrap().inputs;
    let every_tick: Vec<(&str, f64)> = inputs.iter().filter(|i| i.kind == InputKind::Bool).map(|i| (i.name.as_str(), 1.0)).collect();
    // As it comes, and with everything ticked; on the hour and on the minute.
    let bases: [(&str, f64, Vec<(&str, f64)>); 4] = [("1h", HOUR, Vec::new()), ("1h", HOUR, every_tick.clone()), ("1m", HOUR / 60.0, Vec::new()), ("1m", HOUR / 60.0, every_tick)];
    let plain: Vec<String> = bases.iter().map(|(tf, every, set)| world(tf, *every, set)).collect();
    // Seen only at the right moment, or where a longer divergence falls within the chart: each has
    // a test of its own (the previews, the stars, and each timeframe's markers).
    const ELSEWHERE: [&str; 13] = ["tfBarsBack", "div1w", "rail1w", "showPreview", "divPreview", "divForecast", "htfForecast", "panelStars", "line15m", "line1h", "line4h", "line1d", "line1w"];
    let mut dead = Vec::new();
    for i in inputs.iter().filter(|i| !ELSEWHERE.contains(&i.name.as_str())) {
        let tries: Vec<f64> = match i.kind {
            InputKind::Bool => vec![0.0, 1.0],
            InputKind::Choice => (0..i.options.len()).map(|v| v as f64).collect(),
            InputKind::Colour => vec![f64::from(i.value as u32 ^ 0x00ff_ff00)],
            _ => [i.min, i.max, Some(i.value + 1.0)].into_iter().flatten().collect(),
        };
        let alive = bases.iter().zip(&plain).any(|((tf, every, set), plain)| {
            tries.iter().any(|v| {
                let mut with: Vec<(&str, f64)> = set.iter().filter(|(n, _)| *n != i.name).copied().collect();
                // What a setting needs switched on besides itself.
                if i.name == "multiMin" || i.name == "multiScore" {
                    with.push((if i.name == "multiMin" { "multiScore" } else { "multiMin" }, if i.name == "multiMin" { 0.0 } else { 1.0 }));
                }
                with.push((i.name.as_str(), *v));
                let same: Vec<(&str, f64)> = with.iter().filter(|(n, _)| *n != i.name).copied().collect();
                let before = if same.len() == set.len() && same == *set { plain.clone() } else { world(tf, *every, &same) };
                world(tf, *every, &with) != before
            })
        });
        if !alive {
            dead.push(i.name.clone());
        }
    }
    assert!(dead.is_empty(), "change nothing: {dead:?}");
}

#[test]
fn every_longer_timeframes_ticks_do_something() {
    let ticks = [("15m", "5m", 0.25, 3.0), ("1h", "15m", 1.0, 4.0), ("4h", "1h", 4.0, 4.0), ("1d", "4h", 24.0, 6.0), ("1w", "1d", 168.0, 7.0)];
    for (frame, chart, hours, in_one) in ticks {
        let longer = swinging(900, hours * HOUR);
        let made = swinging(3_600, hours * HOUR / in_one);
        let run = |set: &[(&str, f64)]| run_on(&made, chart, set, &[longer.frame(frame)], f64::INFINITY);
        let ticked = |name: &str| run(&[(&format!("{name}{frame}"), 1.0), ("divKeep", 1.0)]);
        let unticked = |name: &str| run(&[(&format!("{name}{frame}"), 0.0), ("divKeep", 1.0)]);
        let label = format!("◆ {frame}");
        let pane = |o: &Output| labelled(o, &label);
        let candles = |o: &Output| o.lines.iter().filter(|l| l.on_price).count();
        let rails = |o: &Output| values(o, frame).iter().filter(|v| v.is_finite()).count();
        assert!(pane(&ticked("line")) > pane(&unticked("line")), "line{frame}");
        assert!(candles(&ticked("div")) > candles(&unticked("div")), "div{frame}");
        assert!(rails(&ticked("rail")) > rails(&unticked("rail")), "rail{frame}");
    }
}

#[test]
fn every_timeframes_label_has_a_line_of_its_own() {
    let made = swinging(3_600, HOUR / 12.0);
    let (quarter, hour) = (swinging(900, HOUR / 4.0), swinging(900, HOUR));
    let out = run_on(&made, "5m", &[("divKeep", 1.0)], &[quarter.frame("15m"), hour.frame("1h")], f64::INFINITY);
    let gaps = |tf: &str| {
        let mut found: Vec<usize> = out.labels.iter().filter(|l| l.on_price && l.text.contains(&format!(" div {tf}"))).map(|l| l.text.matches('\n').count()).collect();
        found.dedup();
        found
    };
    assert_eq!((gaps("15m"), gaps("1h")), (vec![2], vec![3]));
}

#[test]
fn each_side_earns_the_depth_points_past_its_own_level() {
    // A bear pivot counts from 45 and scores past 53, eight beyond; a bull one counts from -65.
    let probe = [("bear 52", "true, 52, 52"), ("bear 54", "true, 54, 54"), ("bull 72", "false, -72, -72"), ("bull 74", "false, -74, -74")];
    let mut src = SOURCE.to_string();
    for (title, pivots) in probe {
        src += &format!("\nplot(turnScore({pivots}, 0, 0, 50, 0, false), \"{title}\")");
    }
    let out = run_frames(&src, &settings(&[]), &fixture().bars(), &Frames { chart: "1h", now: f64::INFINITY, forming: true, series: &[] }, 1).unwrap_or_else(|e| panic!("{e}"));
    let score = |title: &str| *values(&out, title).last().expect("bars");
    assert_eq!([score("bear 52"), score("bear 54"), score("bull 72"), score("bull 74")], [0.0, 2.0, 0.0, 2.0]);
}

// BINANCE BTCUSDT.P, 15m, as a stream showed the paid original on 11 December 2026 at 12:50 UTC.

/// A moment on 10 (day 0) or 11 (day 1) December 2026, UTC.
fn dec(day: u32, hour: u32, minute: u32) -> f64 {
    1_796_860_800_000.0 + f64::from(day) * 24.0 * HOUR + f64::from(hour) * HOUR + f64::from(minute) * 60_000.0
}

fn december(text: &str) -> Made {
    let mut made = Made::default();
    for line in text.lines().skip(1) {
        let v: Vec<f64> = line.split(',').map(|x| x.parse().expect("a number")).collect();
        made.push([v[0], v[1], v[2], v[3], v[4], v[5], v[6]]);
    }
    made
}

/// The 15m chart as the picture had it, with the 1h candles for the rail.
fn stream() -> (Made, Output) {
    let chart = december(include_str!("../testdata/btcusdt_perp_15m_2026-12.csv"));
    let hours = december(include_str!("../testdata/btcusdt_perp_1h_2026-12.csv"));
    let out = run_on(&chart, "15m", &[], &[hours.frame("1h")], dec(1, 12, 50));
    (chart, out)
}

/// The chart's own divergence lines ending from 10 December 15:00 on: on the candles or in the pane.
fn stream_lines(chart: &Made, out: &Output, on_price: bool) -> Vec<(f64, f64, f64, f64)> {
    let mut found: Vec<(f64, f64, f64, f64)> = out
        .lines
        .iter()
        .filter(|l| l.style == 0 && (l.y2 > 1000.0) == on_price && chart.time[l.x2 as usize] >= dec(0, 15, 0))
        .map(|l| (chart.time[l.x1 as usize], l.y1, chart.time[l.x2 as usize], l.y2))
        .collect();
    found.sort_by(|a, b| a.2.total_cmp(&b.2));
    found
}

#[test]
fn the_streams_three_long_divergences_on_the_candles() {
    let (chart, out) = stream();
    assert_eq!(
        stream_lines(&chart, &out, true),
        [(dec(0, 9, 0), 47481.2, dec(0, 16, 0), 47163.0), (dec(0, 9, 0), 47481.2, dec(0, 23, 0), 46666.6), (dec(1, 0, 15), 46713.4, dec(1, 3, 0), 46361.1)]
    );
    let named: Vec<f64> = out.labels.iter().filter(|l| l.text.starts_with("Bull div") && !l.text.contains('h') && !l.text.contains("15m") && chart.time[l.x as usize] >= dec(0, 15, 0)).map(|l| chart.time[l.x as usize]).collect();
    assert_eq!(named, [dec(0, 16, 0), dec(0, 23, 0), dec(1, 3, 0)]);
    assert!(out.labels.iter().all(|l| !l.text.starts_with("Bear div") || chart.time[l.x as usize] < dec(0, 15, 0)), "the picture had no short one");
}

#[test]
fn the_streams_divergence_lines_run_along_the_signal() {
    let (chart, out) = stream();
    let got = stream_lines(&chart, &out, false);
    let want = [(dec(0, 9, 15), -87.5, dec(0, 16, 15), -56.9), (dec(0, 9, 15), -87.5, dec(0, 23, 15), -73.6), (dec(1, 0, 15), -75.7, dec(1, 3, 45), -63.5)];
    assert_eq!(got.len(), 3, "{got:?}");
    for (g, w) in got.iter().zip(want) {
        assert!(g.0 == w.0 && g.2 == w.2 && (g.1 - w.1).abs() < 1.0 && (g.3 - w.3).abs() < 1.0, "{g:?} against {w:?}");
    }
}

#[test]
fn the_streams_one_large_dot() {
    let (chart, out) = stream();
    let mut found = Vec::new();
    for i in (0..chart.time.len()).filter(|&i| chart.time[i] >= dec(0, 15, 0)) {
        found.extend(DOTS.iter().filter(|n| !values(&out, n)[i].is_nan()).map(|n| (chart.time[i], *n)));
    }
    assert_eq!(found, [(dec(0, 16, 15), "Long"), (dec(0, 23, 15), "Long"), (dec(1, 0, 15), "Strong long"), (dec(1, 4, 0), "Long")]);
}

#[test]
fn the_streams_1h_dots_on_the_rail_are_all_one_size() {
    let (chart, out) = stream();
    let v = values(&out, "1h");
    let at: Vec<f64> = (0..chart.time.len()).filter(|&i| chart.time[i] >= dec(0, 15, 0) && !v[i].is_nan()).map(|i| chart.time[i]).collect();
    assert_eq!(at, [dec(0, 20, 0), dec(1, 1, 0), dec(1, 6, 0), dec(1, 10, 0)]);
    assert!(out.plots.iter().all(|p| p.title != "1h strong"));
}
