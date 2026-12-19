//! Frost Script: tradoor's own small language for indicators and strategies.
//!
//! ```text
//! // Relative Strength Index
//! pane own
//! input length = 14 min 2 max 1000
//! move = change(close)
//! gain = rma(max(move, 0), length)
//! loss = rma(max(-move, 0), length)
//! plot(100 - 100 / (1 + gain / loss), "RSI", purple)
//! ```
//!
//! Safe by what it is, not by what it forbids. A script is read and run here,
//! by this crate, and nowhere becomes code a browser or server runs; the
//! language has no word for the page, the network, storage, an account or the
//! clock, so there is nothing for a script to reach. It reads candles and gives
//! back numbers, colours and short texts: lines, marks, shapes and a table to
//! draw. Every limit is checked — the text's length, how deep it nests, how
//! large it grows when its functions are written out, how many things it draws,
//! how much it keeps, how far it looks back, how often a loop goes round and how
//! much work it does in all — so a script always ends, and one that asks too
//! much ends with an error saying which line.
mod compile;
mod frames;
mod session;
mod run;
mod strategy;
mod syntax;

pub use strategy::{Exit, Funding, Inner, Reason, Report, Settings, Size, Trade, MAX_ASKED, MAX_TRADES};
pub use syntax::At;

/// The longest script, in bytes.
pub const MAX_SOURCE: usize = 64_000;
pub const MAX_TOKENS: usize = 12_000;
/// How deep brackets and blocks nest.
pub const MAX_DEPTH: usize = 40;
/// How deep one expression's tree grows: brackets, calls, and each `+` or `and` of a chain.
pub const MAX_TREE: usize = 100;
/// How deep the whole script goes once its functions are written out where they
/// are called: what bounds the stack its checking and running take.
pub const MAX_LEVEL: usize = 200;
/// What one call is given.
pub const MAX_ARGS: usize = 26;
/// A text's characters: a label's, a table cell's, one in quotes.
pub const MAX_TEXT: usize = 200;
/// A title's: a line's, a setting's label, a mark's name.
pub const MAX_TITLE: usize = 40;
/// Settings: as many as a suite such as Traders Reality Main has (153); they are
/// worked out once before the first bar, so they cost nothing a bar.
pub const MAX_INPUTS: usize = 200;
/// What one choice setting offers.
pub const MAX_CHOICES: usize = 16;
/// Lines, histograms and levels together: Pine's 64. Each keeps a value a bar.
pub const MAX_PLOTS: usize = 64;
pub const MAX_FILLS: usize = 16;
pub const MAX_MARKS: usize = 16;
/// `alert(…)` calls in one script.
pub const MAX_ALERTS: usize = 8;
/// Steps a run for an alert may take: one at a close, over the bars it needs.
pub const ALERT_STEPS: u64 = 5_000_000;
// The chart keys each line, fill and mark a script draws for its style, and its candles' close as a line more.
const _: () = assert!(tradoor_core::studies::FORMULA_LINES.len() > MAX_PLOTS && tradoor_core::studies::FORMULA_FILLS.len() >= MAX_FILLS && tradoor_core::studies::FORMULA_MARKS.len() >= MAX_MARKS);
pub const MAX_BACKGROUNDS: usize = 4;
/// Variables, counting each use of a function's own.
pub const MAX_VARS: usize = 4_000;
pub const MAX_FUNCTIONS: usize = 64;
/// How large a script may grow once every function is written out where it is called.
pub const MAX_NODES: usize = 60_000;
/// The longest length an average or window takes.
pub const MAX_LENGTH: usize = 5_000;
/// The most rows `profile(length, rows)` spreads its volume over.
pub const MAX_PROFILE_ROWS: usize = 500;
/// How far `x[n]` looks back.
pub const MAX_LOOKBACK: usize = 5_000;
/// Past values kept at once, every window and every `[n]` together: what bounds
/// a script's memory, 8 MB of them.
pub const MAX_KEPT: usize = 1_000_000;
/// How often one loop goes round.
pub const MAX_LOOP: usize = 10_000;
/// Steps in one run over every bar: past this, the script stops with an error.
pub const MAX_STEPS: u64 = 40_000_000;
pub const MAX_BARS: usize = 100_000;
/// Other markets one script reads: `cvd("bybit-perp")`.
pub const MAX_MARKETS: usize = 40;
/// Higher timeframes one script reads by name: `high("1D", 1)`.
pub const MAX_NAMED_TIMEFRAMES: usize = 8;
pub const MAX_LISTS: usize = 32;
/// Timeframes one script reads: `timeframe("4h", …)`.
pub const MAX_TIMEFRAMES: usize = 8;
/// What of a timeframe is read at most, its newest bars.
pub const MAX_FRAME_BARS: usize = 5_000;
/// Chart bars a script may look inside (`intrapoc`) in one run.
pub const MAX_INSIDE: usize = 64;
/// The series of one-minute candles `intrapoc` reads, as a host names it.
pub const INTRA: &str = "intra";
/// `timeframe(…)` calls in all, each running its function over its bars.
pub const MAX_FRAME_CALLS: usize = 64;
/// What one list holds: pushed when full, its oldest value is let go.
pub const MAX_LIST: usize = 5_000;
/// Shapes kept at once: past these, the oldest is let go as a new one is drawn.
pub const MAX_LINES: usize = 500;
pub const MAX_LABELS: usize = 500;
pub const MAX_BOXES: usize = 200;
/// The chart's drawing tools a script draws: fewer, as some read the bars as they are painted.
pub const MAX_DRAWINGS: usize = 50;
pub const TABLE_COLUMNS: usize = 4;
pub const TABLE_ROWS: usize = 16;
/// How far past the newest bar a shape may reach, in bars.
pub const MAX_AHEAD: f64 = 500.0;

/// What went wrong, and where: line and column from 1, or 0 for the script as a whole.
#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    pub line: u32,
    pub col: u32,
    pub message: String,
}

impl Error {
    pub(crate) fn at(at: At, message: impl Into<String>) -> Self {
        Self { line: at.line, col: at.col, message: message.into() }
    }

    pub(crate) fn whole(message: impl Into<String>) -> Self {
        Self { line: 0, col: 0, message: message.into() }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.line == 0 { write!(f, "{}", self.message) } else { write!(f, "line {}: {}", self.line, self.message) }
    }
}

/// What a setting is, and so how the page asks for it. Its value is always a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    Number,
    /// 1 or 0.
    Bool,
    /// A colour, as `0xRRGGBBAA`.
    Colour,
    /// Which of its `options`, from 0.
    Choice,
    /// A moment, in milliseconds since 1970, UTC.
    Time,
}

/// One setting a script offers: `input length = 14 min 2 max 500`.
#[derive(Clone, Debug, PartialEq)]
pub struct InputSpec {
    pub name: String,
    pub label: String,
    pub kind: InputKind,
    pub default: f64,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: f64,
    /// A choice's texts.
    pub options: Vec<String>,
    /// Where the settings show it, and what they say of it; empty where the script says nothing.
    pub tab: String,
    pub section: String,
    pub hint: String,
    /// What it was run with.
    pub value: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlotKind {
    Line,
    Histogram,
    /// A horizontal level: `hline`.
    Level,
}

/// How a line is drawn through its values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlotStyle {
    Line,
    /// Each value held flat until the next.
    Steps,
    /// A dot a bar, with nothing between.
    Dots,
    Dashed,
    Dotted,
}

/// The candles a script reads, oldest first, every column as long as the others.
pub struct Bars<'a> {
    pub time: &'a [f64],
    pub open: &'a [f64],
    pub high: &'a [f64],
    pub low: &'a [f64],
    pub close: &'a [f64],
    pub volume: &'a [f64],
    /// What market buyers took, where the exchange says: below 0, NaN or past its end where it does not.
    pub buy: &'a [f64],
    /// Other markets the script reads, as it names them, their bars matched to these.
    pub others: &'a [Other<'a>],
}

/// Another market's bars at the chart's times: a value a bar, NaN where it had none, an
/// empty column where the market is not listed at all.
pub struct Other<'a> {
    /// As the script names it: `bybit-perp`, `okx-spot:ETHUSDT`.
    pub market: &'a str,
    pub open: &'a [f64],
    pub high: &'a [f64],
    pub low: &'a [f64],
    pub close: &'a [f64],
    pub volume: &'a [f64],
    /// Below 0 or NaN where the exchange does not say.
    pub buy: &'a [f64],
}

/// One timeframe's bars, oldest first, the forming one last where there is one:
/// every column as long as `time`, `buy` as `Bars`'.
pub struct FrameBars<'a> {
    /// As the script names it: `4h`, `1d`.
    pub timeframe: &'a str,
    pub time: &'a [f64],
    pub open: &'a [f64],
    pub high: &'a [f64],
    pub low: &'a [f64],
    pub close: &'a [f64],
    pub volume: &'a [f64],
    pub buy: &'a [f64],
}

/// What `timeframe(…)` reads besides the chart's bars.
pub struct Frames<'a> {
    /// The chart's timeframe, as `ChartTimeframe::parse` reads it; empty where not known.
    pub chart: &'a str,
    /// The present moment in milliseconds, or a replay's cursor.
    pub now: f64,
    /// Whether `forming = true` is honoured: not for an alert.
    pub forming: bool,
    pub series: &'a [FrameBars<'a>],
}

impl Frames<'_> {
    /// No timeframe given: each reads no value.
    pub const NONE: Frames<'static> = Frames { chart: "", now: f64::INFINITY, forming: false, series: &[] };
}

impl Bars<'_> {
    pub fn len(&self) -> usize {
        self.close.len()
    }

    pub fn is_empty(&self) -> bool {
        self.close.is_empty()
    }
}

/// Colours are `0xRRGGBBAA`; 0 is none.
#[derive(Clone, Debug, PartialEq)]
pub struct Plot {
    pub title: String,
    pub kind: PlotKind,
    pub style: PlotStyle,
    /// None: the chart's own, as a histogram's above zero and below.
    pub color: Option<u32>,
    pub width: f32,
    /// Bars it is moved by: to the right where above 0, into the space ahead of the newest.
    pub offset: i32,
    /// One a bar; NaN where it has none.
    pub values: Vec<f64>,
    /// One a bar where the script colours the line bar by bar.
    pub colors: Option<Vec<u32>>,
}

/// `candles(open, high, low, close, …)` or `ohlc(…)`: a candle or a bar each, drawn as the chart's are.
#[derive(Clone, Debug, PartialEq)]
pub struct Candles {
    pub title: String,
    /// Bars rather than candles: a tick left for the open, right for the close.
    pub ohlc: bool,
    /// Open, high, low, close a bar; NaN in any where there is no candle.
    pub bars: Vec<[f64; 4]>,
    /// A colour a bar for each the script gives, else None: the body's (0 no candle; else the
    /// chart's up and down), the wicks' (0 none; else the body's), the border's (0 none; else none).
    pub paint: [Option<Vec<u32>>; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fill {
    pub upper: usize,
    pub lower: usize,
    pub color: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub text: String,
    pub above: bool,
    pub color: u32,
    /// One a bar: whether the mark is there.
    pub hits: Vec<bool>,
}

/// A straight line between two points, each a bar's place (0 the first bar; past the newest is ahead of it) and a price.
#[derive(Clone, Debug, PartialEq)]
pub struct LineArt {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    pub color: u32,
    pub width: f32,
    /// 0 solid, 1 dashed, 2 dotted.
    pub style: u8,
    /// 0 its own length, 1 on to the left, 2 to the right, 3 both ways.
    pub extend: u8,
    /// Drawn on the candles, `y` a price, from a script with a pane of its own.
    pub on_price: bool,
}

/// A text at a point.
#[derive(Clone, Debug, PartialEq)]
pub struct LabelArt {
    pub x: f64,
    pub y: f64,
    pub text: String,
    /// Its box; a plain label's text. 0: the chart's own.
    pub color: u32,
    /// 0: whichever of dark and light reads on its box.
    pub text_color: u32,
    /// 0 above the point, 1 below, 2 left of it, 3 right, 4 on it.
    pub place: u8,
    /// 0 tiny, 1 small, 2 normal, 3 large.
    pub size: u8,
    /// Text alone, no box.
    pub plain: bool,
    /// As `LineArt`'s.
    pub on_price: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BoxArt {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    pub fill: u32,
    pub border: u32,
    pub width: f32,
    /// On the candles, from a script with a place of its own.
    pub on_price: bool,
}

/// One of the chart's drawing tools: `drawing(kind, x1, y1, …)`.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawingArt {
    /// An index into `tradoor_core::studies::DRAWING_KINDS`.
    pub kind: u8,
    /// A bar's place (or `rightedge` less some) and a price each.
    pub points: Vec<(f64, f64)>,
    pub text: String,
    /// More of its settings, `key=value` pairs joined by `;`, as the chart keeps a drawing's.
    pub options: String,
    /// 0: the tool's own.
    pub color: u32,
    /// 0: the tool's own.
    pub width: f32,
    /// 0 solid, 1 dashed, 2 dotted.
    pub style: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub col: u8,
    pub row: u8,
    pub text: String,
    pub color: u32,
    pub background: u32,
}

/// A small table in a corner of the pane.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    /// 0 top, 1 middle, 2 bottom.
    pub down: u8,
    /// 0 left, 1 centre, 2 right.
    pub across: u8,
    pub cells: Vec<Cell>,
    /// On the candles, from a script with a pane of its own.
    pub on_price: bool,
    /// Its text: 0 small, 1 normal, 2 large; none where not said.
    pub size: Option<u8>,
}

/// One `alert(…)` of the script: the mark it draws (in `Output::marks`, its
/// hits the bars it held on), and its text where it held on the newest bar.
#[derive(Clone, Debug, PartialEq)]
pub struct Alerted {
    pub mark: usize,
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub own_pane: bool,
    pub plots: Vec<Plot>,
    pub candles: Option<Candles>,
    pub fills: Vec<Fill>,
    pub marks: Vec<Mark>,
    /// Each a colour a bar behind the chart; 0 where there is none.
    pub backgrounds: Vec<Vec<u32>>,
    /// The candles' colours a bar each, where the script sets them; 0 leaves a candle as it is.
    pub bar_colors: Option<Vec<u32>>,
    pub lines: Vec<LineArt>,
    pub labels: Vec<LabelArt>,
    pub boxes: Vec<BoxArt>,
    pub drawings: Vec<DrawingArt>,
    pub table: Option<Table>,
    /// Other markets it read and was not given, as it names them: give them, and run it again.
    pub wanted: Vec<String>,
    /// Plots, by their place, drawn on the candles (`on_price = true`).
    pub priced: Vec<usize>,
    /// Marks, by their place, of alerts that are not to be drawn (`mark = false`).
    pub unmarked: Vec<usize>,
    /// Chart bars (by open time) it asked to look inside (`intrapoc`) and was not given the
    /// one-minute candles of: give them as a series named `intra`, and run it again.
    pub minutes: Vec<f64>,
    /// The markets given it that it read: the rest it no longer needs.
    pub read: Vec<String>,
    /// Drawn in the candle pane along its foot: its height and the gap above it, in percent of the pane.
    pub overlay: Option<(f64, f64)>,
    /// Its name in the legend, where it gives one.
    pub title: Option<String>,
    /// Its `alert(…)` calls, in order.
    pub alerts: Vec<Alerted>,
    /// Timeframes it reads that the chart's bars cannot serve: give them in `Frames`.
    pub frames: Vec<String>,
    /// Of those given, the ones whose bar due on the newest chart bar is not in them yet.
    pub late: Vec<String>,
    /// The plots kept out of the legend, by their place.
    pub quiet: Vec<usize>,
}

/// What a script offers and draws, read without running it: for its settings and the editor.
#[derive(Clone, Debug, PartialEq)]
pub struct Description {
    pub own_pane: bool,
    pub inputs: Vec<InputSpec>,
    pub plots: Vec<(String, PlotKind, Option<u32>)>,
    pub marks: Vec<String>,
    /// Whether it draws lines, labels or boxes, shades the background, colours candles, fills a table.
    pub draws: bool,
    /// Whether it gives orders: `long(…)` or `short(…)`, and so can be backtested.
    pub strategy: bool,
    /// How many `alert(…)` calls it makes: an alert may be set on it where any.
    pub alerts: usize,
}

pub use session::Session;
pub use syntax::reads_timeframes;

/// The bars a run may be given: every column as long, and not too many.
fn check_bars(bars: &Bars) -> Result<(), Error> {
    let n = bars.len();
    if [bars.time.len(), bars.open.len(), bars.high.len(), bars.low.len(), bars.volume.len()].iter().any(|l| *l != n) {
        return Err(Error::whole("the bars' columns differ in length"));
    }
    if n > MAX_BARS {
        return Err(Error::whole(format!("{MAX_BARS} bars at most")));
    }
    Ok(())
}

fn program(src: &str, inputs: &[f64]) -> Result<compile::Program, Error> {
    if src.len() > MAX_SOURCE {
        return Err(Error::whole(format!("a script is {MAX_SOURCE} characters at most")));
    }
    compile::compile(&syntax::parse(src)?, inputs)
}

/// Checked, and what it offers: an error points to its line and column.
pub fn describe(src: &str) -> Result<Description, Error> {
    let p = program(src, &[])?;
    Ok(Description {
        own_pane: p.own_pane,
        plots: p.plots.iter().map(|s| (s.title.clone(), s.kind, s.color)).collect(),
        marks: p.marks.iter().map(|m| m.text.clone()).collect(),
        draws: p.draws,
        strategy: p.orders.iter().any(|o| matches!(o, compile::Order::Long | compile::Order::Short)),
        alerts: p.alerts.len(),
        inputs: p.inputs,
    })
}

/// Run over `bars` with these settings, in the order the script writes them; missing ones take their default.
/// `decimals` is how many a price of this market is written with, for `price(x)` and `tick`.
pub fn run(src: &str, inputs: &[f64], bars: &Bars, decimals: u8) -> Result<Output, Error> {
    run_frames(src, inputs, bars, &Frames::NONE, decimals)
}

/// As `run`, with the bars of the timeframes it reads.
pub fn run_frames(src: &str, inputs: &[f64], bars: &Bars, frames: &Frames, decimals: u8) -> Result<Output, Error> {
    let n = bars.len();
    if [bars.time.len(), bars.open.len(), bars.high.len(), bars.low.len(), bars.volume.len()].iter().any(|l| *l != n) {
        return Err(Error::whole("the bars' columns differ in length"));
    }
    if n > MAX_BARS {
        return Err(Error::whole(format!("{MAX_BARS} bars at most")));
    }
    run::run(&program(src, inputs)?, bars, frames, decimals.min(12), MAX_STEPS)
}

/// Run for its alerts, as the server weighs one at a close: as `run`, ending
/// with an error past `steps`, and refused for a script that reads other
/// markets, which are not given here.
pub fn run_alerts(src: &str, inputs: &[f64], bars: &Bars, decimals: u8, steps: u64) -> Result<Output, Error> {
    let n = bars.len();
    if [bars.time.len(), bars.open.len(), bars.high.len(), bars.low.len(), bars.volume.len()].iter().any(|l| *l != n) {
        return Err(Error::whole("the bars' columns differ in length"));
    }
    if n > MAX_BARS {
        return Err(Error::whole(format!("{MAX_BARS} bars at most")));
    }
    let p = program(src, inputs)?;
    if !p.frames.is_empty() {
        return Err(Error::whole("a script reading timeframe(…) runs in the page only: no timeframe's bars are given here"));
    }
    if p.alerts.is_empty() {
        return Err(Error::whole("this script has no alert(condition, \"Text\")"));
    }
    let out = run::run(&p, bars, &Frames::NONE, decimals.min(12), steps)?;
    if !out.wanted.is_empty() {
        return Err(Error::whole("an alert's script reads its own market alone"));
    }
    Ok(out)
}

/// Run as a strategy over `bars`: its orders filled as the settings say, a bar's order of high and
/// low read from `inner` where it holds the bars inside it, a perpetual's `funding` paid as it settles.
pub fn backtest<'a>(src: &str, inputs: &[f64], bars: &'a Bars<'a>, decimals: u8, settings: Settings, inner: Inner<'a>, funding: Funding<'a>) -> Result<(Output, Report), Error> {
    let n = bars.len();
    if [bars.time.len(), bars.open.len(), bars.high.len(), bars.low.len(), bars.volume.len()].iter().any(|l| *l != n) {
        return Err(Error::whole("the bars' columns differ in length"));
    }
    if n > MAX_BARS {
        return Err(Error::whole(format!("{MAX_BARS} bars at most")));
    }
    let p = program(src, inputs)?;
    if !p.orders.iter().any(|o| matches!(o, compile::Order::Long | compile::Order::Short)) {
        return Err(Error::whole("a strategy enters with long(condition) or short(condition)"));
    }
    if !p.frames.is_empty() {
        return Err(Error::whole("the strategy tester does not run timeframe(…) yet"));
    }
    let broker = strategy::Broker::new(settings, inner, funding, run::interval_of(bars), n);
    let (out, report) = run::run_with(&p, bars, &Frames::NONE, decimals.min(12), Some(broker), MAX_STEPS)?;
    Ok((out, report.unwrap_or_default()))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod frames_tests;

#[cfg(test)]
mod strategy_tests;

#[cfg(test)]
mod wavetrend_tests;

#[cfg(test)]
mod pvsra_tests;

#[cfg(test)]
mod anchor_tests;

#[cfg(test)]
mod session_tests;
