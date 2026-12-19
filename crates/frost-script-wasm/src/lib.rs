//! Frost Script in the browser, behind the plainest interface there is: the page
//! writes bytes and numbers into this module's memory, calls one function, and
//! reads bytes and numbers back. The module imports nothing — it cannot call
//! out to the page, the network or anything else — so a formula run here can
//! only give back what the formula crate makes: lines of text and numbers.
//!
//! The text is a line a part, fields split by tabs, whole numbers only — a colour
//! is its four bytes as one, `-` none — and the numbers that go with each part
//! follow in the values, in the same order:
//!
//! ```text
//! pane    1
//! plot    line  4278190335  15  0  0  0  RSI    kind, colour, width in tenths, style, offset, coloured a bar each, title
//!                                                 + a value a bar, then a colour a bar where it is coloured so
//! candles 0     1    0  0  Shifted              bars (ohlc), body coloured, wicks, borders, title
//!                                                 + open, high, low, close a bar each, then a colour a bar for each one given
//! fill    0     2    4278190335                  upper, lower, colour
//! mark    0     4278190335   Buy                 above, colour, text      + 1 or 0 a bar
//! bg                                              a colour a bar
//! bars                                            a colour a bar
//! line    4278190335  10  0  0                   colour, width in tenths, style, extend   + x1 y1 x2 y2
//! label   4278190335  0  0  1  0  HH␟+2%         colour, text colour, place, size, plain, text  + x y
//! box     4278190335  4278190335  10             fill, border, width in tenths   + x1 y1 x2 y2
//! drawing fib  2  4278190335  20  0  Top  levels=…  one of the chart's drawing tools: kind, points, colour,
//!                                                 width in tenths, style, text, settings   + x y a point
//! table   0     2                                 down, across
//! cell    0     1     4278190335  0  Avg rise     column, row, colour, background, text
//! title   CVD · Spot                              its name in the legend
//! overlay 30    5                                 in the candle pane along its foot: height and gap above, percent
//! want    bybit-perp                              another market it read and was not given
//! read    okx-spot:ETHUSDT                        one it was given and read
//! alert   3     1     Up at 61,204               an alert(…): its mark (its hits the bars it held on),
//!                                                 whether it held on the newest bar, its text there
//! error   3     12    ema(…) …                    line, column, message
//! ```
//!
//! A text's line breaks are written as ␟ (0x1F), and its tabs as spaces.
//!
//! `fx_backtest` runs a strategy: its drawing as `fx_run` gives it, and its
//! report as numbers alone, read with `fx_report_ptr` and `fx_report_len` —
//! eight to start with (trades, bars, bars decided as stopped, bars the lower
//! timeframe decided, orders skipped, bars held, the order waiting for the next
//! open — 1 long, -1 short, 2 an exit — and its limit price), then
//! `TRADE` a trade (see `trade`), the equity a bar, and the bars decided as stopped.
use std::cell::RefCell;

use tradoor_frost_script::{backtest, describe, run_frames, Bars, FrameBars, Frames, Other, Session, Error, Exit, Funding, Inner, InputKind, Output, PlotKind, PlotStyle, Report, Settings, Size, Trade};
use tradoor_core::studies::DRAWING_KINDS;

#[derive(Default)]
struct Out {
    text: String,
    values: Vec<f64>,
}

thread_local! {
    static OUT: RefCell<Out> = RefCell::new(Out::default());
    /// The scripts gone on from tick to tick, by the page's key, the newest used last.
    static SESSIONS: RefCell<Vec<(u32, Session)>> = const { RefCell::new(Vec::new()) };
    static REPORT: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
}

/// Numbers a trade is written as.
pub const TRADE: usize = 17;

/// A text on one field of a line: no tab, line break or other control character
/// of a script's can end the field, or the line, or split a list of choices.
fn clean(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// A text that keeps its line breaks, as ␟, and no other control character.
fn multiline(s: &str) -> String {
    s.chars().map(|c| if c == '\n' { '\u{1f}' } else if c.is_control() { ' ' } else { c }).collect()
}

fn colour(c: Option<u32>) -> String {
    c.map_or_else(|| "-".to_string(), |c| c.to_string())
}

fn tenths(w: f32) -> u32 {
    (w * 10.0).round() as u32
}

fn style(s: PlotStyle) -> u8 {
    match s {
        PlotStyle::Line => 0,
        PlotStyle::Dashed => 1,
        PlotStyle::Dotted => 2,
        PlotStyle::Steps => 3,
        PlotStyle::Dots => 4,
    }
}

fn input_kind(k: InputKind) -> &'static str {
    match k {
        InputKind::Number => "number",
        InputKind::Bool => "bool",
        InputKind::Colour => "colour",
        InputKind::Choice => "choice",
        InputKind::Time => "time",
    }
}

fn kind(k: PlotKind) -> &'static str {
    match k {
        PlotKind::Line => "line",
        PlotKind::Histogram => "histogram",
        PlotKind::Level => "level",
    }
}

/// A line of tab-split fields: one printer for every line, as one `format!`
/// a line would write each its own code into the wasm.
fn row(t: &mut String, head: &str, fields: &[&dyn std::fmt::Display]) {
    use std::fmt::Write;
    t.push_str(head);
    for f in fields {
        let _ = write!(t, "\t{f}");
    }
    t.push('\n');
}

fn error(e: &Error) -> String {
    let mut t = String::new();
    row(&mut t, "error", &[&e.line, &e.col, &clean(&e.message)]);
    t
}

/// Space for `len` bytes the page writes into, freed with `fx_free`: on an
/// eight-byte boundary, as the numbers written there are 64-bit.
#[unsafe(no_mangle)]
pub extern "C" fn fx_alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<f64>::with_capacity(len.div_ceil(8).max(1));
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p.cast()
}

/// # Safety
/// `ptr` and `len` are what `fx_alloc` gave and was asked for.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fx_free(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        drop(unsafe { Vec::<f64>::from_raw_parts(ptr.cast(), 0, len.div_ceil(8).max(1)) });
    }
}

/// # Safety
/// Each pointer is the page's own allocation of at least the length given.
unsafe fn text<'a>(ptr: *const u8, len: usize) -> &'a str {
    if ptr.is_null() || len == 0 {
        return "";
    }
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) }).unwrap_or("")
}

/// # Safety
/// As `text`, for `len` numbers.
unsafe fn numbers<'a>(ptr: *const f64, len: usize) -> &'a [f64] {
    if ptr.is_null() || len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(ptr, len) } }
}

/// What a script draws, as the text and numbers the chart engine reads.
fn drawing(out: &Output, n: usize) -> (String, Vec<f64>) {
    let mut t = String::new();
    row(&mut t, "pane", &[&u8::from(out.own_pane)]);
    let mut values = Vec::with_capacity((out.plots.len() + out.marks.len()) * n);
    for p in &out.plots {
        row(&mut t, "plot", &[&kind(p.kind), &colour(p.color), &tenths(p.width), &style(p.style), &p.offset, &u8::from(p.colors.is_some()), &clean(&p.title)]);
        values.extend_from_slice(&p.values);
        if let Some(c) = &p.colors {
            values.extend(c.iter().map(|c| f64::from(*c)));
        }
    }
    if let Some(k) = &out.candles {
        let [a, b, c] = k.paint.each_ref().map(|p| u8::from(p.is_some()));
        row(&mut t, "candles", &[&u8::from(k.ohlc), &a, &b, &c, &clean(&k.title)]);
        for j in 0..4 {
            values.extend(k.bars.iter().map(|b| b[j]));
        }
        for c in k.paint.iter().flatten() {
            values.extend(c.iter().map(|c| f64::from(*c)));
        }
    }
    for f in &out.fills {
        row(&mut t, "fill", &[&f.upper, &f.lower, &f.color]);
    }
    for m in &out.marks {
        row(&mut t, "mark", &[&u8::from(m.above), &m.color, &clean(&m.text)]);
        values.extend(m.hits.iter().map(|h| if *h { 1.0 } else { 0.0 }));
    }
    for b in &out.backgrounds {
        t += "bg\n";
        values.extend(b.iter().map(|c| f64::from(*c)));
    }
    if let Some(b) = &out.bar_colors {
        t += "bars\n";
        values.extend(b.iter().map(|c| f64::from(*c)));
    }
    for l in &out.lines {
        row(&mut t, if l.on_price { "price-line" } else { "line" }, &[&l.color, &tenths(l.width), &l.style, &l.extend]);
        values.extend([l.x1, l.y1, l.x2, l.y2]);
    }
    for l in &out.labels {
        row(&mut t, if l.on_price { "price-label" } else { "label" }, &[&l.color, &l.text_color, &l.place, &l.size, &u8::from(l.plain), &multiline(&l.text)]);
        values.extend([l.x, l.y]);
    }
    for b in &out.boxes {
        row(&mut t, if b.on_price { "price-box" } else { "box" }, &[&b.fill, &b.border, &tenths(b.width)]);
        values.extend([b.x1, b.y1, b.x2, b.y2]);
    }
    for d in &out.drawings {
        row(&mut t, "drawing", &[&DRAWING_KINDS[usize::from(d.kind)].0, &d.points.len(), &d.color, &tenths(d.width), &d.style, &multiline(&d.text), &clean(&d.options)]);
        values.extend(d.points.iter().flat_map(|(x, y)| [*x, *y]));
    }
    if let Some(table) = &out.table {
        row(&mut t, if table.on_price { "price-table" } else { "table" }, &[&table.down, &table.across]);
        if let Some(size) = table.size {
            row(&mut t, "table-size", &[&size]);
        }
        for c in &table.cells {
            row(&mut t, "cell", &[&c.col, &c.row, &c.color, &c.background, &multiline(&c.text)]);
        }
    }
    if let Some(title) = &out.title {
        row(&mut t, "title", &[&clean(title)]);
    }
    if let Some((height, gap)) = out.overlay {
        row(&mut t, "overlay", &[&(height.round() as u32), &(gap.round() as u32)]);
    }
    for q in &out.quiet {
        row(&mut t, "quiet", &[q]);
    }
    for w in &out.wanted {
        row(&mut t, "want", &[&clean(w)]);
    }
    for r in &out.read {
        row(&mut t, "read", &[&clean(r)]);
    }
    for f in &out.frames {
        row(&mut t, "frame", &[&clean(f)]);
    }
    for time in &out.minutes {
        row(&mut t, "inside", &[&(*time as i64)]);
    }
    for l in &out.late {
        row(&mut t, "late", &[&clean(l)]);
    }
    for p in &out.priced {
        row(&mut t, "priced", &[p]);
    }
    for m in &out.unmarked {
        row(&mut t, "unmarked", &[m]);
    }
    for a in &out.alerts {
        row(&mut t, "alert", &[&a.mark, &u8::from(a.text.is_some()), &clean(a.text.as_deref().unwrap_or(""))]);
    }
    (t, values)
}

/// Sessions kept at most, and the memory they may hold together.
const MAX_SESSIONS: usize = 16;
const SESSION_BYTES: usize = 128 << 20;

/// `src` run in the session `key`, made anew where it is another script's or other settings'.
fn in_session(key: u32, src: &str, inputs: &[f64], bars: &Bars, frames: &Frames, decimals: u8) -> Result<Output, Error> {
    SESSIONS.with(|all| {
        let mut all = all.borrow_mut();
        let held = all.iter().position(|(k, _)| *k == key).map(|i| all.remove(i).1);
        let mut session = match held.filter(|s| s.of(src, inputs)) {
            Some(s) => s,
            None => Session::new(src, inputs)?,
        };
        let out = session.run(bars, frames, decimals);
        all.push((key, session));
        // The least lately used go first; one too large on its own is not kept.
        while all.len() > MAX_SESSIONS || all.iter().map(|(_, s)| s.bytes()).sum::<usize>() > SESSION_BYTES {
            all.remove(0);
        }
        out
    })
}

/// The columns a bar is given in, one after another.
const COLUMNS: usize = 7;

/// Run a script over `n` bars, laid out as seven columns one after another:
/// time, open, high, low, close, volume and what market buyers took (below 0
/// where the exchange does not say); `decimals` is how many a price of the
/// market is written with. 1 when it ran, 0 when it says why not.
///
/// `names` are the other markets the script reads, a line each, as it names
/// them; `others` their bars at the chart's times, six columns a market (open,
/// high, low, close, volume, buyers), one market after another in that order.
///
/// # Safety
/// The pointers are the page's allocations, of the lengths given.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn fx_run(src: *const u8, src_len: usize, inputs: *const f64, inputs_len: usize, bars: *const f64, n: usize, decimals: u32, names: *const u8, names_len: usize, others: *const f64) -> u32 {
    unsafe { ran(None, src, src_len, inputs, inputs_len, bars, n, decimals, names, names_len, others, &Frames::NONE) }
}

/// As `fx_run`, with the bars of the timeframes the script reads (`timeframe(…)`):
/// `chart` the chart's own timeframe, `now` the present or a replay's cursor,
/// `forming` 0 for an alert; `spec` a line a series, its timeframe and how many
/// bars, tab-split; `data` seven columns a series as the chart's, one series
/// after another in that order.
///
/// # Safety
/// The pointers are the page's allocations, of the lengths given.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn fx_run_frames(src: *const u8, src_len: usize, inputs: *const f64, inputs_len: usize, bars: *const f64, n: usize, decimals: u32, names: *const u8, names_len: usize, others: *const f64, chart: *const u8, chart_len: usize, now: f64, forming: u32, spec: *const u8, spec_len: usize, data: *const f64, data_len: usize) -> u32 {
    unsafe { framed(None, src, src_len, inputs, inputs_len, bars, n, decimals, names, names_len, others, chart, chart_len, now, forming, spec, spec_len, data, data_len) }
}

/// As `fx_run_frames`, going on from the last run under `key` where only the last bar
/// has moved: the same text and numbers, for far less work (`Session`).
///
/// # Safety
/// As `fx_run_frames`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn fx_run_session(key: u32, src: *const u8, src_len: usize, inputs: *const f64, inputs_len: usize, bars: *const f64, n: usize, decimals: u32, names: *const u8, names_len: usize, others: *const f64, chart: *const u8, chart_len: usize, now: f64, forming: u32, spec: *const u8, spec_len: usize, data: *const f64, data_len: usize) -> u32 {
    unsafe { framed(Some(key), src, src_len, inputs, inputs_len, bars, n, decimals, names, names_len, others, chart, chart_len, now, forming, spec, spec_len, data, data_len) }
}

/// # Safety
/// As `fx_run_frames`.
#[allow(clippy::too_many_arguments)]
unsafe fn framed(key: Option<u32>, src: *const u8, src_len: usize, inputs: *const f64, inputs_len: usize, bars: *const f64, n: usize, decimals: u32, names: *const u8, names_len: usize, others: *const f64, chart: *const u8, chart_len: usize, now: f64, forming: u32, spec: *const u8, spec_len: usize, data: *const f64, data_len: usize) -> u32 {
    let (chart, spec, data) = unsafe { (text(chart, chart_len), text(spec, spec_len), numbers(data, data_len)) };
    let mut at = 0usize;
    // Data cut short reads as empty columns.
    let mut column = |len: usize| {
        let part = data.get(at..at.saturating_add(len)).unwrap_or(&[]);
        at = at.saturating_add(len);
        part
    };
    let series: Vec<FrameBars> = spec
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(timeframe, len)| {
            let len = len.parse::<usize>().unwrap_or(0).min(data.len());
            FrameBars { timeframe, time: column(len), open: column(len), high: column(len), low: column(len), close: column(len), volume: column(len), buy: column(len) }
        })
        .collect();
    let frames = Frames { chart, now, forming: forming != 0, series: &series };
    unsafe { ran(key, src, src_len, inputs, inputs_len, bars, n, decimals, names, names_len, others, &frames) }
}

/// # Safety
/// As `fx_run`.
#[allow(clippy::too_many_arguments)]
unsafe fn ran(key: Option<u32>, src: *const u8, src_len: usize, inputs: *const f64, inputs_len: usize, bars: *const f64, n: usize, decimals: u32, names: *const u8, names_len: usize, others: *const f64, frames: &Frames) -> u32 {
    let (src, inputs, all, names) = unsafe { (text(src, src_len), numbers(inputs, inputs_len), numbers(bars, n.saturating_mul(COLUMNS)), text(names, names_len)) };
    let names: Vec<&str> = names.split('\n').filter(|m| !m.is_empty()).collect();
    let theirs = unsafe { numbers(others, n.saturating_mul(6).saturating_mul(names.len())) };
    let column = |k: usize| all.get(k * n..(k + 1) * n).unwrap_or(&[]);
    let their = |m: usize, k: usize| theirs.get((m * 6 + k) * n..(m * 6 + k + 1) * n).unwrap_or(&[]);
    let others: Vec<Other> = names.iter().enumerate().map(|(m, market)| Other { market, open: their(m, 0), high: their(m, 1), low: their(m, 2), close: their(m, 3), volume: their(m, 4), buy: their(m, 5) }).collect();
    let bars = Bars { time: column(0), open: column(1), high: column(2), low: column(3), close: column(4), volume: column(5), buy: column(6), others: &others };
    let decimals = decimals.min(12) as u8;
    let out = match key {
        Some(key) => in_session(key, src, inputs, &bars, frames, decimals),
        None => run_frames(src, inputs, &bars, frames, decimals),
    };
    let (text, values, ok) = match out {
        Ok(out) => {
            let (t, values) = drawing(&out, n);
            (t, values, 1)
        }
        Err(e) => (error(&e), Vec::new(), 0),
    };
    OUT.with(|o| *o.borrow_mut() = Out { text, values });
    ok
}

/// The settings, as the page writes them: see `fx_backtest`.
fn settings(v: &[f64]) -> Settings {
    let at = |i: usize| v.get(i).copied().unwrap_or(f64::NAN);
    let or = |i: usize, d: f64| if at(i).is_finite() { at(i) } else { d };
    let yes = |i: usize, d: bool| if at(i).is_finite() { at(i) != 0.0 } else { d };
    let exit = |kind: usize, value: usize, target: bool| match (or(kind, 0.0) as u8, or(value, 0.0)) {
        (1, x) if x > 0.0 => Exit::Pct(x),
        (2, x) if x > 0.0 => Exit::Atr(x),
        (3, x) if x > 0.0 && target => Exit::R(x),
        _ => Exit::None,
    };
    let d = Settings::default();
    Settings {
        capital: or(0, d.capital),
        size: match or(1, 0.0) as u8 {
            1 => Size::Fixed(or(2, 1_000.0)),
            2 => Size::Risk(or(2, 0.01)),
            _ => Size::Equity(or(2, 1.0)),
        },
        leverage: or(3, 1.0),
        taker: or(4, d.taker).max(0.0),
        maker: or(5, d.maker),
        slippage: or(6, 0.0).max(0.0),
        on_close: yes(7, false),
        longs: yes(8, true),
        shorts: yes(9, true),
        stop: exit(10, 11, false),
        target: exit(12, 13, true),
        trail: exit(14, 15, false),
        atr_length: (or(16, 14.0).max(1.0).min(500.0)) as usize,
        max_bars: (or(17, 0.0).max(0.0).min(1e9)) as usize,
        mmr: or(18, 0.0).max(0.0).min(0.5),
        from: at(19),
        to: at(20),
    }
}

/// A trade's numbers, `TRADE` of them, in this order.
fn trade(t: &Trade, out: &mut Vec<f64>) {
    out.extend([
        if t.long { 1.0 } else { 0.0 },
        t.entry_bar as f64,
        t.entry_time,
        t.entry_price,
        t.exit_bar as f64,
        t.exit_time,
        t.exit_price,
        t.qty,
        t.margin,
        t.pnl,
        t.fees,
        t.funding,
        t.risk,
        f64::from(t.reason as u8),
        t.mae,
        t.mfe,
        t.equity_before,
    ]);
}

fn report(r: &Report) -> Vec<f64> {
    let mut v = Vec::with_capacity(8 + r.trades.len() * TRADE + r.equity.len() + r.ambiguous.len());
    v.extend([r.trades.len() as f64, r.equity.len() as f64, r.ambiguous.len() as f64, r.magnified as f64, r.skipped as f64, r.held as f64, f64::from(r.next), r.next_limit]);
    for t in &r.trades {
        trade(t, &mut v);
    }
    v.extend_from_slice(&r.equity);
    v.extend(r.ambiguous.iter().map(|i| *i as f64));
    v
}

/// Backtest a strategy over `n` bars laid out as `fx_run`'s, with `settings` (21 numbers:
/// capital; size kind — 0 a share of equity, 1 a fixed margin, 2 a share risked — and its
/// value; leverage; taker and maker fees; slippage; 1 to fill at the close; longs; shorts;
/// stop kind — 0 none, 1 a share of the price, 2 ATRs — and value; target kind, 3 for R
/// too, and value; trailing kind and value; ATR length; most bars held; maintenance margin
/// rate; the first and last moments, NaN for none), `inner_n` lower-timeframe bars as five
/// columns (time, open, high, low, close), and `funding_n` settlements as two (time, rate).
/// 1 when it ran, 0 when it says why not.
///
/// # Safety
/// The pointers are the page's allocations, of the lengths given.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn fx_backtest(src: *const u8, src_len: usize, inputs: *const f64, inputs_len: usize, bars: *const f64, n: usize, decimals: u32, set: *const f64, set_len: usize, inner: *const f64, inner_n: usize, funding: *const f64, funding_n: usize) -> u32 {
    let (src, inputs, all, set) = unsafe { (text(src, src_len), numbers(inputs, inputs_len), numbers(bars, n.saturating_mul(COLUMNS)), numbers(set, set_len)) };
    let (low, rates) = unsafe { (numbers(inner, inner_n.saturating_mul(5)), numbers(funding, funding_n.saturating_mul(2))) };
    let column = |k: usize| all.get(k * n..(k + 1) * n).unwrap_or(&[]);
    let bars = Bars { time: column(0), open: column(1), high: column(2), low: column(3), close: column(4), volume: column(5), buy: column(6), others: &[] };
    let lower = |k: usize| low.get(k * inner_n..(k + 1) * inner_n).unwrap_or(&[]);
    let inner = Inner { time: lower(0), open: lower(1), high: lower(2), low: lower(3), close: lower(4) };
    let paid = |k: usize| rates.get(k * funding_n..(k + 1) * funding_n).unwrap_or(&[]);
    let funding = Funding { time: paid(0), rate: paid(1) };
    let (text, values, numbers, ok) = match backtest(src, inputs, &bars, decimals.min(12) as u8, settings(set), inner, funding) {
        Ok((out, r)) => {
            let (t, values) = drawing(&out, n);
            (t, values, report(&r), 1)
        }
        Err(e) => (error(&e), Vec::new(), Vec::new(), 0),
    };
    OUT.with(|o| *o.borrow_mut() = Out { text, values });
    REPORT.with(|r| *r.borrow_mut() = numbers);
    ok
}

#[unsafe(no_mangle)]
pub extern "C" fn fx_report_ptr() -> *const f64 {
    REPORT.with(|r| r.borrow().as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn fx_report_len() -> usize {
    REPORT.with(|r| r.borrow().len())
}

/// What a formula offers and draws, without running it. 1 when it checks, 0 when it says why not.
///
/// # Safety
/// As `fx_run`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fx_describe(src: *const u8, src_len: usize) -> u32 {
    let src = unsafe { text(src, src_len) };
    let (text, ok) = match describe(src) {
        Ok(d) => {
            let mut t = String::new();
            row(&mut t, "pane", &[&u8::from(d.own_pane)]);
            // Written by tradoor's own printer: the standard one weighs some 20 kB of wasm.
            let num = tradoor_core::format::plain;
            let opt = |v: Option<f64>| v.map_or(String::new(), num);
            for i in &d.inputs {
                let options: Vec<String> = i.options.iter().map(|o| clean(o)).collect();
                row(&mut t, "input", &[&i.name, &num(i.default), &opt(i.min), &opt(i.max), &num(i.step), &clean(&i.label), &input_kind(i.kind), &options.join("\u{1f}"), &clean(&i.tab), &clean(&i.section), &clean(&i.hint)]);
            }
            for (title, k, color) in &d.plots {
                row(&mut t, "plot", &[&kind(*k), &colour(*color), &clean(title)]);
            }
            for m in &d.marks {
                row(&mut t, "mark", &[&clean(m)]);
            }
            if d.draws {
                t += "draws\t1\n";
            }
            if d.strategy {
                t += "strategy\t1\n";
            }
            if d.alerts > 0 {
                row(&mut t, "alerts", &[&d.alerts]);
            }
            (t, 1)
        }
        Err(e) => (error(&e), 0),
    };
    OUT.with(|o| *o.borrow_mut() = Out { text, values: Vec::new() });
    ok
}

#[unsafe(no_mangle)]
pub extern "C" fn fx_text_ptr() -> *const u8 {
    OUT.with(|o| o.borrow().text.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn fx_text_len() -> usize {
    OUT.with(|o| o.borrow().text.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn fx_values_ptr() -> *const f64 {
    OUT.with(|o| o.borrow().values.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn fx_values_len() -> usize {
    OUT.with(|o| o.borrow().values.len())
}
