//! A script run again and again over a chart's bars, as the forming one moves:
//! where only that last bar changed, it goes on from where it stood before it,
//! and gives exactly what a run over all of them would. It is handed all the
//! data every time and compares it itself; on any difference it runs whole.
use crate::compile::Program;
use crate::run::{finish, read_frames, Machine};
use crate::{check_bars, program, Bars, Error, Frames, Output, MAX_STEPS};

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
    data: Data,
    machine: Machine<'static>,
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
        // Its last time too: it sets which bar is which, and how long one is.
        same(time, bars.time)
            && rest.iter().zip([bars.open, bars.high, bars.low, bars.close, bars.volume, bars.buy]).all(|(a, b)| same_but_last(a, b))
            && self.others.len() == bars.others.len()
            && self.others.iter().zip(bars.others).all(|((name, cols), o)| *name == o.market && cols.iter().zip([o.open, o.high, o.low, o.close, o.volume, o.buy]).all(|(a, b)| same_but_last(a, b)))
    }
}

/// Equal to the last bit, a missing value to a missing value.
pub(crate) fn same(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

pub(crate) fn same_but_last(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && same(&a[..a.len().saturating_sub(1)], &b[..b.len().saturating_sub(1)])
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
        self.source.len() + self.memo.as_ref().map_or(0, |m| m.machine.bytes() + m.data.chart.iter().map(|c| c.len() * 8).sum::<usize>() * (1 + m.data.others.len()))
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
        let read = read_frames(p, bars, frames, decimals, MAX_STEPS, &mut steps, &mut asked)?;
        let n = bars.len();
        // Its timeframes' values are not yet compared: such a script runs whole.
        let before = memo.filter(|m| n > 0 && p.frames.is_empty() && m.decimals == decimals && m.data.but_the_last(bars));
        let (mut machine, kept) = match before {
            Some(m) => {
                self.resumed = true;
                (m.machine.copy_onto(bars), Some(m.machine))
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
            machine.bar(p, n - 1)?;
        }
        let (out, _) = finish(machine, p, asked);
        self.memo = kept.map(|machine| Memo { decimals, data: Data::of(bars), machine });
        Ok(out)
    }
}
