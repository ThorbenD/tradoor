//! PVSRA against what its reference chart drew on Binance spot (testdata/pvsra_*), 2026-12-11.

use crate::*;

const SOURCE: &str = include_str!("../sources/pvsra.frost");
const HOUR: f64 = 3_600_000.0;
const DAY: f64 = 24.0 * HOUR;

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

    fn first(&self, n: usize) -> Made {
        let cut = |v: &Vec<f64>| v[..n].to_vec();
        Made { time: cut(&self.time), open: cut(&self.open), high: cut(&self.high), low: cut(&self.low), close: cut(&self.close), volume: cut(&self.volume), buy: cut(&self.buy) }
    }

    fn at(&self, time: f64) -> usize {
        self.time.iter().position(|&t| t == time).unwrap_or_else(|| panic!("no bar at {time}"))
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

fn hours() -> Made {
    read(include_str!("../testdata/btcusdt_pvsra_1h.csv"))
}

fn days() -> Made {
    read(include_str!("../testdata/btcusdt_pvsra_1d.csv"))
}

/// The reference's shapes of one kind: name, start, end, top, bottom.
fn shapes(kind: &str) -> Vec<(String, f64, f64, f64, f64)> {
    include_str!("../testdata/pvsra_reference_shapes.csv")
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(',').collect();
            let n = |i: usize| f[i].parse::<f64>().expect("a number");
            (f[0] == kind).then(|| (f[1].to_string(), n(2), n(3), n(4), n(5)))
        })
        .collect()
}

/// The reference's values: bar time, name, value.
fn reference() -> Vec<(f64, String, f64)> {
    include_str!("../testdata/pvsra_reference.csv")
        .lines()
        .skip(1)
        .map(|l| {
            let f: Vec<&str> = l.split(',').collect();
            (f[0].parse().unwrap(), f[1].to_string(), f[2].parse().unwrap())
        })
        .collect()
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

fn run_on(chart: &Made, tf: &str, set: &[(&str, f64)], series: &[FrameBars], now: f64) -> Output {
    run_frames(SOURCE, &settings(set), &chart.bars(), &Frames { chart: tf, now, forming: true, series }, 2).unwrap_or_else(|e| panic!("{e}"))
}

/// Over the 1h candles with the daily ones beside, every bar closed.
fn ran(set: &[(&str, f64)]) -> Output {
    let daily = days();
    run_on(&hours(), "1h", set, &[daily.frame("1d")], f64::INFINITY)
}

fn values<'a>(out: &'a Output, title: &str) -> &'a [f64] {
    &out.plots.iter().find(|p| p.title == title).unwrap_or_else(|| panic!("no plot {title}")).values
}

const TABS: [&str; 7] = ["Candles", "Zones", "POC", "EMA", "Levels", "Ranges", "Sessions"];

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
    assert_eq!(tabs, TABS);
}

#[test]
fn defaults_are_the_specs() {
    let inputs = describe(SOURCE).unwrap().inputs;
    let value = |name: &str| inputs.iter().find(|i| i.name == name).unwrap_or_else(|| panic!("no setting {name}")).value;
    for (name, want) in [("lookback", 10.0), ("maxZones", 100.0), ("pocPivot", 3.0), ("pocHighs", 2.0), ("pocLows", 2.0), ("adrLen", 14.0), ("awrLen", 4.0), ("amrLen", 6.0), ("rdLen", 15.0), ("rwLen", 13.0), ("doHistory", 2.0), ("dayHLDays", 2.0), ("wilWeeks", 1.0), ("frankfurtOn", 0.0), ("showAdr", 1.0), ("showAwr", 0.0), ("adrTable", 0.0)] {
        assert_eq!(value(name), want, "{name}");
    }
}

#[test]
fn it_fits_the_limits_of_a_script() {
    let d = describe(SOURCE).unwrap();
    assert!(d.inputs.len() <= MAX_INPUTS && d.plots.len() <= MAX_PLOTS && SOURCE.len() <= MAX_SOURCE, "{} settings, {} plots, {} characters", d.inputs.len(), d.plots.len(), SOURCE.len());
    let out = ran(&[]);
    assert!(!out.boxes.is_empty() && !out.lines.is_empty() && !out.labels.is_empty());
}

/// A box's colour without its transparency, by the reference's name for its class.
fn class_colour(name: &str) -> u32 {
    match name {
        "climax_down" => 0xff52_5200,
        "climax_up" => 0x00e6_7600,
        "rising_down" => 0xe040_fb00,
        "rising_up" => 0x2962_ff00,
        other => panic!("class {other}"),
    }
}

/// The zones as drawn: start time, top, bottom, colour without its transparency.
fn zones(out: &Output, made: &Made) -> Vec<(f64, f64, f64, u32)> {
    out.boxes.iter().map(|b| (made.time[b.x1 as usize], b.y1.max(b.y2), b.y1.min(b.y2), b.fill & 0xffff_ff00)).collect()
}

#[test]
fn zones_are_those_of_the_reference() {
    let (made, out) = (hours(), ran(&[]));
    let want = shapes("zone");
    let since = want.iter().map(|z| z.1).fold(f64::MAX, f64::min);
    let got: Vec<_> = zones(&out, &made).into_iter().filter(|z| z.0 >= since).collect();
    assert_eq!(got.len(), want.len(), "{} zones, the reference has {}", got.len(), want.len());
    for (name, start, _, top, bottom) in want {
        let found = got.iter().find(|z| z.0 == start).unwrap_or_else(|| panic!("no zone at {start}"));
        assert!((found.1 - top).abs() < 0.005 && (found.2 - bottom).abs() < 0.005, "{start}: {}-{} against {bottom}-{top}", found.2, found.1);
        assert_eq!(found.3, class_colour(&name), "{start}: {name}");
    }
}

#[test]
fn zone_part_and_filling_follow_their_settings() {
    let (made, usual) = (hours(), ran(&[]));
    let wicks = ran(&[("zonePart", 1.0)]);
    let by_body = ran(&[("zoneCleared", 1.0)]);
    assert_ne!(zones(&usual, &made), zones(&wicks, &made));
    // Bodies fill less than wicks: no zone smaller, some larger or still open.
    let (a, b) = (zones(&usual, &made), zones(&by_body, &made));
    assert!(b.len() >= a.len() && a != b);
    assert!(a.iter().all(|z| b.iter().any(|y| y.0 == z.0 && y.1 - y.2 >= z.1 - z.2 - 1e-9)));
    assert!(ran(&[("showZones", 0.0)]).boxes.is_empty());
}

#[test]
fn at_most_the_set_number_of_zones_stay_open() {
    // The oldest is let go as a new one comes, filled or not later: so at most, never more.
    let out = ran(&[("maxZones", 5.0)]);
    assert!((1..=5).contains(&out.boxes.len()), "{}", out.boxes.len());
    let made = hours();
    let all = zones(&ran(&[]), &made);
    assert!(zones(&out, &made).iter().all(|z| all.contains(z)), "each as it is among all of them");
}

#[test]
fn zones_run_to_the_newest_bar_or_stay_one_bar_wide() {
    let (made, out) = (hours(), ran(&[]));
    let last = made.time.len() - 1;
    assert!(out.boxes.iter().all(|b| b.x2 as usize == last));
    assert!(ran(&[("extendZones", 0.0)]).boxes.iter().all(|b| b.x2 == b.x1 + 1.0));
}

#[test]
fn closed_candles_keep_their_colour_when_more_arrive() {
    let made = hours();
    let n = made.time.len();
    let short = run_on(&made.first(n - 500), "1h", &[], &[], f64::INFINITY);
    let long = run_on(&made, "1h", &[], &[], f64::INFINITY);
    let (a, b) = (short.bar_colors.expect("colours"), long.bar_colors.expect("colours"));
    // Past the 6000 the script works out, bars have none.
    assert!(a[n - 1500..n - 500] == b[n - 1500..n - 500]);
}

/// The plot each of the reference's names stands in.
fn plot_of_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "ema13" => "13 EMA",
        "ema50" => "50 EMA",
        "ema200" => "200 EMA",
        "ema800" => "800 EMA",
        "dema13" => "13 EMA longer",
        "dema50" => "50 EMA longer",
        "dema200" => "200 EMA longer",
        _ => return None,
    })
}

#[test]
fn emas_match_the_reference() {
    let (made, out) = (hours(), ran(&[]));
    let mut seen = 0;
    let mut off = Vec::new();
    for (time, name, want) in reference() {
        let Some(plot) = plot_of_name(&name) else { continue };
        let got = values(&out, plot)[made.at(time)];
        seen += 1;
        if !((got - want).abs() <= want * 0.0005) {
            off.push(format!("{name} at {time}: {got} against {want}"));
        }
    }
    assert!(seen >= 40, "{seen} values compared");
    assert!(off.is_empty(), "{} of {seen} differ:\n{}", off.len(), off.join("\n"));
}

#[test]
fn the_ema_sets_show_what_they_name() {
    let shown = |out: &Output, title: &str| values(out, title).iter().any(|v| v.is_finite());
    let usual = ran(&[]);
    assert!(shown(&usual, "13 EMA") && shown(&usual, "800 EMA") && !shown(&usual, "5 EMA") && !shown(&usual, "100 EMA"));
    assert!(shown(&usual, "13 EMA longer") && !shown(&usual, "800 EMA longer") && !shown(&usual, "Own EMA 1"));
    let all = ran(&[("emaSet", 2.0), ("htfSet", 2.0)]);
    assert!(shown(&all, "5 EMA") && shown(&all, "100 EMA") && shown(&all, "800 EMA longer"));
    let off = ran(&[("emaSet", 0.0), ("htfSet", 0.0)]);
    assert!(!shown(&off, "13 EMA") && !shown(&off, "13 EMA longer"));
    assert!(off.frames.is_empty(), "nothing asks for the longer timeframe: {:?}", off.frames);
}

#[test]
fn own_emas_take_their_length() {
    let out = ran(&[("ema1On", 1.0), ("ema1Len", 50.0), ("htf1On", 1.0), ("htf1Len", 50.0)]);
    let same = |a: &str, b: &str| values(&out, a).iter().zip(values(&out, b)).all(|(x, y)| (x.is_nan() && y.is_nan()) || x == y);
    assert!(same("Own EMA 1", "50 EMA") && same("Own EMA 1 longer", "50 EMA longer"));
}

#[test]
fn a_short_history_draws_no_ema_and_no_name() {
    let (made, daily) = (hours().first(40), days().first(4));
    let out = run_on(&made, "1h", &[], &[daily.frame("1d")], f64::INFINITY);
    assert!(values(&out, "800 EMA").iter().all(|v| v.is_nan()) && values(&out, "200 EMA longer").iter().all(|v| v.is_nan()));
    assert!(out.labels.iter().all(|l| !l.text.starts_with("800 Ema") && !l.text.starts_with("200 Ema") && !l.text.contains("NaN")));
}
