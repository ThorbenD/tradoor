//! A script run again and again over a chart's bars, as the forming one moves:
//! where only that last bar changed, it goes on from where it stood before it,
//! and gives exactly what a run over all of them would. It is handed all the
//! data every time and compares it itself; on any difference it runs whole.
use tradoor_core::ChartTimeframe;

use crate::compile::{FrameCall, Program};
use crate::run::{finish, frame_bars, interval_of, Machine, Read};
use crate::{check_bars, frames, program, Bars, Error, Frames, Output, MAX_STEPS};

/// No bars at all: what a stored machine stands over until it is given its own again.
static NONE: Bars<'static> = Bars { time: &[], open: &[], high: &[], low: &[], close: &[], volume: &[], buy: &[], others: &[] };

pub struct Session {
    source: String,
    inputs: Vec<f64>,
    program: Program,
    memo: Option<Memo>,
    resumed: bool,
}

/// What the last run was over, and the machine as it stood before its last bar.
struct Memo {
    decimals: u8,
    chart: String,
    forming: bool,
    data: Data,
    machine: Machine<'static>,
    /// Each `timeframe(…)` call's, in the script's order; and the steps they took together.
    calls: Vec<Option<Called>>,
    called_steps: u64,
}

/// What one `timeframe(…)` call ran over and gave, and its machine before its last row.
struct Called {
    rows: Data,
    machine: Option<Machine<'static>>,
    /// Steps it took before its last row.
    steps_before: u64,
    values: Vec<Vec<f64>>,
    /// Which row each chart bar reads, and whether the newest chart bar's is late; and
    /// what of the present that was worked out from.
    at: Vec<Option<usize>>,
    late: bool,
    moment: [i64; 4],
    /// Whether it ran over the chart's own bars, none being given.
    own: bool,
}

/// Everything of the present a mapping of chart bars to rows turns on: how many rows have ended,
/// the periods now and the moment before stand in, and whether the newest chart bar has ended.
fn moment(time: &[f64], chart: Option<ChartTimeframe>, interval: f64, rows: &[f64], tf: ChartTimeframe, now: f64) -> [i64; 4] {
    if !now.is_finite() {
        return [now.to_bits() as i64, 0, 0, 0];
    }
    let ended = rows.partition_point(|&o| tf.end(o as i64) as f64 <= now) as i64;
    let last = time.last().map_or(false, |&t| chart.map_or(t + interval, |c| c.end(t as i64) as f64) <= now);
    [ended, tf.align(now as i64), tf.align(now as i64 - 1), i64::from(last)]
}

/// A copy of the data a run was given.
struct Data {
    chart: [Vec<f64>; 7],
    others: Vec<(String, [Vec<f64>; 6])>,
}

impl Data {
    fn of(bars: &Bars) -> Self {
        let chart = [bars.time, bars.open, bars.high, bars.low, bars.close, bars.volume, bars.buy].map(<[f64]>::to_vec);
        let others = bars.others.iter().map(|o| (o.market.to_string(), [o.open, o.high, o.low, o.close, o.volume, o.buy].map(<[f64]>::to_vec))).collect();
        Self { chart, others }
    }

    /// Whether `bars` differ from these in their last bar's prices and volume at most.
    fn but_the_last(&self, bars: &Bars) -> bool {
        let [time, rest @ ..] = &self.chart;
        // The last bar's place: a column may end before it (`Bars::buy`), and then holds none of it.
        let last = bars.time.len().wrapping_sub(1);
        // Its last time too: it sets which bar is which, and how long one is.
        same(time, bars.time)
            && rest.iter().zip([bars.open, bars.high, bars.low, bars.close, bars.volume, bars.buy]).all(|(a, b)| same_but(a, b, last))
            && self.others.len() == bars.others.len()
            && self.others.iter().zip(bars.others).all(|((name, cols), o)| *name == o.market && cols.iter().zip([o.open, o.high, o.low, o.close, o.volume, o.buy]).all(|(a, b)| same_but(a, b, last)))
    }

    fn bytes(&self) -> usize {
        let chart: usize = self.chart.iter().map(|c| c.len() * 8).sum();
        chart + self.others.iter().map(|(name, cols)| name.len() + cols.iter().map(|c| c.len() * 8).sum::<usize>()).sum::<usize>()
    }
}

/// Equal to the last bit, a missing value to a missing value.
pub(crate) fn same(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

/// As `same`, but for the value at `skip`, where they hold one.
fn same_but(a: &[f64], b: &[f64], skip: usize) -> bool {
    let at = skip.min(a.len());
    a.len() == b.len() && same(&a[..at], &b[..at]) && same(a.get(at + 1..).unwrap_or(&[]), b.get(at + 1..).unwrap_or(&[]))
}

impl Session {
    /// For a script with these settings, as `run` takes them.
    pub fn new(src: &str, inputs: &[f64]) -> Result<Self, Error> {
        Ok(Self { source: src.to_string(), inputs: inputs.to_vec(), program: program(src, inputs)?, memo: None, resumed: false })
    }

    /// Whether it was made for this script with these settings.
    pub fn of(&self, src: &str, inputs: &[f64]) -> bool {
        self.source == src && same(&self.inputs, inputs)
    }

    /// Whether the last run went on from before the last bar.
    pub fn resumed(&self) -> bool {
        self.resumed
    }

    /// About how much memory it holds.
    pub fn bytes(&self) -> usize {
        self.source.len()
            + self.memo.as_ref().map_or(0, |m| {
                let calls: usize = m.calls.iter().flatten().map(|c| c.rows.bytes() + c.machine.as_ref().map_or(0, Machine::bytes) + c.values.iter().map(|v| v.len() * 8).sum::<usize>() + c.at.len() * std::mem::size_of::<Option<usize>>()).sum();
                m.machine.bytes() + m.data.bytes() + calls
            })
    }

    /// As `run_frames` of the script, to the last bit, errors included.
    pub fn run(&mut self, bars: &Bars, frames: &Frames, decimals: u8) -> Result<Output, Error> {
        self.resumed = false;
        // A failure leaves nothing to go on from.
        let memo = self.memo.take();
        check_bars(bars)?;
        let p = &self.program;
        let decimals = decimals.min(12);
        let mut steps = 0;
        let mut asked = (Vec::new(), Vec::new());
        let n = bars.len();
        let memo = memo.filter(|m| n > 0 && m.decimals == decimals && m.chart == frames.chart && m.forming == frames.forming && m.data.but_the_last(bars));
        let (old_calls, old) = match memo {
            Some(m) => (m.calls, Some((m.machine, m.called_steps))),
            None => (Vec::new(), None),
        };
        let mut old_calls = old_calls.into_iter();
        let mut calls = Vec::with_capacity(p.frames.len());
        let mut read = Vec::with_capacity(p.frames.len());
        // Whether every chart bar before the last still reads what it read.
        let mut unchanged = true;
        for call in &p.frames {
            let before = old_calls.next().flatten();
            let (given, kept, as_before) = run_call(p, call, bars, frames, decimals, before, &mut steps, &mut asked)?;
            unchanged &= as_before;
            read.push(given);
            calls.push(kept);
        }
        // Going on is only possible while the steps a full run would have counted by now are within the limit.
        let old = old.filter(|(machine, called)| unchanged && steps + (machine.steps() - called) <= MAX_STEPS);
        let (mut machine, kept) = match old {
            Some((stored, called)) => {
                self.resumed = true;
                let mut machine = stored.copy_onto(bars);
                machine.set_steps(steps + (stored.steps() - called));
                machine.set_frames(read);
                let mut kept = stored;
                kept.set_steps(machine.steps());
                (machine, Some(kept))
            }
            None => {
                let mut machine = Machine::ready(p, bars, decimals, None, MAX_STEPS, read, steps);
                for i in machine.from()..n.saturating_sub(1) {
                    machine.bar(p, i)?;
                }
                let kept = (n > 0).then(|| machine.copy_onto(&NONE));
                (machine, kept)
            }
        };
        if n > 0 {
            // Read on the newest bar alone, so what came since the last run needs nothing run again.
            machine.set_minutes(frames);
            machine.bar(p, n - 1)?;
        }
        let (out, _) = finish(machine, p, asked);
        self.memo = kept.map(|machine| Memo { decimals, chart: frames.chart.to_string(), forming: frames.forming, data: Data::of(bars), machine, calls, called_steps: steps });
        Ok(out)
    }
}

/// One `timeframe(…)` call, going on from before its last row where only that changed: what
/// it gives the chart, what to keep of it, and whether every chart bar before the last
/// still reads what it read the time before.
#[allow(clippy::too_many_arguments)]
fn run_call<'a>(p: &Program, call: &FrameCall, bars: &Bars<'a>, frames: &Frames<'a>, decimals: u8, before: Option<Called>, steps: &mut u64, asked: &mut (Vec<String>, Vec<String>)) -> Result<(Read, Option<Called>, bool), Error> {
    if call.timeframe.is_empty() {
        return Ok((Read { values: vec![Vec::new(); call.gives.len()], at: vec![None; bars.len()] }, None, true));
    }
    let Some(tf) = ChartTimeframe::parse(&call.timeframe) else { return Err(Error::whole("not a timeframe")) };
    let (theirs, own) = frame_bars(p, bars, frames, tf)?;
    if !own && !asked.0.contains(&call.timeframe) {
        asked.0.push(call.timeframe.clone());
    }
    let rows = theirs.len();
    let same_rows = before.as_ref().is_some_and(|b| rows > 0 && b.rows.but_the_last(&theirs) && b.machine.as_ref().is_some_and(|_| *steps + b.steps_before <= MAX_STEPS));
    // Its function run: over the last row alone where the others are as they were.
    let (mut machine, mut values, from) = match &before {
        Some(Called { machine: Some(stored), values, steps_before, .. }) if same_rows => {
            let mut machine = stored.copy_onto(&theirs);
            machine.set_steps(*steps + steps_before);
            (machine, values.clone(), rows - 1)
        }
        _ => {
            let mut machine = Machine::new(&call.program, &theirs, decimals, tf.approx_ms() as f64, None, MAX_STEPS);
            machine.set_steps(*steps);
            (machine, vec![vec![f64::NAN; rows]; call.gives.len()], 0)
        }
    };
    let mut kept = None;
    let mut steps_before = 0;
    for i in from..rows {
        if i + 1 == rows {
            steps_before = machine.steps() - *steps;
            kept = Some(machine.copy_onto(&NONE));
        }
        machine.bar(&call.program, i)?;
        for (column, &slot) in values.iter_mut().zip(&call.gives) {
            column[i] = machine.slot(slot);
        }
    }
    if machine.wanted_any() {
        return Err(Error::whole("another market is not used inside timeframe(…)"));
    }
    *steps = machine.steps();
    let chart = ChartTimeframe::parse(frames.chart);
    let interval = interval_of(bars);
    let now = moment(bars.time, chart, interval, theirs.time, tf, frames.now);
    // The chart's own bars read themselves; others are matched to the chart's by time, kept while neither moved.
    let (at, late) = if own {
        let skipped = bars.len() - rows;
        ((0..bars.len()).map(|i| i.checked_sub(skipped)).collect(), false)
    } else {
        match &before {
            Some(b) if same_rows && !b.own && b.moment == now && b.at.len() == bars.len() => (b.at.clone(), b.late),
            _ => frames::rows(bars.time, chart, interval, theirs.time, tf, frames.now, call.forming && frames.forming),
        }
    };
    if late && !asked.1.contains(&call.timeframe) {
        asked.1.push(call.timeframe.clone());
    }
    // What each chart bar before the last reads, against what it read before.
    let as_before = before.as_ref().is_some_and(|b| {
        let closed = bars.len().saturating_sub(1);
        // Where only the last row ran anew, only the bars reading it can differ in value.
        b.at.len() == bars.len()
            && (0..closed).all(|i| match (at[i], b.at[i]) {
                (None, None) => true,
                (Some(a), Some(old)) if same_rows && a == old && a + 1 < rows => true,
                (Some(a), Some(old)) => values.iter().zip(&b.values).all(|(now, then)| now[a].to_bits() == then[old].to_bits()),
                _ => false,
            })
    });
    let read = Read { values: values.clone(), at: at.clone() };
    let kept = Called { rows: Data::of(&theirs), machine: kept, steps_before, values, at, late, moment: now, own };
    Ok((read, Some(kept), as_before))
}
