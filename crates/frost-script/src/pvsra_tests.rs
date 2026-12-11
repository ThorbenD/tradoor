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

/// The daily candles, and the one of the chart's newest day as far as the exchange's hours have
/// made it by the chart's newest bar, however few of them the chart itself holds.
fn days_to(chart: &Made) -> Made {
    let newest = chart.time[chart.time.len() - 1];
    let all = hours();
    let chart = &all.first(all.time.iter().take_while(|&&t| t <= newest).count());
    let today = (newest / DAY).floor() * DAY;
    let mut daily = days();
    let n = daily.time.iter().take_while(|&&t| t < today).count();
    daily = daily.first(n);
    let from = chart.time.iter().position(|&t| t >= today).expect("hours of that day");
    let to = chart.time.len();
    daily.push([today, chart.open[from], chart.high[from..to].iter().copied().fold(f64::MIN, f64::max), chart.low[from..to].iter().copied().fold(f64::MAX, f64::min), chart.close[to - 1], chart.volume[from..to].iter().sum(), -1.0]);
    daily
}

/// Over the 1h candles with the longer ones a host gives beside them.
fn ran(set: &[(&str, f64)]) -> Output {
    hosted(&hours(), set)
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
    let off = ran(&[("emaSet", 0.0), ("htfSet", 0.0), ("htf", 0.0)]);
    assert!(!shown(&off, "13 EMA") && !shown(&off, "13 EMA longer"));
    assert!(!off.frames.contains(&"4h".to_string()), "nothing asks for the EMAs' timeframe: {:?}", off.frames);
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

/// The name a level carries on the chart, by the reference's name for it.
fn label_of(name: &str) -> Option<&'static str> {
    Some(match name {
        "day_open" => "Daily Open",
        "yday_hi" => "YDay Hi",
        "yday_lo" => "YDay Lo",
        "lweek_hi" => "LWeek Hi",
        "lweek_lo" => "LWeek Lo",
        "pp" => "PP",
        "r1" => "R1",
        "r2" => "R2",
        "r3" => "R3",
        "s1" => "S1",
        "s2" => "S2",
        "s3" => "S3",
        "m0" => "M0",
        "m1" => "M1",
        "m2" => "M2",
        "m3" => "M3",
        "m4" => "M4",
        "m5" => "M5",
        "psy_hi" => "Psy-Hi",
        "psy_lo" => "Psy-Lo",
        "wil_hi" => "WIL-Hi",
        "wil_lo" => "WIL-Lo",
        _ => return None,
    })
}

/// The chart as it stood when bar `time` had closed, with the longer candles as they stood then.
fn as_at(time: f64) -> Output {
    let made = hours();
    hosted(&made.first(made.at(time) + 1), &[])
}

#[test]
fn levels_are_those_of_the_reference() {
    let all = reference();
    let mut times: Vec<f64> = all.iter().map(|r| r.0).collect();
    times.dedup();
    let (mut seen, mut off) = (0, Vec::new());
    for time in times {
        let out = as_at(time);
        for (_, name, want) in all.iter().filter(|r| r.0 == time) {
            let Some(text) = label_of(name) else { continue };
            // The window the Psy or WIL is taken over may still be open, its name saying so.
            let found = out.labels.iter().find(|l| l.text == text || l.text == format!("{text} …"));
            seen += 1;
            match found {
                Some(l) if (l.y - want).abs() <= 0.011 => {}
                other => off.push(format!("{name} at {time}: {:?} against {want}", other.map(|l| l.y))),
            }
        }
    }
    assert!(seen >= 100, "{seen} compared");
    assert!(off.is_empty(), "{} of {seen} differ:\n{}", off.len(), off.join("\n"));
}

#[test]
fn past_opens_and_days_stay_as_many_as_asked() {
    let at_midnight = |out: &Output, colour: u32| out.lines.iter().filter(|l| l.color == colour && l.y1 == l.y2).count();
    const OPEN: u32 = 0xe0e3_ebff;
    const YESTERDAY: u32 = 0x2962_ffff;
    // PP shares the daily open's colour: pivots off.
    let none = [("showR1", 0.0), ("showR2", 0.0), ("showR3", 0.0), ("showM", 0.0)];
    let with = |more: &[(&str, f64)]| {
        let mut set = none.to_vec();
        set.extend_from_slice(more);
        ran(&set)
    };
    assert_eq!(at_midnight(&with(&[]), OPEN), 3, "today's and two past");
    assert_eq!(at_midnight(&with(&[("doHistory", 0.0)]), OPEN), 1);
    assert_eq!(at_midnight(&with(&[("doHistory", 5.0)]), OPEN), 6);
    assert_eq!(at_midnight(&with(&[]), YESTERDAY), 6);
    assert_eq!(at_midnight(&with(&[("dayHLDays", 0.0)]), YESTERDAY), 2);
}

#[test]
fn each_level_has_its_own_switch() {
    let text = |set: &[(&str, f64)]| ran(set).labels.iter().map(|l| l.text.clone()).collect::<Vec<_>>();
    for (name, gone) in [("showDO", "Daily Open"), ("showDayHL", "YDay Hi"), ("showWeekHL", "LWeek Hi"), ("showPsy", "Psy-Hi"), ("showR1", "R1"), ("showR2", "S2"), ("showR3", "R3"), ("showM", "M3"), ("showWil", "WIL-Hi")] {
        assert!(text(&[]).iter().any(|t| t == gone), "{gone} shown as it comes");
        assert!(!text(&[(name, 0.0)]).iter().any(|t| t == gone), "{name}");
    }
    for (name, gone) in [("doLabel", "Daily Open"), ("dayLabels", "YDay Lo"), ("weekLabels", "LWeek Lo"), ("psyLabels", "Psy-Lo"), ("pivotLabels", "PP"), ("mLabels", "M0"), ("wilLabels", "WIL-Lo")] {
        assert!(!text(&[(name, 0.0)]).iter().any(|t| t == gone), "{name}");
    }
}

#[test]
fn a_daily_chart_draws_no_intraday_level_and_no_session() {
    let daily = days();
    let out = run_on(&daily, "1d", &[], &[], f64::INFINITY);
    assert!(out.lines.is_empty(), "{} lines", out.lines.len());
    assert!(out.labels.iter().all(|l| l.text.contains("Ema")), "{:?}", out.labels.iter().map(|l| &l.text).collect::<Vec<_>>());
}

fn at_name(out: &Output, text: &str) -> f64 {
    out.labels.iter().find(|l| l.text == text).unwrap_or_else(|| panic!("no {text}: {:?}", out.labels.iter().map(|l| &l.text).collect::<Vec<_>>())).y
}

const RANGES_ON: [(&str, f64); 4] = [("showAwr", 1.0), ("showAmr", 1.0), ("showRd", 1.0), ("showRw", 1.0)];

#[test]
fn ranges_are_those_of_the_reference() {
    // ADR at each bar read; the others as the reference showed them over the newest bar.
    let (mut seen, mut off) = (0, Vec::new());
    for (time, name, want) in reference().into_iter().filter(|r| r.1.starts_with("adr_")) {
        let got = at_name(&as_at(time), if name == "adr_hi" { "Hi-ADR" } else { "Lo-ADR" });
        seen += 1;
        if (got - want).abs() > 0.011 {
            off.push(format!("{name} at {time}: {got} against {want}"));
        }
    }
    assert!(seen == 16 && off.is_empty(), "{seen}: {off:?}");
    let out = ran(&RANGES_ON);
    for (text, want) in [("Hi-ADR", 50304.72), ("Lo-ADR", 43347.97), ("Hi-AWR", 58899.88), ("Lo-AWR", 38067.93), ("Hi-AMR", 61500.00), ("Lo-AMR", 45879.24), ("Hi-RD", 50145.66), ("Lo-RD", 43507.03), ("Hi-RW", 53935.11), ("Lo-RW", 43032.70)] {
        assert!((at_name(&out, text) - want).abs() <= 0.011, "{text}: {} against {want}", at_name(&out, text));
    }
}

#[test]
fn from_the_open_a_range_reaches_both_ways_from_it() {
    let out = ran(&[("adrFromOpen", 1.0), ("showRd", 1.0), ("rdFromOpen", 1.0)]);
    let open = at_name(&out, "Daily Open");
    for name in ["ADR", "RD"] {
        let (hi, lo) = (at_name(&out, &format!("Hi-{name}")), at_name(&out, &format!("Lo-{name}")));
        assert!((hi - open - (open - lo)).abs() < 1e-6 && hi > open, "{name}");
    }
}

#[test]
fn a_range_says_its_size_where_asked() {
    let has = |set: &[(&str, f64)], start: &str| ran(set).labels.iter().any(|l| l.text.starts_with(start));
    assert!(has(&[], "ADR 4093.19"), "ADR's size as it comes");
    assert!(!has(&[("adrRangeLabel", 0.0)], "ADR "));
    assert!(has(&[("showRd", 1.0), ("rdRangeLabel", 1.0)], "RD 3934.13"));
    assert!(!has(&[("adrLabels", 0.0)], "Hi-ADR"));
    assert!(!has(&[("showAdr", 0.0)], "Hi-ADR") && !has(&[("showAdr", 0.0)], "ADR "));
}

#[test]
fn the_table_lists_what_is_ticked() {
    assert!(ran(&[]).table.is_none());
    let cells = |set: &[(&str, f64)]| ran(set).table.map(|t| t.cells.iter().map(|c| c.text.clone()).collect::<Vec<_>>()).unwrap_or_default();
    assert_eq!(cells(&[("adrTable", 1.0)]), ["ADR ticks", "409319"]);
    assert_eq!(cells(&[("adrTable", 1.0), ("adrTableMoney", 1.0), ("adrTablePips", 0.0), ("rdTableMoney", 1.0), ("rdTablePips", 1.0)]), ["ADR", "4093.19", "RD ticks", "393413", "RD", "3934.13"]);
}

#[test]
fn too_little_history_draws_no_range() {
    let out = run_on(&hours().first(100), "1h", &RANGES_ON, &[], f64::INFINITY);
    assert!(out.labels.iter().all(|l| !l.text.contains("ADR") && !l.text.contains("AWR") && !l.text.contains("AMR") && !l.text.contains("NaN")), "{:?}", out.labels.iter().map(|l| &l.text).collect::<Vec<_>>());
}

/// A session's two lines by its colour: start time, end time, high, low.
fn session_lines(out: &Output, made: &Made, colour: u32) -> Option<(f64, f64, f64, f64)> {
    let found: Vec<_> = out.lines.iter().filter(|l| l.color == colour && l.y1 == l.y2 && l.style != 0).collect();
    let time = |x: f64| made.time.get(x as usize).copied().unwrap_or(f64::NAN);
    let first = found.first()?;
    let top = found.iter().map(|l| l.y1).fold(f64::MIN, f64::max);
    let bottom = found.iter().map(|l| l.y1).fold(f64::MAX, f64::min);
    Some((time(first.x1), time(first.x2), top, bottom))
}

const SESSION_COLOURS: [(&str, u32); 7] = [("london", 0x787b_86ff), ("newyork", 0xfd54_57ff), ("tokyo", 0x50ae_55ff), ("hongkong", 0x807f_17ff), ("sydney", 0x25e4_7bff), ("eu_brinks", 0xffeb_3bff), ("us_brinks", 0xffeb_3bff)];

#[test]
fn each_session_spans_the_reference_hours_with_its_high_and_low() {
    let made = hours();
    for (name, start, end, top, bottom) in shapes("session") {
        // EU and US Brinks share a colour: each looked at alone.
        let alone: Vec<(&str, f64)> = match name.as_str() {
            "eu_brinks" => vec![("usBrinksOn", 0.0)],
            "us_brinks" => vec![("euBrinksOn", 0.0)],
            _ => Vec::new(),
        };
        let colour = SESSION_COLOURS.iter().find(|s| s.0 == name).unwrap_or_else(|| panic!("{name}")).1;
        // As it stood on the session's last bar read: its end, or the newest bar of the data.
        let upto = made.time.iter().rposition(|&t| t <= end).unwrap();
        let chart = made.first(upto + 1);
        let out = run_on(&chart, "1h", &alone, &[], f64::INFINITY);
        let got = session_lines(&out, &chart, colour).unwrap_or_else(|| panic!("no {name}"));
        assert_eq!((got.0, got.1), (start, end.min(made.time[upto])), "{name}");
        // The reference read a bar still forming for a session in progress.
        if end <= made.time[upto] {
            assert!((got.2 - top).abs() < 0.005 && (got.3 - bottom).abs() < 0.005, "{name}: {}-{} against {bottom}-{top}", got.3, got.2);
        }
    }
}

/// The hour (UTC) the latest London lines begin, over hourly bars ending on `day` at midnight.
fn london_hour(end: f64) -> f64 {
    let mut made = Made::default();
    for i in 0..48 {
        let t = end - (48 - i) as f64 * HOUR;
        made.push([t, 100.0, 101.0, 99.0, 100.0, 10.0, 5.0]);
    }
    let out = run_on(&made, "1h", &[], &[], f64::INFINITY);
    let (start, ..) = session_lines(&out, &made, SESSION_COLOURS[0].1).expect("London");
    (start % DAY) / HOUR
}

#[test]
fn summer_time_moves_london_with_its_clock() {
    // Midnight UTC after Wednesday 10 March 2027, and after Wednesday 7 April 2027.
    let march = 1_804_723_200_000.0;
    assert_eq!(london_hour(march), 8.0);
    assert_eq!(london_hour(march + 28.0 * DAY), 7.0);
}

#[test]
fn no_session_on_a_weekend_unless_asked() {
    let made = hours();
    // Up to Sunday 6 December 2026, 20:00 UTC.
    let chart = made.first(made.at(1_796_587_200_000.0) + 1);
    let begins = |set: &[(&str, f64)]| session_lines(&run_on(&chart, "1h", set, &[], f64::INFINITY), &chart, SESSION_COLOURS[0].1).expect("London").0;
    assert_eq!(begins(&[]) % DAY / HOUR, 8.0);
    assert!(begins(&[("sessionWeekends", 1.0)]) > begins(&[]) + DAY, "Sunday's own, not Friday's");
}

#[test]
fn sessions_have_their_switches() {
    let made = hours();
    let drawn = |set: &[(&str, f64)], colour: u32| session_lines(&ran(set), &made, colour).is_some();
    assert!(!drawn(&[], 0xff98_00ff) && drawn(&[("frankfurtOn", 1.0)], 0xff98_00ff), "Frankfurt off as it comes");
    for (name, colour) in [("londonOn", 0x787b_86ff), ("newYorkOn", 0xfd54_57ff), ("tokyoOn", 0x50ae_55ff), ("hongKongOn", 0x807f_17ff), ("sydneyOn", 0x25e4_7bff), ("showSessions", 0x787b_86ff)] {
        assert!(drawn(&[], colour) && !drawn(&[(name, 0.0)], colour), "{name}");
    }
    let named = |set: &[(&str, f64)], text: &str| ran(set).labels.iter().any(|l| l.text == text);
    assert!(named(&[], "Tokyo") && !named(&[("tokyoLabel", 0.0)], "Tokyo") && !named(&[("sessionLabels", 0.0)], "London"));
}

#[test]
fn no_session_on_bars_longer_than_an_hour() {
    let made = hours();
    let four = Made { time: made.time.iter().step_by(4).copied().collect(), open: made.open.iter().step_by(4).copied().collect(), high: made.high.iter().step_by(4).copied().collect(), low: made.low.iter().step_by(4).copied().collect(), close: made.close.iter().step_by(4).copied().collect(), volume: made.volume.iter().step_by(4).copied().collect(), buy: made.buy.iter().step_by(4).copied().collect() };
    let out = run_on(&four, "4h", &[], &[], f64::INFINITY);
    assert!(SESSION_COLOURS.iter().all(|s| session_lines(&out, &four, s.1).is_none()));
}

fn minutes() -> Made {
    read(include_str!("../testdata/btcusdt_pvsra_1m_poc.csv"))
}

/// `src` over the hourly candles up to `upto` bars, given the one-minute ones where asked.
fn poc_run(src: &str, chart: &Made, inner: Option<&Made>) -> Output {
    let series: Vec<FrameBars> = inner.map(|m| m.frame("intra")).into_iter().collect();
    run_frames(src, &[], &chart.bars(), &Frames { chart: "1h", now: f64::INFINITY, forming: true, series: &series }, 2).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn intrapoc_gives_the_references_points_of_control() {
    let (made, inner) = (hours(), minutes());
    let want = shapes("poc");
    assert_eq!(want.len(), 4);
    for (_, start, _, price, _) in want {
        let out = poc_run(&format!("plot(intrapoc({start}), \"p\")"), &made, Some(&inner));
        let got = *values(&out, "p").last().unwrap();
        assert!((got - price).abs() < 1e-6, "{start}: {got} against {price}");
        assert!(values(&out, "p")[..made.time.len() - 1].iter().all(|v| v.is_nan()), "the newest bar alone reads it");
        assert!(out.minutes.is_empty(), "nothing more asked: {:?}", out.minutes);
    }
}

#[test]
fn intrapoc_asks_for_the_minutes_it_was_not_given() {
    let made = hours();
    let start = shapes("poc")[0].1;
    let src = format!("a = intrapoc({start})\nb = intrapoc({start})\nplot(a, \"p\")\nplot(intrapoc(na), \"q\")");
    let out = poc_run(&src, &made, None);
    assert!(values(&out, "p").iter().all(|v| v.is_nan()));
    assert_eq!(out.minutes, [start], "asked once, and not for a time that is none");
    // A candle longer than a day is not looked into.
    let daily = days();
    let weekly = |v: &Vec<f64>| v.iter().step_by(7).copied().collect::<Vec<_>>();
    let weeks = Made { time: weekly(&daily.time), open: weekly(&daily.open), high: weekly(&daily.high), low: weekly(&daily.low), close: weekly(&daily.close), volume: weekly(&daily.volume), buy: weekly(&daily.buy) };
    let long = run_frames("plot(intrapoc(time[1]), \"p\")", &[], &weeks.bars(), &Frames { chart: "1w", now: f64::INFINITY, forming: true, series: &[] }, 2).unwrap();
    assert!(long.minutes.is_empty());
}

#[test]
fn a_session_reads_the_minutes_once_they_come() {
    let (made, inner) = (hours().first(500), minutes());
    let mut chart = made.clone();
    let start = shapes("poc")[0].1;
    let src_held = format!("plot(intrapoc({start}), \"p\")");
    let mut session = Session::new(&src_held, &[]).unwrap_or_else(|e| panic!("{e}"));
    let none = Frames { chart: "1h", now: f64::INFINITY, forming: true, series: &[] };
    let first = session.run(&chart.bars(), &none, 2).unwrap();
    assert!(values(&first, "p").iter().all(|v| v.is_nan()));
    let series = [inner.frame("intra")];
    let with = Frames { chart: "1h", now: f64::INFINITY, forming: true, series: &series };
    chart.close[499] += 1.0;
    let second = session.run(&chart.bars(), &with, 2).unwrap();
    assert_eq!(format!("{second:?}"), format!("{:?}", run_frames(&src_held, &[], &chart.bars(), &with, 2).unwrap()));
    assert!(values(&second, "p")[499].is_finite());
}

/// The marks as drawn: start time and price of the lines in the POC colour.
fn poc_lines(out: &Output, made: &Made) -> Vec<(f64, f64)> {
    let mut found: Vec<(f64, f64)> = out.lines.iter().filter(|l| l.color == 0xff74_7480).map(|l| (made.time[l.x1 as usize], l.y1)).collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found
}

/// The script given the minutes of every hour it asks for among `inner`'s, as a host would.
fn with_minutes(set: &[(&str, f64)], chart: &Made, inner: &Made) -> Output {
    let daily = days();
    run_on(chart, "1h", set, &[daily.frame("1d"), inner.frame("intra")], f64::INFINITY)
}

/// Every hour the script asks about, from the reference's four and the two it labels.
fn six_hours() -> Made {
    read(include_str!("../testdata/btcusdt_pvsra_1m_poc.csv"))
}

#[test]
fn poc_marks_are_the_references() {
    let (made, inner) = (hours(), six_hours());
    let out = with_minutes(&[], &made, &inner);
    let mut want: Vec<(f64, f64)> = shapes("poc").into_iter().map(|s| (s.1, s.3)).collect();
    want.sort_by(|a, b| a.0.total_cmp(&b.0));
    let got = poc_lines(&out, &made);
    assert_eq!(got.len(), 4, "{got:?}");
    assert!(got.iter().zip(&want).all(|(a, b)| a.0 == b.0 && (a.1 - b.1).abs() < 1e-6), "{got:?} against {want:?}");
    assert!(out.lines.iter().filter(|l| l.color == 0xff74_7480).all(|l| l.x2 as usize == made.time.len() - 1), "run to the newest bar");
    // Where the point of control is not in the wick the turn left, the reference says so instead:
    // on 10 December 13:00 and 8 December 16:00, at the middle of that wick.
    let said: Vec<(f64, f64)> = out.labels.iter().filter(|l| l.text == "POC In Body").map(|l| (made.time[l.x as usize], l.y)).collect();
    assert!(said.len() == 2 && said.iter().any(|s| (s.1 - 48532.915).abs() < 1e-6) && said.iter().any(|s| (s.1 - 46238.735).abs() < 1e-6), "{said:?}");
}

#[test]
fn highs_and_lows_shown_are_counted_apart() {
    let (made, inner) = (hours(), six_hours());
    let n = |set: &[(&str, f64)]| poc_lines(&with_minutes(set, &made, &inner), &made).len();
    assert_eq!((n(&[("pocHighs", 1.0)]), n(&[("pocLows", 0.0)]), n(&[("pocHighs", 0.0), ("pocLows", 1.0)])), (3, 2, 1));
    assert_eq!(n(&[("showPoc", 0.0)]), 0);
    assert!(with_minutes(&[("showPoc", 0.0)], &made, &inner).minutes.is_empty(), "off, nothing is asked for");
}

#[test]
fn without_the_minutes_it_asks_and_marks_nothing() {
    let out = ran(&[]);
    assert!(poc_lines(&out, &hours()).is_empty() && out.labels.iter().all(|l| l.text != "POC In Body"));
    assert!((4..=MAX_INSIDE).contains(&out.minutes.len()), "{} hours asked", out.minutes.len());
}

#[test]
fn an_unconfirmed_turn_is_not_asked_about() {
    let made = hours();
    // The reference's high of 6 December 12:00, two bars later: one short of confirmed.
    let at = made.at(1_796_558_400_000.0);
    let early = run_on(&made.first(at + 3), "1h", &[], &[], f64::INFINITY);
    assert!(!early.minutes.contains(&made.time[at]), "{:?}", early.minutes);
    assert!(run_on(&made.first(at + 4), "1h", &[], &[], f64::INFINITY).minutes.contains(&made.time[at]));
}

/// Bars `from..to`.
fn span(of: &Made, from: usize, to: usize) -> Made {
    let cut = |v: &Vec<f64>| v[from..to].to_vec();
    Made { time: cut(&of.time), open: cut(&of.open), high: cut(&of.high), low: cut(&of.low), close: cut(&of.close), volume: cut(&of.volume), buy: cut(&of.buy) }
}

/// Four made-up "minutes" inside each hour, so every bar can be looked into.
fn inside_every(of: &Made) -> Made {
    let mut out = Made::default();
    for i in 0..of.time.len() {
        let (h, l, v) = (of.high[i], of.low[i], of.volume[i]);
        for (k, (a, b, share)) in [(l, h, 0.1), (l, l + (h - l) * 0.2, 0.3), (h - (h - l) * 0.15, h, 0.4), ((l + h) / 2.0, (l + h) / 2.0, 0.2)].into_iter().enumerate() {
            out.push([of.time[i] + k as f64 * 60_000.0, a, b, a, b, v * share, -1.0]);
        }
    }
    out
}

/// Bars folded into ones `every` long.
fn folded(of: &Made, every: f64) -> Made {
    let mut out = Made::default();
    for i in 0..of.time.len() {
        let start = (of.time[i] / every).floor() * every;
        if out.time.last() == Some(&start) {
            let k = out.time.len() - 1;
            out.high[k] = out.high[k].max(of.high[i]);
            out.low[k] = out.low[k].min(of.low[i]);
            out.close[k] = of.close[i];
            out.volume[k] += of.volume[i];
        } else {
            out.push([start, of.open[i], of.high[i], of.low[i], of.close[i], of.volume[i], -1.0]);
        }
    }
    out
}

/// A world to look at the script in: its chart, and everything it may ask for.
struct World {
    chart: Made,
    four: Made,
    given: [(&'static str, Made); 4],
    inner: Made,
}

impl World {
    fn new(chart: Made) -> World {
        let all = hours();
        let upto = |m: Made| {
            let n = m.time.iter().take_while(|&&t| t <= *chart.time.last().unwrap()).count();
            m.first(n)
        };
        World { four: upto(folded(&all, 4.0 * HOUR)), given: longer(&chart), inner: inside_every(&chart), chart }
    }

    fn run(&self, set: &[(&str, f64)]) -> String {
        let [(_, daily), (_, weekly), (_, months), (_, hourly)] = &self.given;
        let series = [self.four.frame("4h"), daily.frame("1d"), weekly.frame("1w"), months.frame("1M"), hourly.frame("1h"), self.inner.frame("intra")];
        format!("{:?}", run_on(&self.chart, "1h", set, &series, f64::INFINITY))
    }
}

#[test]
fn everything_on_keeps_under_the_limits() {
    let world = World::new(hours());
    let inputs = describe(SOURCE).unwrap().inputs;
    let mut set: Vec<(&str, f64)> = inputs.iter().filter(|i| i.kind == InputKind::Bool).map(|i| (i.name.as_str(), 1.0)).collect();
    set.extend([("maxZones", 150.0), ("doHistory", 30.0), ("dayHLDays", 30.0), ("wilWeeks", 8.0), ("pocHighs", 10.0), ("pocLows", 10.0), ("emaSet", 2.0), ("emaLabels", 2.0), ("htfSet", 2.0), ("htfLabels", 2.0)]);
    let given = longer(&world.chart);
    let mut series: Vec<FrameBars> = given.iter().map(|(tf, m)| m.frame(tf)).collect();
    series.push(world.inner.frame("intra"));
    let out = run_on(&world.chart, "1h", &set, &series, f64::INFINITY);
    assert!(out.lines.len() < MAX_LINES && out.labels.len() < MAX_LABELS && out.boxes.len() < MAX_BOXES, "{} lines, {} labels, {} boxes", out.lines.len(), out.labels.len(), out.boxes.len());
    // Nothing pushed out: the newest of each kind is still there.
    let has = |t: &str| out.labels.iter().any(|l| l.text == t);
    assert!(has("Daily Open") && has("London") && has("Hi-ADR") && has("WIL-Hi") && has("13 Ema 1D") && has("POC"), "{:?}", out.labels.iter().map(|l| &l.text).collect::<Vec<_>>());
    let alone = ran(&[("maxZones", 150.0)]);
    assert_eq!(out.boxes.len(), alone.boxes.len(), "as many zones as with the rest off");
}

#[test]
fn the_six_alerts_fire_where_they_say() {
    let (made, out) = (hours(), ran(&[]));
    let hits = |k: usize| out.marks[out.alerts[k].mark].hits.iter().enumerate().filter(|(_, h)| **h).map(|(i, _)| i).collect::<Vec<_>>();
    assert_eq!(out.alerts.len(), 6);
    assert_eq!(out.unmarked.len(), 6, "no dots over the candles: the colours say it");
    let colours = out.bar_colors.as_ref().expect("colours");
    let from = made.time.len() - 6000;
    let coloured = |a: u32, b: u32| (from..made.time.len()).filter(|&i| colours[i] == a || colours[i] == b).collect::<Vec<_>>();
    assert_eq!(hits(0), coloured(0x00e6_76ff, 0xff52_52ff), "climax");
    assert_eq!(hits(1), coloured(0x2962_ffff, 0xe040_fbff), "rising");
    // The day's range and the week's window, worked out here from the bars the script runs over.
    let day = |t: f64| (t / DAY).floor() as i64;
    let (mut ranges, mut adr_up, mut adr_down, mut wil_up, mut wil_down) = (Vec::<f64>::new(), vec![], vec![], vec![], vec![]);
    let (mut open, mut high, mut low) = (f64::NAN, f64::NAN, f64::NAN);
    let (mut wil_high, mut wil_low, mut was) = (f64::NAN, f64::NAN, false);
    let (mut hi_before, mut lo_before) = (f64::NAN, f64::NAN);
    for i in from..made.time.len() {
        let t = made.time[i];
        let (o, h, l, c) = (made.open[i], made.high[i], made.low[i], made.close[i]);
        let before = if i > from { made.close[i - 1] } else { f64::NAN };
        if i == from || day(t) != day(made.time[i - 1]) {
            let daily = days();
            ranges = (0..daily.time.len()).filter(|&k| daily.time[k] + DAY <= t).map(|k| daily.high[k] - daily.low[k]).collect();
            (open, high, low) = (o, h, l);
        } else {
            (high, low) = (high.max(h), low.min(l));
        }
        let adr = if ranges.len() >= 14 { ranges[ranges.len() - 14..].iter().sum::<f64>() / 14.0 } else { f64::NAN };
        let (hi, lo) = if adr.is_nan() { (f64::NAN, f64::NAN) } else if high - low < adr { (low + adr, high - adr) } else if c >= open { (low + adr, low) } else { (high, high - adr) };
        // The day the bars begin inside has no running range to speak of.
        let whole = day(t) != day(made.time[from]);
        let (hi, lo) = if whole { (hi, lo) } else { (f64::NAN, f64::NAN) };
        if c > hi && before <= hi_before {
            adr_up.push(i);
        }
        if c < lo && before >= lo_before {
            adr_down.push(i);
        }
        (hi_before, lo_before) = (hi, lo);
        let weekday = (day(t) + 4).rem_euclid(7);
        let minute = (t % DAY) / 60_000.0;
        let inside = (weekday == 0 && minute >= 1320.0) || (weekday == 1 && minute < 480.0);
        if inside {
            (wil_high, wil_low) = if was { (wil_high.max(h), wil_low.min(l)) } else { (h, l) };
        }
        was = inside;
        if !inside && c > wil_high && before <= wil_high {
            wil_up.push(i);
        }
        if !inside && c < wil_low && before >= wil_low {
            wil_down.push(i);
        }
    }
    for (k, want, name) in [(2, adr_up, "ADR high"), (3, adr_down, "ADR low"), (4, wil_up, "above the WIL"), (5, wil_down, "below the WIL")] {
        // The WIL comes from 3000 hours of candles, as every longer timeframe read does.
        let since = if k >= 4 { made.time.len() - 2_900 } else { 0 };
        let (want, got): (Vec<usize>, Vec<usize>) = (want.into_iter().filter(|&i| i >= since).collect(), hits(k).into_iter().filter(|&i| i >= since).collect());
        assert!(!want.is_empty(), "{name} never in these bars");
        assert_eq!(got, want, "{name}");
    }
}

#[test]
fn no_setting_is_dead() {
    let all = hours();
    let n = all.time.len();
    let sunday = all.at(1_796_587_200_000.0) + 1;
    // The newest 50 days, a stretch ending on a Sunday evening, and everything for the long averages.
    let worlds = [World::new(span(&all, n - 1200, n)), World::new(span(&all, sunday - 1200, sunday)), World::new(all)];
    let inputs = describe(SOURCE).unwrap().inputs;
    let ticked: Vec<(&str, f64)> = inputs.iter().filter(|i| i.kind == InputKind::Bool).map(|i| (i.name.as_str(), 1.0)).collect();
    let plain: Vec<(String, String)> = worlds.iter().map(|w| (w.run(&[]), w.run(&ticked))).collect();
    let mut dead = Vec::new();
    for i in &inputs {
        let tries: Vec<f64> = match i.kind {
            InputKind::Bool => vec![1.0 - i.value],
            InputKind::Choice => (0..i.options.len()).map(|v| v as f64).filter(|v| *v != i.value).collect(),
            InputKind::Colour => vec![f64::from(i.value as u32 ^ 0x00ff_ff00)],
            _ => [i.min, i.max, Some(i.value + 1.0)].into_iter().flatten().filter(|v| *v != i.value).collect(),
        };
        let alive = worlds.iter().zip(&plain).any(|(world, (as_comes, all_on))| {
            // As it comes, then with every tick on, for what shows only beside another.
            tries.iter().any(|&v| world.run(&[(i.name.as_str(), v)]) != *as_comes)
                || {
                    let others: Vec<(&str, f64)> = ticked.iter().filter(|(name, _)| *name != i.name).copied().collect();
                    let flipped = i.kind == InputKind::Bool;
                    let values = if flipped { vec![0.0] } else { tries.clone() };
                    let before = if flipped {
                        let mut with = others.clone();
                        with.push((i.name.as_str(), 1.0));
                        world.run(&with)
                    } else {
                        all_on.clone()
                    };
                    values.iter().any(|&v| {
                        let mut with = others.clone();
                        with.push((i.name.as_str(), v));
                        world.run(&with) != before
                    })
                }
        });
        if !alive {
            dead.push(i.name.clone());
        }
    }
    assert!(dead.is_empty(), "change nothing: {dead:?}");
}

/// The longer candles a host gives beside a chart ending where `chart` ends: days, weeks, months and hours.
fn longer(chart: &Made) -> [(&'static str, Made); 4] {
    let daily = days_to(chart);
    let month = |m: &Made| {
        let mut out = Made::default();
        // The first of the month holding a day.
        let first_of = |t: f64| ((t / DAY).floor() - (civil((t / DAY).floor() as i64).2 - 1) as f64) * DAY;
        for i in 0..m.time.len() {
            let start = first_of(m.time[i]);
            if out.time.last() == Some(&start) {
                let k = out.time.len() - 1;
                out.high[k] = out.high[k].max(m.high[i]);
                out.low[k] = out.low[k].min(m.low[i]);
                out.close[k] = m.close[i];
            } else {
                out.push([start, m.open[i], m.high[i], m.low[i], m.close[i], 1.0, -1.0]);
            }
        }
        out
    };
    // Weeks open on Monday; 1 January 1970 was a Thursday.
    let mut weekly = Made::default();
    for i in 0..daily.time.len() {
        let start = (((daily.time[i] / DAY) + 3.0) / 7.0).floor() * 7.0 * DAY - 3.0 * DAY;
        if weekly.time.last() == Some(&start) {
            let k = weekly.time.len() - 1;
            weekly.high[k] = weekly.high[k].max(daily.high[i]);
            weekly.low[k] = weekly.low[k].min(daily.low[i]);
            weekly.close[k] = daily.close[i];
        } else {
            weekly.push([start, daily.open[i], daily.high[i], daily.low[i], daily.close[i], 1.0, -1.0]);
        }
    }
    let months = month(&daily);
    let n = hours().time.iter().take_while(|&&t| t <= chart.time[chart.time.len() - 1]).count();
    [("1d", daily), ("1w", weekly), ("1M", months), ("1h", hours().first(n))]
}

/// Month of a day since 1970 (Howard Hinnant's civil_from_days).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// `chart` run with all the longer candles a host would give it.
fn hosted(chart: &Made, set: &[(&str, f64)]) -> Output {
    let given = longer(chart);
    let series: Vec<FrameBars> = given.iter().map(|(tf, m)| m.frame(tf)).collect();
    run_on(chart, "1h", set, &series, f64::INFINITY)
}

#[test]
fn a_chart_holding_a_few_hours_still_has_the_days_and_weeks_levels() {
    // As a 1m or 5m chart does: its own bars reach back less than the levels need.
    let all = hours();
    let n = all.time.len();
    let (full, short) = (hosted(&all, &RANGES_ON), hosted(&span(&all, n - 5, n), &RANGES_ON));
    for text in ["YDay Hi", "YDay Lo", "LWeek Hi", "LWeek Lo", "PP", "R3", "M0", "Hi-ADR", "Lo-ADR", "Hi-RD", "Hi-AWR", "Lo-AWR", "Hi-AMR", "Hi-RW", "Psy-Hi", "Psy-Lo", "WIL-Hi", "WIL-Lo"] {
        assert!((at_name(&short, text) - at_name(&full, text)).abs() < 1e-6, "{text}: {} against {}", at_name(&short, text), at_name(&full, text));
    }
}

#[test]
fn adr_alerts_do_not_need_fourteen_days_of_the_charts_bars() {
    let all = hours();
    let n = all.time.len();
    let hits = |out: &Output, k: usize, last: usize| {
        let hits = &out.marks[out.alerts[k].mark].hits;
        hits[hits.len() - last..].to_vec()
    };
    let (full, short) = (hosted(&all, &[]), hosted(&span(&all, n - 250, n), &[]));
    for k in [2, 3] {
        assert!(hits(&full, k, 200) == hits(&short, k, 200), "alert {k}");
    }
    assert!(hits(&full, 2, 200).iter().chain(hits(&full, 3, 200).iter()).any(|h| *h), "one in these bars");
}

/// Hourly bars up to `end` whose price is their hour's number, so a window's size can be read off.
fn counting(end: f64, n: usize) -> Made {
    let mut made = Made::default();
    for i in 0..n {
        let p = 1000.0 + i as f64;
        made.push([end - (n - i) as f64 * HOUR, p, p, p, p, 10.0, 5.0]);
    }
    made
}

fn psy_of(end: f64) -> (f64, f64) {
    let made = counting(end, 200);
    let series = [made.frame("1h")];
    let out = run_on(&made, "1h", &[], &series, f64::INFINITY);
    (at_name(&out, "Psy-Hi"), at_name(&out, "Psy-Lo"))
}

#[test]
fn the_psy_window_is_eight_hours_on_the_weekends_clocks_change() {
    // Midnight UTC after Wednesday 6 October 2027 and after Wednesday 7 April 2027: Sydney's clocks
    // change on the Saturday before each, 16:00 UTC.
    for end in [1_822_867_200_000.0, 1_807_142_400_000.0] {
        let (hi, lo) = psy_of(end);
        assert_eq!(hi - lo, 7.0, "eight bars at {end}");
    }
}

#[test]
fn a_session_belongs_to_the_day_it_is_where_it_trades() {
    let made = hours();
    let sydney = |stamp: f64| {
        let chart = made.first(made.at(stamp) + 1);
        session_lines(&run_on(&chart, "1h", &[], &[], f64::INFINITY), &chart, 0x25e4_7bff).expect("Sydney").0
    };
    // Monday 7 December 02:00 UTC: Monday's own session, begun Sunday 21:00.
    assert_eq!(sydney(1_796_608_800_000.0), 1_796_590_800_000.0);
    // Friday 4 December 22:00 UTC is Saturday in Sydney: Friday's session, begun Thursday 21:00, stays.
    assert_eq!(sydney(1_796_421_600_000.0), 1_796_331_600_000.0);
}

#[test]
fn candles_without_volume_are_never_unusual() {
    let mut made = hours().first(300);
    made.volume.iter_mut().for_each(|v| *v = 0.0);
    let out = run_on(&made, "1h", &[], &[], f64::INFINITY);
    assert!(out.boxes.is_empty());
    assert!([0, 1].iter().all(|&k| out.marks[out.alerts[k].mark].hits.iter().all(|h| !h)));
}

#[test]
fn a_window_the_data_begins_inside_is_not_read() {
    // Candles beginning at Saturday 5 December 23:00, two hours into the Psy window.
    let all = hours();
    let from = all.at(1_796_511_600_000.0);
    let made = span(&all, from, from + 20);
    let series = [made.frame("1h")];
    let out = run_on(&made, "1h", &[], &series, f64::INFINITY);
    assert!(out.labels.iter().all(|l| !l.text.starts_with("Psy-")), "{:?}", out.labels.iter().map(|l| &l.text).collect::<Vec<_>>());
}

#[test]
fn candles_of_a_few_minutes_or_less_are_not_looked_into() {
    let mut made = Made::default();
    for i in 0..50 {
        made.push([i as f64 * 60_000.0, 1.0, 2.0, 0.5, 1.5, 10.0, 5.0]);
    }
    let series = [made.frame("intra")];
    let out = run_frames("plot(intrapoc(time[3]), \"p\")", &[], &made.bars(), &Frames { chart: "1m", now: f64::INFINITY, forming: true, series: &series }, 2).unwrap();
    assert!(values(&out, "p").iter().all(|v| v.is_nan()) && out.minutes.is_empty());
}
