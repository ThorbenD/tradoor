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
