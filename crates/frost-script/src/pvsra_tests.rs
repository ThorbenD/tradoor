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
