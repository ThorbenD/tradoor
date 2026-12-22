//! The order book heatmap, worked out in the heatmap's worker
//! (web/src/engine/heat-worker.ts): the book's columns held a market, the
//! intensity range and its colours, each cell coloured into a pixel, where the
//! picture lands on the chart, the latest column carried on to the right, the
//! cells' values, the book now against the right edge, and the cells under the
//! pointer for the magnifier.
//!
//! A column is the book as it stood: the page samples it every `SAMPLE_MS`
//! into `ROWS` (1,024) rows of a price step around the price (web/src/lib/heatmap.ts),
//! and a wider column is the book at its last sample — a snapshot just before
//! it closes. The newest column follows the book as it moves, so liquidity
//! filled or pulled fades from the right edge as it goes from the book, while
//! the columns before keep what rested then.
//!
//! A chart keeps its closed columns as a picture, a pixel a cell, in the
//! worker's canvas: a column is coloured once, when it closes, and a frame is a
//! stretched copy of the picture, however much is held, and the live column.
//!
//! Complete pictures share their immutable columns with the recording. The
//! worker builds a new picture offscreen before it publishes it. Like the
//! other modules of its kind it imports nothing.
//!
//! ```text
//! heat_input() -> ptr                 ROWS f32: a sample's sizes, written before tape_put
//! heat_lut() -> ptr                   3 × 256 colours (ImageData words): the colormap, bids', asks';
//!                                     written before chart_set
//! heat_scratch() -> ptr               pixels chart_sync or chart_live wrote, STRIP × HEIGHT at most
//! heat_out() -> ptr                   OUT f64: what the last call answered with
//! heat_bytes(len) -> ptr              room for a server reply, inflated, before tape_history_in
//! tape_new(ms) -> id, tape_free(id)   a tape of columns `ms` wide
//! tape_put(id, time, step, base, mid, bid)  a sample from heat_input: its column is the book as it now stands;
//!                                     `bid` how much of the middle row (ROWS / 2, the price's) is bids
//! tape_history_in(id, len, step, replace, target, closed_before) -> n the reply's columns, as wide as the tape's,
//!                                     with explicit grid replacement only after complete decoding
//! tape_newest/oldest/step(id)
//! tape_pack(id, k0, n) -> len         3 s columns from k0 packed as the server packs them, at heat_bytes_at(),
//!                                     for the browser's database
//! tape_fine_in(id, len, step, over, target)  such packed 3 s columns (in heat_bytes) into a tape of any width,
//!                                     behind the live column unless `over`
//!                                    target 0 in either import keeps the source price grid
//! chart_new(tape) -> id, chart_free(id), chart_rebuild(id)
//! chart_set(id, tape, min, max, gamma, usd, group, sensitivity, sides)   0 min or max: worked out; group: rows a cell (SD);
//!                                     sides: 0 summed, 1 apart (bids' and asks' colours), 2 bids alone, 3 asks alone
//! chart_view(id, from, room, t0, tn, p0, p500, p1000, w, foot, bar_ms, extend, dpr) -> 1 when it reads;
//!                                     extend: 0 off, -1 to the right edge, n bars
//! chart_sync(id) -> n                 n closed columns of pixels in the scratch for the picture at x out[0],
//!                                     out[1] 1 to clear the picture first; called until it gives 0
//! chart_publish(id)                   pair the completed image with the snapshot used for drawing and interactions
//! chart_read(id, op, a, b, n) -> n    read the published snapshot:
//!     0 live column's pixels in the scratch (1 present); 1 levels in heat_out
//!     2 heat strips: source x (-1 live), y, w, h; destination x, y, w, h
//!     3 cells at least a × b CSS px: x, y, w, h, size, shade
//!     4 profile cells: x, y, w, h, side, summed depth's x, shade
//!     5 lens at a, b: n times, span, n prices, step, n×n sizes, n×n shades, mid
//!     6 prices a, b mapped to CSS y; output also gives the plot width
//! ```
use std::cell::RefCell;
use std::rc::Rc;

/// A sample of the book this often: the finest column.
pub const SAMPLE_MS: f64 = 3_000.0;
/// Columns kept a tape.
pub const COLUMNS: usize = 3_600;
/// Price rows a column holds, centred on the price when it was taken.
pub use tradoor_codec::heat::ROWS;
/// The row the price was in: under it bids alone, over it asks alone, in it both.
const MID: usize = ROWS / 2;
/// Rows of a chart's picture: room for the price to wander before it is made again.
pub const HEIGHT: usize = ROWS * 2;
/// Columns coloured a call, at most.
pub const STRIP: usize = 64;
/// Initial room for draw and hover results. Dense cell labels can grow it.
pub const OUT: usize = 6 * 1_500;
/// Colours a colormap.
pub const LUT: usize = 256;
/// The worked-out range is looked for again after this many new columns, over this many of the latest.
const RELEVEL: i64 = 10;
const LEVEL_SPAN: i64 = 100;
/// The book now against the right edge: its longest bar, and its summed depth at the deepest.
const PROFILE_PX: f64 = 110.0;
const DEPTH_PX: f64 = 160.0;
/// Columns a cell's figure may take together, where one is too narrow to hold it.
const MAX_CELL_SPAN: i64 = 12;
/// A log scale is drawn in strips of this many rows, each straight enough.
const LOG_STRIP: usize = 16;
const MIN_CELL_PX: f64 = 2.0;

const COLS: i64 = COLUMNS as i64;

fn slot(k: i64) -> usize {
    k.rem_euclid(COLS) as usize
}

struct TapeColumn {
    base: i32,
    mid: f64,
    bid: f32,
    sizes: [f32; ROWS],
    close: bool,
}

impl TapeColumn {
    #[inline(never)]
    fn sides(&self, r: usize) -> (f32, f32) {
        let s = self.sizes[r];
        let b = if r < MID { s } else if r > MID { 0.0 } else { self.bid.min(s).max(0.0) };
        (b, s - b)
    }
}

/// A market's ring of columns, `ms` wide. The published image shares its
/// snapshot; publishing or replacing a book never copies the other books.
#[derive(Clone)]
pub struct Tape {
    columns: Vec<Option<Rc<TapeColumn>>>,
    revision: u32,
    pub newest: i64,
    /// First live column on this grid, protected from browser history.
    live_from: i64,
    pub step: f64,
    pub ms: f64,
}

impl Tape {
    pub fn new(ms: f64) -> Self {
        Self { columns: vec![None; COLUMNS], revision: 0, newest: -1, live_from: i64::MAX, step: 0.0, ms: ms.max(SAMPLE_MS) }
    }

    fn align(&mut self, step: f64) {
        if step != self.step {
            self.columns.fill(None);
            self.revision = self.revision.wrapping_add(1);
            self.newest = -1;
            self.live_from = i64::MAX;
            self.step = step;
        }
    }

    /// Column `k` as the book stood, its first row `base` (rows are `floor(price / step)`).
    pub fn put(&mut self, k: i64, step: f64, base: i32, mid: f64, bid: f32, sizes: &[f32]) {
        self.put_book(k, step, base, mid, bid, sizes, true);
    }

    #[allow(clippy::too_many_arguments)]
    fn put_book(&mut self, k: i64, step: f64, base: i32, mid: f64, bid: f32, sizes: &[f32], close: bool) {
        self.align(step);
        if k < 0 || k <= self.newest - COLS {
            return;
        }
        let columns = &mut self.columns;
        // The columns skipped since the newest are gaps.
        for j in (self.newest + 1).max(k - COLS + 1)..k {
            columns[slot(j)] = None;
        }
        let mut column = TapeColumn { base, mid, bid, sizes: [0.0; ROWS], close };
        let n = sizes.len().min(ROWS);
        column.sizes[..n].copy_from_slice(&sizes[..n]);
        columns[slot(k)] = Some(Rc::new(column));
        self.revision = self.revision.wrapping_add(1);
        self.newest = self.newest.max(k);
    }

    pub fn column_of(&self, time: f64) -> i64 {
        (time / self.ms).floor() as i64
    }

    pub fn sample(&mut self, time: f64, step: f64, base: i32, mid: f64, bid: f32, sizes: &[f32]) {
        let close = self.is_close(time);
        self.put_book(self.column_of(time), step, base, mid, bid, sizes, close);
    }

    fn is_close(&self, time: f64) -> bool {
        time >= (self.column_of(time) as f64 + 1.0) * self.ms - SAMPLE_MS
    }

    fn column(&self, k: i64) -> Option<&TapeColumn> {
        if k < 0 || k > self.newest || k <= self.newest - COLS { return None; }
        self.columns[slot(k)].as_deref()
    }

    pub fn holds(&self, k: i64) -> bool {
        self.column(k).is_some()
    }

    pub fn at(&self, k: i64, g: i64) -> f32 {
        let (b, a) = self.sides_at(k, g);
        b + a
    }

    #[inline(never)]
    pub fn sides_at(&self, k: i64, g: i64) -> (f32, f32) {
        let Some(column) = self.column(k) else { return (0.0, 0.0) };
        let r = g - i64::from(column.base);
        if (0..ROWS as i64).contains(&r) { column.sides(r as usize) } else { (0.0, 0.0) }
    }

    pub fn oldest(&self) -> i64 {
        (0.max(self.newest - COLS + 1)..=self.newest).find(|&k| self.holds(k)).unwrap_or(-1)
    }

    fn base_of(&self, k: i64) -> i64 {
        self.column(k).map_or(0, |c| i64::from(c.base))
    }
}

/// Which side of the book a chart shows, and how.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sides {
    /// Bids and asks summed, in the colormap.
    Summed,
    /// Bids in theirs, asks in theirs.
    Apart,
    Bids,
    Asks,
}

impl Sides {
    fn of(v: u32) -> Self {
        match v {
            1 => Self::Apart,
            2 => Self::Bids,
            3 => Self::Asks,
            _ => Self::Summed,
        }
    }

    /// What a row of bids `b` and asks `a` counts for.
    fn size(self, b: f32, a: f32) -> f32 {
        match self {
            Self::Bids => b,
            Self::Asks => a,
            _ => b + a,
        }
    }
}

/// The worked-out range: hide the faintest 15%, 30% or 55% of occupied cells,
/// depending on sensitivity, and give the biggest walls the top of the range.
/// `cells` is put in another order.
pub fn levels(cells: &mut [f64], sensitivity: u8) -> (f64, f64) {
    if cells.is_empty() {
        return (0.0, 0.0);
    }
    let floor = [0.15, 0.30, 0.55][usize::from(sensitivity.min(2))];
    // tradoor_core's sort, not the standard library's: that weighs some 5 kB of wasm.
    tradoor_core::sort::heap_sort_by(cells, |a, b| a < b);
    let at = |q: f64| cells[((q * cells.len() as f64) as usize).min(cells.len() - 1)];
    let lo = at(floor);
    let hi = at(0.995).max(lo * 1.5);
    (lo, hi)
}

/// A size's place on the colormap, 0 to LUT - 1, or -1 below the range: left as the chart's background.
pub fn shade(size: f64, lo: f64, hi: f64, gamma: f64) -> i32 {
    if !(size >= lo) || !(lo > 0.0) || !(hi > lo) {
        return -1;
    }
    let t = ((size - lo) / (hi - lo)).min(1.0).powf(gamma);
    ((t * (LUT - 1) as f64).round() as i32).clamp(0, LUT as i32 - 1)
}

/// Where the price pane stands and how time and price meet it, from the chart
/// engine's numbers (web/src/engine/worker.ts, `heat`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    from: f64,
    newest: f64,
    tn: f64,
    bar_ms: f64,
    px: f64,
    log: bool,
    a: f64,
    b: f64,
    pub w: f64,
    pub foot: f64,
    /// The latest column carried on: 0 not, -1 to the right edge, else so many bars.
    extend: f64,
}

impl View {
    /// `from` the logical bar at x 0, `room` the bars of room past the newest,
    /// `t0` the time of the bar nearest x 0 and `tn` the newest's, the prices at
    /// y 0, 500 and 1000, `w` the plot's width, `foot` the price pane's foot.
    #[allow(clippy::too_many_arguments)]
    pub fn new(from: f64, room: f64, t0: f64, tn: f64, p0: f64, p500: f64, p1000: f64, w: f64, foot: f64, bar_ms: f64, extend: f64) -> Option<Self> {
        if ![from, room, t0, tn, p0, p500, p1000, w, foot].iter().all(|v| v.is_finite()) || !(bar_ms > 0.0) || !(w > 0.0) || p0 == p1000 {
            return None;
        }
        // The bar at x 0 is the whole one nearest `from`; the newest is as many bars on as its time is.
        let newest = from.round().max(0.0) + (tn - t0) / bar_ms;
        let span = newest + room + 0.5 - from;
        if !(span > 0.0) {
            return None;
        }
        // A log scale puts the middle price below the middle of the two.
        let log = p0 > 0.0 && p1000 > 0.0 && (p500 - (p0 + p1000) / 2.0).abs() > (p0 - p1000).abs() * 1e-4;
        let f = |p: f64| if log { p.ln() } else { p };
        Some(Self { from, newest, tn, bar_ms, px: w / span, log, a: f(p0), b: f(p1000), w, foot, extend })
    }

    pub fn x(&self, t: f64) -> f64 {
        (self.newest + (t - self.tn) / self.bar_ms - 0.5 - self.from) * self.px
    }

    pub fn time(&self, x: f64) -> f64 {
        self.tn + (x / self.px + self.from + 0.5 - self.newest) * self.bar_ms
    }

    pub fn y(&self, p: f64) -> f64 {
        let u = if self.log { p.ln() } else { p };
        (self.a - u) / (self.a - self.b) * 1000.0
    }

    pub fn price(&self, y: f64) -> f64 {
        let u = self.a + (self.b - self.a) * y / 1000.0;
        if self.log { u.exp() } else { u }
    }
}

/// A chart showing a tape: its colours and range, and its picture as drawn so far.
#[derive(Clone)]
pub struct Chart {
    pub tape: usize,
    /// The colormap, then bids' and asks' ramps.
    lut: [u32; LUT * 3],
    sides: Sides,
    /// The range asked for; 0 for the worked-out one.
    min: f64,
    max: f64,
    gamma: f64,
    usd: bool,
    /// Rows a cell: 1 at HD, more at SD.
    group: i64,
    /// Additional grouping to keep zoomed-out cells legible.
    fold: i64,
    sensitivity: u8,
    /// The worked-out range, and the least and most held, for the page's slider.
    auto: (f64, f64),
    span: (f64, f64),
    /// The global row at the picture's top.
    g_top: i64,
    built: bool,
    /// The newest closed column on the picture: the live one is drawn every frame.
    drawn_to: i64,
    /// Columns still to colour: `cursor` to `end`.
    cursor: i64,
    end: i64,
    since_level: i64,
    level_window: [i64; 4],
    view: Option<View>,
    /// The picture is being made again: cleared before its first run.
    pub fresh: bool,
}

impl Chart {
    pub fn new(tape: usize) -> Self {
        Self {
            tape,
            lut: [0; LUT * 3],
            sides: Sides::Summed,
            min: 0.0,
            max: 0.0,
            gamma: 1.0,
            usd: true,
            group: 1,
            fold: 1,
            sensitivity: 1,
            auto: (0.0, 0.0),
            span: (0.0, 0.0),
            g_top: 0,
            built: false,
            drawn_to: -1,
            cursor: 0,
            end: -1,
            since_level: 0,
            level_window: [0; 4],
            view: None,
            fresh: false,
        }
    }

    pub fn colormap(&mut self, lut: &[u32]) {
        let n = self.lut.len();
        if lut.len() >= n && self.lut[..] != lut[..n] {
            self.lut.copy_from_slice(&lut[..n]);
            self.rebuild();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set(&mut self, min: f64, max: f64, gamma: f64, usd: bool, group: i64, sensitivity: u8, sides: Sides) {
        let gamma = if gamma > 0.0 { gamma.clamp(0.1, 10.0) } else { 1.0 };
        let next = (min.max(0.0), max.max(0.0), gamma, usd, group.clamp(1, 16), sensitivity.min(2), sides);
        if next != (self.min, self.max, self.gamma, self.usd, self.group, self.sensitivity, self.sides) {
            // Another unit, cell or side: the worked-out range is of other numbers.
            if (next.3, next.4, next.5, next.6) != (self.usd, self.group, self.sensitivity, self.sides) {
                self.auto = (0.0, 0.0);
            }
            (self.min, self.max, self.gamma, self.usd, self.group, self.sensitivity, self.sides) = next;
            self.rebuild();
        }
    }

    /// A cell's colour: apart, from its side's ramp, asks where they are the more of it.
    fn colour(&self, shade: i32, lean: f64) -> u32 {
        let ramp = match self.sides {
            Sides::Apart if lean > 0.0 => 2,
            Sides::Apart => 1,
            _ => 0,
        };
        self.lut[ramp * LUT + shade as usize]
    }

    pub fn rebuild(&mut self) {
        self.built = false;
        self.end = self.cursor - 1;
    }

    fn rows(&self) -> i64 {
        self.group.max(self.fold)
    }

    pub fn set_view(&mut self, view: Option<View>, step: f64, dpr: f64) {
        self.view = view;
        if let Some(v) = view.filter(|_| step > 0.0 && dpr > 0.0) {
            let p = v.price(v.foot / 2.0);
            let row_px = (v.y(p) - v.y(p + step)).abs() * dpr;
            let current = self.fold as f64 * row_px;
            if current < MIN_CELL_PX * 0.8 || current >= MIN_CELL_PX * 2.5 {
                let rows = self.rows();
                self.fold = 1;
                while self.fold < 64 && (self.fold as f64) * row_px < MIN_CELL_PX {
                    self.fold *= 2;
                }
                if self.rows() != rows {
                    self.auto = (0.0, 0.0);
                    self.rebuild();
                }
            }
        }
    }

    /// The range in use: what was asked for, else what was worked out.
    fn range(&self) -> (f64, f64) {
        let hi = if self.max > 0.0 {
            self.max
        } else if self.auto.1 <= self.min {
            self.min * 1.5
        } else {
            self.auto.1
        };
        let lo = if self.min > 0.0 {
            self.min
        } else if self.max > 0.0 && self.auto.0 >= hi {
            hi / 1.5
        } else {
            self.auto.0
        };
        (lo, if hi > lo { hi } else { lo * 1.0001 })
    }

    /// A cell's size in the unit shown: coins, or the quote at the cell's price.
    fn value(&self, size: f64, g: i64, step: f64) -> f64 {
        if self.usd { size * (g as f64 + 0.5 * self.rows() as f64) * step } else { size }
    }

    /// Column `k`'s cells of the side(s) shown: each cell's rows summed, by the cell's lowest
    /// global row, with its asks less its bids (in coins) — which side it leans to.
    fn cells(&self, tape: &Tape, k: i64, out: &mut Vec<(i64, f64, f64)>) {
        self.cells_of(tape, k, self.sides, out);
    }

    fn cells_of(&self, tape: &Tape, k: i64, sides: Sides, out: &mut Vec<(i64, f64, f64)>) {
        if let Some(column) = tape.column(k) {
            self.fold_cells(column, tape.step, sides, 0..ROWS, out);
        } else {
            out.clear();
        }
    }

    fn fold_cells(&self, column: &TapeColumn, step: f64, sides: Sides, range: std::ops::Range<usize>, out: &mut Vec<(i64, f64, f64)>) {
        out.clear();
        let base = i64::from(column.base);
        let rows = self.rows();
        for r in range {
            let (b, a) = column.sides(r);
            let s = sides.size(b, a);
            if s <= 0.0 {
                continue;
            }
            let g = (base + r as i64).div_euclid(rows) * rows;
            let lean = f64::from(a - b);
            match out.last_mut() {
                Some(last) if last.0 == g => (last.1, last.2) = (last.1 + f64::from(s), last.2 + lean),
                _ => out.push((g, f64::from(s), lean)),
            }
        }
        for c in out.iter_mut() {
            c.1 = self.value(c.1, c.0, step);
        }
    }

    /// The cell holding global row `g` in column `k`: its size, and which side it leans to.
    fn cell_at(&self, tape: &Tape, k: i64, g: i64) -> (f64, f64) {
        let rows = self.rows();
        let g0 = g.div_euclid(rows) * rows;
        let (mut s, mut lean) = (0.0, 0.0);
        for r in g0..g0 + rows {
            let (b, a) = tape.sides_at(k, r);
            s += f64::from(self.sides.size(b, a));
            lean += f64::from(a - b);
        }
        (self.value(s, g0, tape.step), lean)
    }

    fn visible_window(&self, tape: &Tape) -> [i64; 4] {
        let first = tape.newest - COLS + 1;
        let Some(v) = self.view else {
            return [tape.newest - LEVEL_SPAN + 1, tape.newest, i64::MIN / 2, i64::MAX / 2];
        };
        let (top, foot) = (v.price(0.0), v.price(v.foot));
        [
            first.max(tape.column_of(v.time(0.0))),
            tape.newest.min(tape.column_of(v.time(v.w))),
            (top.min(foot) / tape.step).floor() as i64,
            (top.max(foot) / tape.step).ceil() as i64,
        ]
    }

    /// The worked-out range from cells in the visible pane.
    fn relevel(&mut self, tape: &Tape, cells: &mut Vec<f64>, window: [i64; 4]) -> bool {
        self.level_window = window;
        let [first, last, low, high] = window;
        let stride = ((last.saturating_sub(first) / LEVEL_SPAN) + 1).max(1);
        let mut next = last;
        let rows = self.rows();
        // Include each whole fold cell crossing a pane edge, clipped to the
        // actual book in each column. A disjoint book needs no folding.
        let low = low.div_euclid(rows).saturating_mul(rows);
        let high = high.saturating_sub(1).div_euclid(rows).saturating_mul(rows).saturating_add(rows);
        cells.clear();
        let mut col = Vec::with_capacity(ROWS);
        for k in (first..=last).rev() {
            if k > next {
                continue;
            }
            let Some(column) = tape.column(k) else { continue };
            let base = i64::from(column.base);
            let start = low.max(base);
            let end = high.min(base + ROWS as i64);
            if start >= end {
                continue;
            }
            self.fold_cells(column, tape.step, self.sides, (start - base) as usize..(end - base) as usize, &mut col);
            // Step from a column with visible cells, so time or price gaps
            // cannot put every occupied column between sample points.
            if !col.is_empty() {
                cells.extend(col.iter().map(|c| c.1));
                next = k - stride;
            }
        }
        let (least, most) = cells.iter().fold((f64::INFINITY, 0.0f64), |(a, b), &v| (a.min(v), b.max(v)));
        self.span = if least.is_finite() { (least, most) } else { (0.0, 0.0) };
        let (lo, hi) = levels(cells, self.sensitivity);
        let moved = !(self.auto.0 > 0.0) || (lo / self.auto.0 - 1.0).abs() > 0.15 || (hi / self.auto.1 - 1.0).abs() > 0.15;
        if moved {
            self.auto = (lo, hi);
        }
        // Only a range not asked for moves the colours.
        moved && (self.min == 0.0 || self.max == 0.0)
    }

    fn begin_build(&mut self, tape: &Tape) {
        self.g_top = tape.base_of(tape.newest) + (ROWS / 2 + HEIGHT / 2) as i64 - 1;
        self.built = true;
        self.since_level = 0;
        // Only what is held is coloured: the rest of the picture is cleared whole.
        self.cursor = tape.oldest().max(tape.newest - COLS + 1);
        self.end = tape.newest - 1;
        self.drawn_to = tape.newest - 1;
        self.fresh = true;
    }

    /// The next run of closed columns to colour, into `px`: where it goes on the picture and how many, or none left.
    pub fn sync(&mut self, tape: &Tape, cells: &mut Vec<f64>, px: &mut [u32]) -> Option<(usize, usize)> {
        if tape.newest < 0 {
            return None;
        }
        let closed = tape.newest - 1;
        if self.cursor > self.end {
            let window = self.visible_window(tape);
            let fits = |k: i64| tape.base_of(k) >= self.g_top - HEIGHT as i64 + 1 && tape.base_of(k) + ROWS as i64 - 1 <= self.g_top;
            if !self.built || closed - self.drawn_to > STRIP as i64 || self.drawn_to > closed || !fits(tape.newest) {
                self.relevel(tape, cells, window);
                self.begin_build(tape);
            } else {
                // A few pixels of panning should not recolour the whole picture.
                let [first, last, low, high] = self.level_window;
                let time_margin = (last.saturating_sub(first) / 8).max(1) as u64;
                let price_margin = (high.saturating_sub(low) / 8).max(1) as u64;
                let moved = window[0].abs_diff(first).max(window[1].abs_diff(last)) >= time_margin
                    || window[2].abs_diff(low).max(window[3].abs_diff(high)) >= price_margin;
                self.since_level += closed - self.drawn_to;
                if (moved || self.since_level >= RELEVEL) && {
                    self.since_level = 0;
                    self.relevel(tape, cells, window)
                } {
                    self.begin_build(tape);
                } else if closed != self.drawn_to {
                    self.cursor = self.drawn_to + 1;
                    self.end = closed;
                    self.drawn_to = closed;
                }
            }
        }
        if self.cursor > self.end {
            // A picture just begun with nothing closed: `fresh` still says to clear it.
            return None;
        }
        let k0 = self.cursor;
        let x0 = slot(k0);
        let n = STRIP.min((self.end - k0 + 1) as usize).min(COLUMNS - x0);
        let mut col = Vec::with_capacity(ROWS);
        for x in 0..n {
            self.paint_column(tape, k0 + x as i64, px, x, n, &mut col);
        }
        self.cursor += n as i64;
        Some((x0, n))
    }

    fn paint_column(&self, tape: &Tape, k: i64, px: &mut [u32], x: usize, stride: usize, col: &mut Vec<(i64, f64, f64)>) {
        for y in 0..HEIGHT {
            px[y * stride + x] = 0;
        }
        self.cells(tape, k, col);
        let (lo, hi) = self.range();
        for &(g0, v, lean) in col.iter() {
            let s = shade(v, lo, hi, self.gamma);
            if s < 0 {
                continue;
            }
            let colour = self.colour(s, lean);
            for g in g0..g0 + self.rows() {
                let y = self.g_top - g;
                if (0..HEIGHT as i64).contains(&y) {
                    px[y as usize * stride + x] = colour;
                }
            }
        }
    }

    /// The live column's pixels, into `px` (one wide): the book as it stands, drawn fresh every frame.
    pub fn live_column(&self, tape: &Tape, px: &mut [u32]) -> bool {
        if !self.built || !tape.holds(tape.newest) {
            return false;
        }
        let mut col = Vec::with_capacity(ROWS);
        self.paint_column(tape, tape.newest, px, 0, 1, &mut col);
        true
    }

    /// The picture's copies onto the chart, eight numbers each: a run of closed
    /// columns up to where the picture wraps; on a log scale, in strips. The live
    /// column comes from the scratch (source x -1), carried on to the right where asked.
    pub fn heat_ops(&self, tape: &Tape, out: &mut [f64]) -> usize {
        let Some(v) = self.view.filter(|_| self.built && tape.newest >= 0) else { return 0 };
        let (ms, step) = (tape.ms, tape.step);
        let mut k = (tape.newest - COLS + 1).max(tape.column_of(v.time(0.0)));
        let last = tape.newest.min(tape.column_of(v.time(v.w)));
        let strip = if v.log { LOG_STRIP } else { HEIGHT };
        let mut n = 0;
        let mut copy = |n: &mut usize, sx: f64, sw: f64, x0: f64, x1: f64| {
            for y in (0..HEIGHT).step_by(strip) {
                if (*n + 1) * 8 > out.len() {
                    return;
                }
                let a = v.y((self.g_top + 1 - y as i64) as f64 * step);
                let b = v.y((self.g_top + 1 - (y + strip) as i64) as f64 * step);
                out[*n * 8..(*n + 1) * 8].copy_from_slice(&[sx, y as f64, sw, strip as f64, x0, a, x1 - x0, b - a]);
                *n += 1;
            }
        };
        let closed = last.min(tape.newest - 1);
        while k <= closed {
            let end = closed.min(k + (COLUMNS - slot(k)) as i64 - 1);
            copy(&mut n, slot(k) as f64, (end - k + 1) as f64, v.x(k as f64 * ms), v.x((end + 1) as f64 * ms));
            k = end + 1;
        }
        if tape.holds(tape.newest) && last >= tape.newest {
            let x0 = v.x(tape.newest as f64 * ms);
            let mut x1 = v.x((tape.newest + 1) as f64 * ms);
            if v.extend < 0.0 {
                x1 = x1.max(v.w);
            } else if v.extend > 0.0 {
                x1 = x1.max(v.x(v.tn) + v.extend * v.px);
            }
            copy(&mut n, -1.0, 1.0, x0, x1);
        }
        n
    }

    /// The cells, for their values, where a row is drawn at least `min_h` tall: x, y, w, h, size,
    /// colour. Columns narrower than `min_w` are
    /// taken a few together (up to MAX_CELL_SPAN), on fixed boundaries so the figures stand
    /// still as the chart pans, each the book at its group's last column, as a wider column is.
    pub fn cell_ops(&self, tape: &Tape, min_w: f64, min_h: f64, out: &mut Vec<f64>) -> usize {
        let Some(v) = self.view.filter(|_| self.built && tape.newest >= 0) else { return 0 };
        let (ms, step) = (tape.ms, tape.step);
        let column = v.x(ms) - v.x(0.0);
        let rows = self.rows();
        let p_foot = v.price(v.foot);
        let p_top = v.price(0.0);
        let p = p_top.min(p_foot);
        let max_height = (v.y(p) - v.y(p + step * rows as f64)).abs();
        let span = ((min_w / column.max(1e-9)).ceil() as i64).max(1);
        if max_height < min_h || span > MAX_CELL_SPAN {
            return 0;
        }
        let cw = column * span as f64;
        let (lo, hi) = self.range();
        let k0 = (tape.newest - COLS + 1).max(tape.column_of(v.time(0.0))).div_euclid(span) * span;
        let k1 = tape.newest.min(tape.column_of(v.time(v.w)));
        // On an inverted scale the foot is the top price: the rows on screen either way.
        let (g_lo, g_hi) = ((p_top.min(p_foot) / step).floor() as i64, (p_top.max(p_foot) / step).ceil() as i64);
        let mut col = Vec::with_capacity(ROWS);
        let mut n = 0;
        let mut k = k0;
        while k <= k1 {
            let start = k;
            k += span;
            let Some(last) = (start..k).rev().find(|&j| tape.holds(j)) else { continue };
            self.cells(tape, last, &mut col);
            for &(g0, s, _) in col.iter().filter(|c| c.0 + rows > g_lo && c.0 <= g_hi) {
                if (n + 1) * 6 > out.len() {
                    out.resize(out.len().max(6) * 2, 0.0);
                }
                let (a, b) = (v.y(g0 as f64 * step), v.y((g0 + rows) as f64 * step));
                let ch = (b - a).abs();
                if ch < min_h {
                    continue;
                }
                let (x0, y0) = (v.x(start as f64 * ms), a.min(b));
                out[n * 6..(n + 1) * 6].copy_from_slice(&[x0, y0, cw, ch, s, f64::from(shade(s, lo, hi, self.gamma))]);
                n += 1;
            }
        }
        n
    }

    /// The book now against the right edge: a bar a cell, as long as its size
    /// against the biggest, asks above the price and bids below, and the depth
    /// summed out from the price each way, for a line. Seven numbers a cell: x, y,
    /// w, h, side (1 ask, 0 bid), the summed depth's x, and its colour on the heatmap's scale.
    pub fn profile_ops(&self, tape: &Tape, out: &mut [f64]) -> usize {
        let Some(v) = self.view.filter(|_| tape.holds(tape.newest)) else { return 0 };
        let step = tape.step;
        let mut col = Vec::with_capacity(ROWS);
        // Both sides of the book, whichever the heatmap shows: each cell on the side it leans to.
        self.cells_of(tape, tape.newest, Sides::Summed, &mut col);
        // Only what is on screen counts toward the longest bar and the deepest sum.
        // A cell's top and bottom on screen, whichever way up the scale is.
        let edges = |g0: i64| {
            let (a, b) = (v.y((g0 + self.rows()) as f64 * step), v.y(g0 as f64 * step));
            (a.min(b), a.max(b))
        };
        let shown = |g0: i64| {
            let (y0, y1) = edges(g0);
            y1 >= 0.0 && y0 <= v.foot
        };
        let most = col.iter().filter(|c| shown(c.0)).map(|c| c.1).fold(0.0, f64::max);
        if !(most > 0.0) {
            return 0;
        }
        // Summed out from the price: asks upward from the lowest, bids downward from the highest.
        let mut depth = vec![0.0; col.len()];
        let mut sum = 0.0;
        for (i, c) in col.iter().enumerate().filter(|(_, c)| c.2 > 0.0) {
            sum += c.1;
            depth[i] = sum;
        }
        sum = 0.0;
        for (i, c) in col.iter().enumerate().rev().filter(|(_, c)| c.2 <= 0.0) {
            sum += c.1;
            depth[i] = sum;
        }
        let deepest = col.iter().zip(&depth).filter(|(c, _)| shown(c.0)).map(|(_, d)| *d).fold(0.0, f64::max).max(f64::MIN_POSITIVE);
        // A narrow chart, a phone's, keeps most of itself for the candles.
        let (bar_px, depth_px) = (PROFILE_PX.min(v.w * 0.14), DEPTH_PX.min(v.w * 0.2));
        let (lo, hi) = self.range();
        let mut n = 0;
        for (i, &(g0, s, lean)) in col.iter().enumerate() {
            if !shown(g0) || (n + 1) * 7 > out.len() {
                continue;
            }
            let (y0, y1) = edges(g0);
            let len = (bar_px * s / most).max(1.0);
            let h = (y1 - y0 - if y1 - y0 > 3.0 { 1.0 } else { 0.0 }).max(1.0);
            let shade = f64::from(shade(s, lo, hi, self.gamma));
            out[n * 7..(n + 1) * 7].copy_from_slice(&[v.w - len, y0, len, h, f64::from(u8::from(lean > 0.0)), v.w - depth_px * depth[i] / deepest, shade]);
            n += 1;
        }
        n
    }

    /// The cells around `x, y`: `size` columns by `size` rows (3 or 5), a column as wide as about ten pixels.
    pub fn hover(&self, tape: &Tape, x: f64, y: f64, size: usize, out: &mut [f64]) -> bool {
        let Some(v) = self.view.filter(|_| tape.newest >= 0) else { return false };
        if x > v.w || y < 0.0 || y > v.foot {
            return false;
        }
        let size = if size >= 5 { 5 } else { 3 };
        let half = (size / 2) as i64;
        let (ms, step) = (tape.ms, tape.step);
        let group = ((10.0 / (v.x(ms) - v.x(0.0)).max(1e-9)).ceil() as i64).max(1);
        let k = tape.column_of(v.time(x)).div_euclid(group) * group;
        if k + group - 1 < tape.newest - COLS + 1 || k > tape.newest {
            return false;
        }
        let rows = self.rows();
        let g = ((v.price(y) / step).floor() as i64).div_euclid(rows) * rows;
        let cols: Vec<i64> = (-half..=half).map(|d| k + d * group).collect();
        let cells: Vec<i64> = (-half..=half).rev().map(|d| g + d * rows).collect();
        if !cols.iter().any(|&c| (c..c + group).any(|j| tape.holds(j))) {
            return false;
        }
        let (lo, hi) = self.range();
        let (p0, c0) = (size + 1, 2 * size + 2);
        let s0 = c0 + size * size;
        for (i, c) in cols.iter().enumerate() {
            out[i] = *c as f64 * ms;
        }
        out[size] = group as f64 * ms;
        for (i, r) in cells.iter().enumerate() {
            out[p0 + i] = *r as f64 * step;
        }
        out[2 * size + 1] = step * rows as f64;
        for (ri, &row) in cells.iter().enumerate() {
            for (ci, &c) in cols.iter().enumerate() {
                // A wider cell of the lens is the book at its last column, as a wider column is.
                let (s, lean) = (c..c + group).rev().find(|&j| tape.holds(j)).map_or((0.0, 0.0), |j| self.cell_at(tape, j, row));
                let sh = shade(s, lo, hi, self.gamma);
                out[c0 + ri * size + ci] = s;
                out[s0 + ri * size + ci] = f64::from(if sh >= 0 && self.sides == Sides::Apart && lean > 0.0 { sh + LUT as i32 } else { sh });
            }
        }
        let mk = (k + group - 1).min(tape.newest);
        out[s0 + size * size] = tape.column(mk).or_else(|| tape.column(tape.newest)).map_or(0.0, |c| c.mid);
        true
    }
}

struct ChartSlot {
    build: Chart,
    shown: Option<(Chart, Tape)>,
}

struct State {
    tapes: Vec<Option<Tape>>,
    charts: Vec<Option<ChartSlot>>,
    input: Vec<f32>,
    lut: Vec<u32>,
    bytes: Vec<u8>,
    scratch: Vec<u32>,
    out: Vec<f64>,
    cells: Vec<f64>,
}

thread_local! {
    static S: RefCell<State> = RefCell::new(State {
        tapes: Vec::new(),
        charts: Vec::new(),
        input: vec![0.0; ROWS],
        lut: vec![0; LUT * 3],
        bytes: Vec::new(),
        scratch: vec![0; STRIP * HEIGHT],
        out: vec![0.0; OUT],
        cells: Vec::with_capacity(LEVEL_SPAN as usize * ROWS),
    });
}

/// A free place in `list`, or a new one at its end.
fn place<T>(list: &mut Vec<Option<T>>, item: T) -> u32 {
    match list.iter().position(Option::is_none) {
        Some(i) => {
            list[i] = Some(item);
            i as u32
        }
        None => {
            list.push(Some(item));
            (list.len() - 1) as u32
        }
    }
}

macro_rules! ptr {
    ($name:ident, $field:ident, $t:ty) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $name() -> *const $t {
            S.with_borrow(|s| s.$field.as_ptr())
        }
    };
}
ptr!(heat_input, input, f32);
ptr!(heat_lut, lut, u32);
ptr!(heat_scratch, scratch, u32);
ptr!(heat_out, out, f64);

/// Room for `len` bytes, kept for the next reply: it grows to the largest and stays.
#[unsafe(no_mangle)]
pub extern "C" fn heat_bytes(len: usize) -> *mut u8 {
    S.with_borrow_mut(|s| {
        s.bytes.clear();
        s.bytes.resize(len, 0);
        s.bytes.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn tape_new(ms: f64) -> u32 {
    S.with_borrow_mut(|s| place(&mut s.tapes, Tape::new(ms)))
}

/// The tape's memory given back, for the next tape to take.
#[unsafe(no_mangle)]
pub extern "C" fn tape_free(id: u32) {
    S.with_borrow_mut(|s| {
        if let Some(t) = s.tapes.get_mut(id as usize) {
            *t = None;
        }
    });
}

fn with_tape<R>(id: u32, none: R, f: impl FnOnce(&mut Tape, &mut Vec<u8>, &[f32]) -> R) -> R {
    S.with_borrow_mut(|s| {
        let State { tapes, bytes, input, .. } = s;
        let Some(tape) = tapes.get_mut(id as usize).and_then(Option::as_mut) else { return none };
        f(tape, bytes, input)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn tape_align(id: u32, step: f64) {
    with_tape(id, (), |t, _, _| t.align(step));
}

#[unsafe(no_mangle)]
pub extern "C" fn tape_put(id: u32, time: f64, step: f64, base: i32, mid: f64, bid: f64) {
    with_tape(id, (), |t, _, input| {
        t.sample(time, step, base, mid, bid as f32, input);
        t.live_from = t.live_from.min(t.column_of(time));
    });
}

/// Recorded sizes have only their source row's price precision. Place each row at its
/// centre when changing grids, and keep the bid portion of the new middle row.
fn put_recorded(tape: &mut Tape, k: i64, column: &tradoor_codec::heat::Column, source: f64, step: f64, close: bool) {
    let mid_row = column.base + MID as i64;
    let mut sizes = [0f32; ROWS];
    if source == step {
        for (v, q) in sizes.iter_mut().zip(&column.q) {
            *v = tradoor_codec::heat::size_of(*q) as f32;
        }
        let bid = tradoor_codec::heat::size_of(column.bid) as f32;
        tape.put_book(k, step, column.base as i32, mid_row as f64 * step, bid, &sizes, close);
        return;
    }

    let price = |row: i64| (row as f64 + 0.5) * source;
    let mid = price(mid_row);
    let base = (mid / step).floor() as i64 - MID as i64;
    let mut bid = 0.0;
    for r in 0..ROWS {
        let at = (price(column.base + r as i64) / step).floor() as i64 - base;
        if (0..ROWS as i64).contains(&at) {
            let (bids, asks) = column.sides(r);
            sizes[at as usize] += (bids + asks) as f32;
            if at == MID as i64 {
                bid += bids as f32;
            }
        }
    }
    tape.put_book(k, step, base as i32, mid, bid, &sizes, close);
}

/// A reply of the server's (crates/codec heat, inflated) from heat_bytes into the tape: its
/// columns as wide as the tape's. A changed grid is applied only once the
/// entire reply has been decoded. The columns read, or -1.
#[unsafe(no_mangle)]
pub extern "C" fn tape_history_in(id: u32, len: usize, step: f64, replace: u32, target: f64, closed_before: f64) -> f64 {
    with_tape(id, -1.0, |t, bytes, _| {
        let grid = if target > 0.0 { target } else { step };
        if !step.is_finite() || step <= 0.0 || !grid.is_finite() || grid < step
            || (replace == 0 && t.step != 0.0 && t.step != grid) {
            return -1.0;
        }
        let Some(columns) = bytes.get(..len).and_then(tradoor_codec::heat::decode) else { return -1.0 };
        if columns.is_empty() {
            return 0.0;
        }
        t.align(grid);
        let repair = closed_before > 0.0;
        for c in &columns {
            if repair && c.k >= closed_before as i64 {
                continue;
            }
            if t.column(c.k).is_none_or(|book| repair && !book.close) {
                put_recorded(t, c.k, c, step, grid, false);
            }
        }
        columns.len() as f64
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn tape_newest(id: u32) -> f64 {
    with_tape(id, -1.0, |t, _, _| t.newest as f64)
}

#[unsafe(no_mangle)]
pub extern "C" fn tape_oldest(id: u32) -> f64 {
    with_tape(id, -1.0, |t, _, _| t.oldest() as f64)
}

#[unsafe(no_mangle)]
pub extern "C" fn tape_step(id: u32) -> f64 {
    with_tape(id, 0.0, |t, _, _| t.step)
}

/// The 3 s columns from `k0`, `n` of them, as this browser keeps them: packed as the
/// server packs its own (crates/codec heat), into the reply buffer. Their length, 0 for none held.
#[unsafe(no_mangle)]
pub extern "C" fn tape_pack(id: u32, k0: f64, n: u32) -> u32 {
    with_tape(id, 0, |t, bytes, _| {
        let columns: Vec<tradoor_codec::heat::Column> = (k0 as i64..k0 as i64 + i64::from(n))
            .filter_map(|k| t.column(k).map(|book| tradoor_codec::heat::Column {
                k,
                base: i64::from(book.base),
                q: book.sizes.iter().map(|v| tradoor_codec::heat::quantize(f64::from(*v))).collect(),
                bid: tradoor_codec::heat::quantize(f64::from(book.bid)),
            }))
            .collect();
        if columns.is_empty() {
            return 0;
        }
        *bytes = tradoor_codec::heat::encode(&columns);
        bytes.len() as u32
    })
}

/// The reply buffer's start, where tape_pack left its bytes.
#[unsafe(no_mangle)]
pub extern "C" fn heat_bytes_at() -> *const u8 {
    S.with_borrow(|s| s.bytes.as_ptr())
}

/// 3 s columns this browser kept (as tape_pack packs them, in heat_bytes) into a tape of any
/// width, the book at each column's last sample; never into the newest column held, which the
/// live book owns, unless `over` (a tape's own laid over another's). Regridded to `target`
/// when set. The columns read, or -1.
#[unsafe(no_mangle)]
pub extern "C" fn tape_fine_in(id: u32, len: usize, step: f64, over: u32, target: f64) -> f64 {
    with_tape(id, -1.0, |t, bytes, _| {
        let Some(columns) = tradoor_codec::heat::decode(&bytes[..len.min(bytes.len())]) else { return -1.0 };
        let grid = if target > 0.0 { target } else { step };
        if t.step != 0.0 && t.step != grid {
            return -1.0;
        }
        let newest = t.newest;
        for c in &columns {
            let time = c.k as f64 * SAMPLE_MS;
            let k = t.column_of(time);
            if k >= t.live_from || (over == 0 && newest >= 0 && k >= newest) {
                continue;
            }
            put_recorded(t, k, c, step, grid, t.is_close(time));
        }
        columns.len() as f64
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn chart_new(tape: u32) -> u32 {
    S.with_borrow_mut(|s| place(&mut s.charts, ChartSlot { build: Chart::new(tape as usize), shown: None }))
}

#[unsafe(no_mangle)]
pub extern "C" fn chart_free(id: u32) {
    S.with_borrow_mut(|s| {
        if let Some(c) = s.charts.get_mut(id as usize) {
            *c = None;
        }
    });
}

fn with_chart<R>(id: u32, none: R, f: impl FnOnce(&mut Chart, &Tape, &mut Vec<f64>, &mut [u32], &mut Vec<f64>) -> R) -> R {
    S.with_borrow_mut(|s| {
        let State { tapes, charts, cells, scratch, out, .. } = s;
        let Some(slot) = charts.get_mut(id as usize).and_then(Option::as_mut) else { return none };
        let chart = &mut slot.build;
        let Some(tape) = tapes.get(chart.tape).and_then(Option::as_ref) else { return none };
        f(chart, tape, cells, scratch, out)
    })
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn chart_set(id: u32, tape: u32, min: f64, max: f64, gamma: f64, usd: u32, group: u32, sensitivity: u32, sides: u32) {
    S.with_borrow_mut(|s| {
        let State { charts, lut, .. } = s;
        let Some(slot) = charts.get_mut(id as usize).and_then(Option::as_mut) else { return };
        let c = &mut slot.build;
        if c.tape != tape as usize {
            c.tape = tape as usize;
            c.auto = (0.0, 0.0);
            c.rebuild();
            if let Some((shown, _)) = &mut slot.shown {
                // A former tape's slot can be reused while its picture is still shown.
                shown.tape = usize::MAX;
            }
        }
        c.colormap(lut);
        c.set(min, max, gamma, usd != 0, i64::from(group), sensitivity.min(2) as u8, Sides::of(sides));
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn chart_rebuild(id: u32) {
    S.with_borrow_mut(|s| {
        if let Some(slot) = s.charts.get_mut(id as usize).and_then(Option::as_mut) {
            slot.build.rebuild();
        }
    });
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn chart_view(id: u32, from: f64, room: f64, t0: f64, tn: f64, p0: f64, p500: f64, p1000: f64, w: f64, foot: f64, bar_ms: f64, extend: f64, dpr: f64) -> u32 {
    let view = View::new(from, room, t0, tn, p0, p500, p1000, w, foot, bar_ms, extend);
    S.with_borrow_mut(|s| {
        let State { charts, tapes, .. } = s;
        let Some(slot) = charts.get_mut(id as usize).and_then(Option::as_mut) else { return 0 };
        let Some(tape) = tapes.get(slot.build.tape).and_then(Option::as_ref) else { return 0 };
        slot.build.set_view(view, tape.step, dpr);
        if let Some((shown, _)) = &mut slot.shown {
            // Reproject the last complete picture without changing its cells.
            shown.view = view;
        }
        u32::from(view.is_some())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn chart_sync(id: u32) -> u32 {
    with_chart(id, 0, |c, t, cells, px, out| {
        let r = c.sync(t, cells, px);
        // A picture begun again is cleared, whether or not a closed column comes with it.
        out[1] = f64::from(u8::from(std::mem::take(&mut c.fresh)));
        match r {
            Some((x, n)) => {
                out[0] = x as f64;
                n as u32
            }
            None => 0,
        }
    })
}

/// Pair a completely painted image with its geometry, range and book.
#[unsafe(no_mangle)]
pub extern "C" fn chart_publish(id: u32) -> u32 {
    S.with_borrow_mut(|s| {
        let State { charts, tapes, .. } = s;
        let Some(slot) = charts.get_mut(id as usize).and_then(Option::as_mut) else { return 0 };
        let c = &slot.build;
        let Some(tape) = tapes.get(c.tape).and_then(Option::as_ref) else { return 0 };
        if !c.built || c.cursor <= c.end || c.drawn_to != tape.newest - 1 {
            return 0;
        }
        if let Some((shown, snapshot)) = &mut slot.shown {
            if shown.tape != c.tape || snapshot.revision != tape.revision {
                *snapshot = tape.clone();
            }
            *shown = c.clone();
        } else {
            slot.shown = Some((c.clone(), tape.clone()));
        }
        1
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn chart_read(id: u32, op: u32, a: f64, b: f64, n: u32) -> u32 {
    S.with_borrow_mut(|s| {
        let State { charts, scratch, out, .. } = s;
        let Some((c, tape)) = charts.get(id as usize).and_then(Option::as_ref).and_then(|slot| slot.shown.as_ref()) else { return 0 };
        match op {
            0 => u32::from(c.live_column(tape, scratch)),
            1 => {
                let (lo, hi) = c.range();
                out[..8].copy_from_slice(&[lo, hi, c.auto.0, c.auto.1, c.span.0, c.span.1, c.rows() as f64, tape.step]);
                1
            }
            2 => c.heat_ops(tape, out) as u32,
            3 => c.cell_ops(tape, a, b, out) as u32,
            4 => c.profile_ops(tape, out) as u32,
            5 => u32::from(c.hover(tape, a, b, n as usize, out)),
            6 => {
                let Some(v) = c.view else { return 0 };
                out[..3].copy_from_slice(&[v.y(a), v.y(b), v.w]);
                1
            }
            _ => 0,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BTC_BASE: i32 = 2_400 - MID as i32;

    #[test]
    fn interrupted_rebuild_keeps_the_published_grid_and_book_until_it_finishes() {
        let tape = tape_new(60_000.0);
        for k in 1..=140 {
            with_tape(tape, (), |t, _, _| t.put(k, 5.0, BTC_BASE, 10_000.0, 0.0, &column(MID as i32, 1.0)));
        }
        let id = chart_new(tape);
        chart_view(id, 0.0, 0.0, 7_200_000.0, 8_400_000.0, 10_050.0, 10_000.0, 9_950.0, 800.0, 1000.0, 60_000.0, 0.0, 2.0);
        while chart_sync(id) > 0 {}
        assert_eq!(chart_publish(id), 1);
        let published_rows = || {
            chart_read(id, 1, 0.0, 0.0, 0);
            S.with_borrow(|s| s.out[6])
        };
        assert_eq!(published_rows(), 1.0);
        assert_eq!(chart_read(id, 5, 400.0, 500.0, 3), 1);
        let before = S.with_borrow(|s| s.out[12]);

        chart_set(id, tape, 1.0, 2.0, 1.0, 0, 4, 1, 0);
        assert!(chart_sync(id) > 0);
        assert_eq!(chart_publish(id), 0);
        assert_eq!(published_rows(), 1.0);
        assert_eq!(chart_read(id, 5, 400.0, 500.0, 3), 1);
        assert_eq!(S.with_borrow(|s| s.out[12]), before);

        // A new generation interrupts the unfinished four-row picture as well.
        chart_set(id, tape, 1.0, 2.0, 1.0, 0, 8, 1, 0);
        assert!(chart_sync(id) > 0);
        assert_eq!(chart_publish(id), 0);
        assert_eq!(published_rows(), 1.0);
        while chart_sync(id) > 0 {}
        assert_eq!(chart_publish(id), 1);
        assert_eq!(published_rows(), 8.0);
        assert_eq!(chart_read(id, 5, 400.0, 500.0, 3), 1);
        assert_eq!(S.with_borrow(|s| s.out[7]), 40.0);
    }

    #[test]
    fn resume_fills_missing_closes_and_keeps_complete_and_live_browser_books() {
        let id = tape_new(60_000.0);
        with_tape(id, (), |t, _, _| {
            t.sample(75_000.0, 5.0, BTC_BASE, 10_000.0, 0.0, &column(0, 1.0));
            t.sample(237_500.0, 5.0, BTC_BASE, 10_000.0, 0.0, &column(0, 4.0));
            t.sample(250_000.0, 5.0, BTC_BASE, 10_000.0, 0.0, &column(0, 5.0));
        });
        let columns: Vec<_> = (1..=4).map(|k| tradoor_codec::heat::Column {
            k, base: i64::from(BTC_BASE), q: vec![tradoor_codec::heat::quantize(80.0); ROWS], bid: 0,
        }).collect();
        let bytes = tradoor_codec::heat::encode(&columns);
        S.with_borrow_mut(|s| s.bytes = bytes.clone());
        assert_eq!(tape_history_in(id, bytes.len(), 5.0, 0, 5.0, 4.0), 4.0);
        with_tape(id, (), |t, _, _| {
            let size = |k| t.at(k, i64::from(BTC_BASE));
            assert!((size(1) - 80.0).abs() < 3.0 && (size(2) - 80.0).abs() < 3.0);
            assert_eq!((size(3), size(4)), (40.0, 50.0));
        });
    }

    #[test]
    fn automatic_levels_exclude_old_candles_and_levels_above_the_pane() {
        let mut tape = Tape::new(60_000.0);
        for k in 1..=20 {
            let mut rows = [0.0; ROWS];
            rows[MID] = if k < 10 { 10_000.0 } else { 1.0 };
            rows[MID + 80] = 1000.0;
            tape.put(k, 5.0, BTC_BASE, 12_000.0, 0.0, &rows);
        }
        let mut chart = Chart::new(0);
        chart.set(0.0, 0.0, 1.0, false, 1, 1, Sides::Summed);
        let view = |top: f64, bottom: f64| View::new(
            10.0, 0.0, 660_000.0, 1_200_000.0, top, (top + bottom) / 2.0, bottom, 800.0, 1000.0, 60_000.0, 0.0,
        );
        chart.set_view(view(12_100.0, 11_900.0), tape.step, 2.0);
        let (mut levels, mut px) = (Vec::new(), vec![0; STRIP * HEIGHT]);
        while chart.sync(&tape, &mut levels, &mut px).is_some() {}
        assert_eq!(chart.range(), (1.0, 1.5));

        chart.set_view(view(12_500.0, 12_300.0), tape.step, 2.0);
        while chart.sync(&tape, &mut levels, &mut px).is_some() {}
        assert_eq!(chart.range(), (1000.0, 1500.0));
    }

    #[test]
    fn shifted_windows_sample_the_same_sparse_book() {
        let mut tape = Tape::new(60_000.0);
        let mut sample = [0.0; ROWS];
        sample[MID] = 100.0;
        for k in (100_000..=100_220).step_by(2) {
            tape.put(k, 5.0, 12_000 - MID as i32, 60_000.0, 0.0, &sample);
        }
        let mut cells = Vec::new();
        for first in [100_000, 100_001] {
            let mut chart = Chart::new(0);
            chart.set(0.0, 0.0, 1.0, false, 1, 1, Sides::Summed);
            chart.relevel(&tape, &mut cells, [first, first + 149, 11_980, 12_020]);
            assert_eq!(chart.range(), (100.0, 150.0));
        }
    }

    #[test]
    fn level_sampling_checks_unsampled_columns_before_declaring_the_pane_empty() {
        let mut tape = Tape::new(60_000.0);
        let mut sample = [0.0; ROWS];
        sample[MID + 80] = 1000.0;
        for k in 0..150 {
            sample[MID] = if k == 148 { 10.0 } else { 0.0 };
            tape.put(k, 5.0, 12_000 - MID as i32, 60_000.0, 0.0, &sample);
        }
        let mut chart = Chart::new(0);
        chart.set(0.0, 0.0, 1.0, false, 1, 1, Sides::Summed);
        let mut cells = Vec::new();
        chart.relevel(&tape, &mut cells, [0, 149, 11_980, 12_020]);
        assert_eq!(chart.range(), (10.0, 15.0));
        chart.relevel(&tape, &mut cells, [0, 149, 12_020, 12_040]);
        assert_eq!(chart.auto, (0.0, 0.0));
    }

    #[test]
    fn level_sampling_includes_whole_fold_cells_at_pane_edges() {
        let mut tape = Tape::new(60_000.0);
        tape.put(1, 5.0, 11_999, 60_000.0, 0.0, &[100.0, 2.0, 3.0, 5.0, 7.0, 200.0]);
        let mut chart = Chart::new(0);
        chart.set(0.0, 0.0, 1.0, false, 4, 1, Sides::Summed);
        let mut cells = Vec::new();

        chart.relevel(&tape, &mut cells, [1, 1, 12_001, 12_003]);
        assert_eq!(cells, [17.0]);
        assert_eq!(chart.range(), (17.0, 25.5));

        chart.relevel(&tape, &mut cells, [1, 1, 12_000, 12_004]);
        assert_eq!(cells, [17.0]);
        chart.relevel(&tape, &mut cells, [1, 1, 11_990, 11_996]);
        assert!(cells.is_empty());
    }

    #[test]
    fn level_sampling_folds_only_overlapping_rows_with_the_same_result() {
        // Wandering books with time gaps against panes inside, across and outside them.
        let mut tape = Tape::new(60_000.0);
        let mut seed = 7u64;
        let mut next = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            seed >> 33
        };
        for k in 1..=600 {
            if next() % 4 == 0 {
                continue;
            }
            let sizes: Vec<f32> = (0..ROWS).map(|_| if next() % 3 == 0 { (next() % 500) as f32 } else { 0.0 }).collect();
            let base = 10_000 + (next() % 3_000) as i32;
            tape.put(k, 5.0, base, f64::from(base + MID as i32) * 5.0, 0.0, &sizes);
        }
        let windows = [[1, 600, 9_000, 9_500], [1, 600, 14_100, 14_500], [1, 600, 10_997, 11_013], [40, 400, 11_437, 12_561], [1, 600, 12_400, 12_403], [1, 600, 5_000, 20_000]];
        for (group, fold, sides) in [(1, 1, Sides::Summed), (4, 1, Sides::Apart), (1, 8, Sides::Bids), (7, 16, Sides::Asks)] {
            let mut chart = Chart::new(0);
            chart.set(0.0, 0.0, 1.0, false, group, 1, sides);
            chart.fold = fold;
            let rows = chart.rows();
            for window in windows {
                let [first, last, low, high] = window;
                // The former loop: fold the whole column, then keep cells crossing the pane.
                let stride = ((last - first) / LEVEL_SPAN + 1).max(1);
                let (mut want, mut col, mut until) = (Vec::new(), Vec::new(), last);
                for k in (first..=last).rev().filter(|&k| tape.holds(k)) {
                    if k > until {
                        continue;
                    }
                    let before = want.len();
                    chart.cells(&tape, k, &mut col);
                    want.extend(col.iter().filter(|c| c.0 + rows > low && c.0 < high).map(|c| c.1));
                    if want.len() > before {
                        until = k - stride;
                    }
                }
                let mut cells = Vec::new();
                chart.relevel(&tape, &mut cells, window);
                // The quantiles sort the cells in place.
                want.sort_by(f64::total_cmp);
                assert_eq!(cells, want, "group {group}, fold {fold}, window {window:?}");
            }
        }
    }

    fn column(around: i32, size: f32) -> Vec<f32> {
        (0..ROWS).map(|r| if r as i32 == around { size * 10.0 } else { size }).collect()
    }

    /// The colormap 1 to 256, then bids' and asks' ramps from 1,000.
    fn lut() -> Vec<u32> {
        (0..LUT as u32).map(|i| i + 1).chain((0..LUT as u32 * 2).map(|i| 1_000 + i)).collect()
    }

    #[test]
    fn a_tape_keeps_three_hours_marks_gaps_and_follows_the_book() {
        let mut t = Tape::new(SAMPLE_MS);
        t.put(1000, 25.0, BTC_BASE, 60_000.0, 0.0, &column(MID as i32, 1.0));
        t.put(1003, 25.0, BTC_BASE, 60_000.0, 0.0, &column(MID as i32, 1.0));
        assert!(t.holds(1000) && !t.holds(1001) && !t.holds(1002) && t.holds(1003));
        assert_eq!(t.at(1003, i64::from(BTC_BASE) + MID as i64), 10.0);
        assert_eq!(t.oldest(), 1000);
        t.put(1000 + COLS, 25.0, BTC_BASE, 60_000.0, 0.0, &column(0, 1.0));
        assert!(!t.holds(1000) && t.holds(1003));
        // A column a minute wide is the book as it last stood: a wall eaten inside it is gone.
        let mut m = Tape::new(60_000.0);
        m.sample(60_000.0, 25.0, BTC_BASE, 60_000.0, 0.0, &column(MID as i32, 1.0));
        m.sample(90_000.0, 25.0, BTC_BASE, 60_000.0, 0.0, &column(0, 1.0));
        assert_eq!((m.newest, m.at(1, i64::from(BTC_BASE) + MID as i64), m.at(1, i64::from(BTC_BASE))), (1, 1.0, 10.0));
        // A sample at other rows starts it again.
        t.put(5000, 50.0, 1136, 60_000.0, 0.0, &column(0, 1.0));
        assert_eq!((t.oldest(), t.newest, t.step), (5000, 5000, 50.0));
    }

    #[test]
    fn a_minute_column_keeps_the_last_book_until_the_next_candle_opens() {
        let mut tape = Tape::new(60_000.0);
        for sample in 0..20 {
            tape.sample(60_000.0 + f64::from(sample) * SAMPLE_MS, 5.0, BTC_BASE, 60_000.0, 0.0, &column(0, f32::from(sample as u8)));
        }
        assert_eq!((tape.oldest(), tape.newest, tape.at(1, i64::from(BTC_BASE))), (1, 1, 190.0));
        tape.sample(120_000.0, 5.0, BTC_BASE, 60_000.0, 0.0, &column(0, 2.0));
        assert_eq!((tape.newest, tape.at(1, i64::from(BTC_BASE)), tape.at(2, i64::from(BTC_BASE))), (2, 190.0, 20.0));
    }

    #[test]
    fn shades_and_levels() {
        assert_eq!(shade(0.5, 1.0, 100.0, 1.0), -1);
        assert_eq!(shade(1.0, 1.0, 100.0, 1.0), 0);
        assert_eq!(shade(100.0, 1.0, 100.0, 1.0), 255);
        assert_eq!(shade(500.0, 1.0, 100.0, 1.0), 255);
        assert_eq!(shade(50.5, 1.0, 100.0, 1.0), 128);
        assert!(shade(50.5, 1.0, 100.0, 0.5) > 128, "a gamma under one lifts the middle");
        assert_eq!(shade(5.0, 0.0, 0.0, 1.0), -1);
        let mut cells: Vec<f64> = (1..=500).map(|i| f64::from(i * 2 - 1)).collect();
        assert_eq!(levels(&mut cells, 1), (301.0, 995.0));
        assert_eq!(levels(&mut cells, 0).0, 151.0);
        assert_eq!(levels(&mut cells, 2).0, 551.0);
        assert_eq!(levels(&mut [], 1), (0.0, 0.0));
    }

    #[test]
    fn a_view_meets_the_chart_where_the_engine_says() {
        // Bars of a minute, a hundred of them, eight pixels each, the newest at logical 99.
        let v = View::new(0.0, 0.0, 0.0, 99.0 * 60_000.0, 100.0, 75.0, 50.0, 796.0, 400.0, 60_000.0, 0.0).unwrap();
        assert!((v.x(99.0 * 60_000.0 + 30_000.0) - 99.0 * v.px).abs() < 1e-6);
        assert!((v.time(v.x(1234.0)) - 1234.0).abs() < 1e-6);
        assert!((v.y(75.0) - 500.0).abs() < 1e-9 && (v.price(250.0) - 87.5).abs() < 1e-9);
        let log = View::new(0.0, 0.0, 0.0, 1.0, 100.0, 70.710678, 50.0, 100.0, 400.0, 60_000.0, 0.0).unwrap();
        assert!(log.log && (log.price(log.y(66.0)) - 66.0).abs() < 1e-9);
        assert!(View::new(f64::NAN, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 1.0, 1.0, 1.0, 0.0).is_none());
    }

    #[test]
    fn a_chart_colours_closed_columns_draws_the_live_one_and_carries_it_on() {
        let mut t = Tape::new(SAMPLE_MS);
        for k in 0..30 {
            t.put(10_000 + k, 25.0, BTC_BASE, 60_000.0, 0.0, &column(MID as i32, 1.0));
        }
        let mut c = Chart::new(0);
        c.colormap(&lut());
        c.set(0.0, 0.0, 1.0, false, 1, 1, Sides::Summed);
        let (mut cells, mut px) = (Vec::new(), vec![0; STRIP * HEIGHT]);
        let mut columns = 0;
        let mut last = (0, 0);
        while let Some((x, n)) = c.sync(&t, &mut cells, &mut px) {
            assert!(n > 0 && n <= STRIP && x + n <= COLUMNS);
            columns += n;
            last = (x, n);
        }
        assert_eq!(columns, 29, "every column but the live one");
        assert!(c.fresh && c.range().0 > 0.0);
        // The wall at MID is the top of the colormap, in the last run's last column.
        let wall = (c.g_top - 2400) as usize;
        assert_eq!(px[wall * last.1 + last.1 - 1], 256);
        // A new column closes the one before: one run of one.
        t.put(10_030, 25.0, BTC_BASE, 60_000.0, 0.0, &column(MID as i32, 1.0));
        assert_eq!(c.sync(&t, &mut cells, &mut px), Some((slot(10_029), 1)));
        assert!(c.sync(&t, &mut cells, &mut px).is_none());
        assert!(c.live_column(&t, &mut px));
        // On screen, carried to the right edge.
        let tn = 10_030.0 * SAMPLE_MS;
        c.set_view(View::new(0.0, 5.0, 10_000.0 * SAMPLE_MS, tn, 2410.0 * 25.0, 2400.0 * 25.0, 2390.0 * 25.0, 355.0, 1000.0, SAMPLE_MS, -1.0), t.step, 1.0);
        let mut out = vec![0.0; OUT];
        let n = c.heat_ops(&t, &mut out);
        let live = &out[(n - 1) * 8..n * 8];
        assert_eq!(live[0], -1.0);
        assert!((live[4] + live[6] - 355.0).abs() < 1e-6, "to the right edge");
        // The book now: asks above the price, bids below, the summed depth growing away from it.
        let n = c.profile_ops(&t, &mut out);
        let cells: Vec<&[f64]> = out[..n * 7].chunks(7).collect();
        assert!(cells.iter().any(|b| b[4] == 1.0) && cells.iter().any(|b| b[4] == 0.0));
        let wall = cells.iter().max_by(|a, b| a[2].total_cmp(&b[2])).unwrap();
        // On a chart 355 wide: bars to a seventh of it, the depth to a fifth.
        assert_eq!((wall[2], wall[4]), (355.0 * 0.14, 1.0), "the wall at $60,000 is the longest ask");
        assert!(cells.iter().all(|b| b[5] >= 355.0 * 0.8 - 1e-9 && b[5] <= 355.0));
        // Cells big enough to write in; narrower columns taken a few together, each the last's book.
        let one = c.cell_ops(&t, 5.0, 20.0, &mut out);
        assert!(one > 0);
        let together = c.cell_ops(&t, 30.0, 20.0, &mut out);
        assert!(together > 0 && together < one, "{together} of {one}");
        assert!(out[2] >= 30.0, "a group as wide as a figure: {}", out[2]);
        assert_eq!(c.cell_ops(&t, 5_000.0, 20.0, &mut out), 0, "too many columns to a figure: none");
        assert_eq!(c.cell_ops(&t, 5.0, 5_000.0, &mut out), 0, "rows too short: none");
        let v = c.view.unwrap();
        assert!(c.hover(&t, v.x(10_015.5 * SAMPLE_MS), v.y((f64::from(BTC_BASE) + MID as f64 + 0.5) * 25.0), 5, &mut out));
        // 5 times, span, 5 prices, step, 25 sizes, 25 colours, mid: the middle cell is the wall.
        assert_eq!(out[12 + 12], 10.0);
        assert_eq!(out[12 + 25 + 12], 255.0);
        assert_eq!(out[11], 25.0);
    }

    #[test]
    fn an_automatic_bound_adapts_to_the_manual_one() {
        let mut c = Chart::new(0);
        c.set(0.0, 60.0, 1.0, false, 1, 1, Sides::Summed);
        c.auto = (80.0, 120.0);
        assert_eq!(c.range(), (40.0, 60.0));
        c.set(59.999, 60.0, 1.0, false, 1, 1, Sides::Summed);
        assert_eq!(c.range(), (59.999, 60.0));
        c.set(200.0, 0.0, 1.0, false, 1, 1, Sides::Summed);
        assert_eq!(c.range(), (200.0, 300.0));
    }

    #[test]
    fn the_live_profile_marks_bars_below_the_intensity_threshold() {
        let mut t = Tape::new(SAMPLE_MS);
        let mut sizes = [0.0; ROWS];
        sizes[127] = 2.0;
        sizes[128] = 8.0;
        t.put(10_000, 25.0, 2272, 60_000.0, 0.0, &sizes);
        let mut c = Chart::new(0);
        c.set(4.0, 6.0, 1.0, false, 1, 1, Sides::Summed);
        let tn = 10_000.0 * SAMPLE_MS;
        c.set_view(View::new(0.0, 5.0, tn - SAMPLE_MS, tn, 60_250.0, 60_000.0, 59_750.0, 355.0, 1000.0, SAMPLE_MS, 0.0), t.step, 1.0);
        let mut out = [0.0; 14];
        assert_eq!(c.profile_ops(&t, &mut out), 2);
        assert_eq!((out[6], out[13]), (-1.0, 255.0));
    }

    #[test]
    fn an_inverted_view_draws_the_same_cells_and_book_mirrored() {
        let mut t = Tape::new(SAMPLE_MS);
        for k in 0..30 {
            t.put(10_000 + k, 25.0, BTC_BASE, 60_000.0, 0.0, &column(MID as i32, 1.0));
        }
        let mut c = Chart::new(0);
        c.colormap(&lut());
        c.set(0.0, 0.0, 1.0, false, 1, 1, Sides::Summed);
        let (mut cells, mut px) = (Vec::new(), vec![0; STRIP * HEIGHT]);
        while c.sync(&t, &mut cells, &mut px).is_some() {}
        let tn = 10_029.0 * SAMPLE_MS;
        let (top, mid, foot) = (2410.0 * 25.0, 2400.0 * 25.0, 2390.0 * 25.0);
        let mut out = vec![0.0; OUT];
        let mut ops = |c: &mut Chart, p0: f64, p1000: f64| {
            c.set_view(View::new(0.0, 5.0, 10_000.0 * SAMPLE_MS, tn, p0, mid, p1000, 355.0, 1000.0, SAMPLE_MS, 0.0), t.step, 1.0);
            let n = c.profile_ops(&t, &mut out);
            let book: Vec<Vec<f64>> = out[..n * 7].chunks(7).map(<[f64]>::to_vec).collect();
            let n = c.cell_ops(&t, 5.0, 20.0, &mut out);
            let figures: Vec<Vec<f64>> = out[..n * 6].chunks(6).map(<[f64]>::to_vec).collect();
            (book, figures)
        };
        let (book, figures) = ops(&mut c, top, foot);
        let (book_inv, figures_inv) = ops(&mut c, foot, top);
        assert!(!book.is_empty() && !figures.is_empty());
        assert_eq!((book.len(), figures.len()), (book_inv.len(), figures_inv.len()), "nothing lost upside down");
        assert!(book_inv.iter().all(|b| b[3] >= 1.0) && figures_inv.iter().all(|f| f[3] > 0.0));
        // The wall at $60,000 lies as far from the foot as it lay from the top, give or take the pixel kept between bars.
        let wall = |b: &[Vec<f64>]| b.iter().max_by(|a, b| a[2].total_cmp(&b[2])).unwrap().clone();
        let (up, down) = (wall(&book), wall(&book_inv));
        assert!((up[1] - (1000.0 - down[1] - down[3])).abs() <= 1.0 + 1e-9, "{} against {}", up[1], down[1]);
    }

    #[test]
    fn sd_sums_rows_into_cells() {
        let mut t = Tape::new(SAMPLE_MS);
        t.put(1, 25.0, 0, 3_200.0, 0.0, &column(129, 1.0));
        let mut c = Chart::new(0);
        c.set(0.0, 0.0, 1.0, false, 4, 1, Sides::Summed);
        let mut col = Vec::new();
        c.cells(&t, 1, &mut col);
        assert_eq!(col.len(), ROWS / 4);
        assert_eq!((col[32].0, col[32].1), (128, 13.0));
        assert_eq!(c.cell_at(&t, 1, 130).0, 13.0);
    }

    #[test]
    fn row_folding_uses_device_pixels_and_hysteresis() {
        let view = |px| View::new(0.0, 1.0, 0.0, 60_000.0, 65_000.0, 65_000.0 - 5_000.0 / px, 65_000.0 - 10_000.0 / px, 800.0, 700.0, 60_000.0, 0.0);
        let mut c = Chart::new(0);
        for (row_px, rows) in [(0.9, 4), (3.5, 1), (1.7, 1), (1.5, 2), (2.45, 2), (2.55, 1)] {
            c.set_view(view(row_px), 5.0, 2.0);
            assert_eq!(c.rows(), rows, "at {row_px} device px per row");
        }
        c.set(0.0, 0.0, 1.0, false, 4, 1, Sides::Summed);
        c.set_view(view(0.9), 5.0, 2.0);
        assert_eq!(c.rows(), 4);
        c.set_view(view(0.3), 5.0, 2.0);
        assert_eq!(c.rows(), 8);
    }

    #[test]
    fn a_folded_wall_uses_the_same_price_and_sum_in_the_picture_labels_and_lens() {
        let mut t = Tape::new(60_000.0);
        let mut sizes = [0.0; ROWS];
        sizes[MID + 1] = 10.0;
        sizes[MID + 2] = 2.0;
        for k in 0..2 {
            t.put(k, 5.0, 12_000 - MID as i32, 60_000.0, 0.0, &sizes);
        }
        let mut c = Chart::new(0);
        c.colormap(&lut());
        c.set(1.0, 12.0, 1.0, false, 1, 1, Sides::Summed);
        let wide = View::new(0.0, 1.0, 0.0, 60_000.0, 66_000.0, 60_000.0, 54_000.0, 800.0, 1000.0, 60_000.0, 0.0);
        let v = wide.unwrap();
        c.set_view(wide, t.step, 2.0);
        assert_eq!(c.rows(), 4);
        let (mut cells, mut px) = (Vec::new(), vec![0; STRIP * HEIGHT]);
        assert_eq!(c.sync(&t, &mut cells, &mut px), Some((0, 1)));
        let y = (c.g_top - 12_000) as usize;
        assert_eq!(&px[y - 3..=y], &[256; 4]);
        assert_eq!((px[y - 4], px[y + 1]), (0, 0));
        assert_eq!(c.auto.0, 12.0);
        let mut out = vec![0.0; OUT];
        assert!(c.cell_ops(&t, 1.0, 1.0, &mut out) > 0);
        assert!((out[1] - v.y(60_020.0)).abs() < 1e-8);
        assert_eq!(out[4], 12.0);
        assert!(c.hover(&t, v.x(30_000.0), v.y(60_005.0), 3, &mut out));
        assert_eq!((out[5], out[7], out[12]), (60_000.0, 20.0, 12.0));

        c.set_view(wide, t.step, 16.0);
        assert_eq!(c.rows(), 1);
        assert_eq!(c.sync(&t, &mut cells, &mut px), Some((0, 1)));
        assert_eq!(c.auto.0, 2.0);
    }

    #[test]
    fn log_folding_uses_the_middle_of_the_pane_in_both_directions() {
        for (top, bottom) in [(1_000.0f64, 1.0f64), (1.0, 1_000.0)] {
            let v = View::new(0.0, 1.0, 0.0, 60_000.0, top, (top * bottom).sqrt(), bottom, 800.0, 1000.0, 60_000.0, 0.0);
            let mut c = Chart::new(0);
            c.set_view(v, 0.1, 2.0);
            assert_eq!(c.rows(), 4);
        }
    }

    #[test]
    fn a_thin_wall_is_one_five_dollar_row_or_one_twenty_dollar_cell() {
        let mut t = Tape::new(SAMPLE_MS);
        let mut sizes = vec![0.0; ROWS];
        sizes[MID + 1] = 10.0;
        t.put(1, 5.0, 12_000 - MID as i32, 60_000.0, 0.0, &sizes);
        let mut c = Chart::new(0);
        let mut col = Vec::new();
        c.set(0.0, 0.0, 1.0, false, 1, 1, Sides::Summed);
        c.cells(&t, 1, &mut col);
        assert_eq!(col.len(), 1);
        assert_eq!((col[0].0, col[0].1), (12_001, 10.0));
        assert_eq!(c.cell_at(&t, 1, 12_002).0, 0.0);
        c.set(0.0, 0.0, 1.0, false, 4, 1, Sides::Summed);
        c.cells(&t, 1, &mut col);
        assert_eq!(col.len(), 1);
        assert_eq!((col[0].0, col[0].1), (12_000, 10.0));
        assert_eq!(c.cell_at(&t, 1, 12_003).0, 10.0);
        assert_eq!(c.cell_at(&t, 1, 12_004).0, 0.0);
    }

    #[test]
    fn dense_cell_values_extend_to_the_right_edge() {
        let mut t = Tape::new(SAMPLE_MS);
        for k in 100..132 {
            t.put(k, 5.0, 12_000 - MID as i32, 60_000.0, 0.0, &vec![1.0; ROWS]);
        }
        let mut c = Chart::new(0);
        c.set(0.0, 0.0, 1.0, false, 1, 1, Sides::Summed);
        let (mut cells, mut px) = (Vec::new(), vec![0; STRIP * HEIGHT]);
        while c.sync(&t, &mut cells, &mut px).is_some() {}
        c.set_view(View::new(0.0, 1.0, 100.0 * SAMPLE_MS, 131.0 * SAMPLE_MS, 60_150.0, 59_935.71428571428, 59_721.42857142857, 1_020.0, 700.0, SAMPLE_MS, 0.0), t.step, 1.0);
        let mut out = vec![0.0; OUT];
        let n = c.cell_ops(&t, 30.0, 11.0, &mut out);
        assert!(n > 1_500, "{n}");
        assert!(out[(n - 1) * 6] > 950.0, "last label near the right edge");
    }

    #[test]
    fn sides_apart_or_alone() {
        let mut t = Tape::new(SAMPLE_MS);
        // A wall of 10 in the price's row, 4 of it bids; 1 in every other row.
        t.put(1, 25.0, BTC_BASE, 60_000.0, 4.0, &column(MID as i32, 1.0));
        let mut c = Chart::new(0);
        c.colormap(&lut());
        let mut col = Vec::new();
        let at = |col: &[(i64, f64, f64)], g: i64| col.iter().find(|c| c.0 == g).map(|c| (c.1, c.2));
        c.set(0.0, 0.0, 1.0, false, 1, 1, Sides::Bids);
        c.cells(&t, 1, &mut col);
        assert_eq!(at(&col, i64::from(BTC_BASE) + MID as i64), Some((4.0, 2.0)), "the price's row: its bids alone");
        assert_eq!(at(&col, i64::from(BTC_BASE) + MID as i64 + 1), None, "over the price: no bids");
        assert_eq!(at(&col, i64::from(BTC_BASE) + MID as i64 - 1), Some((1.0, -1.0)));
        c.set(0.0, 0.0, 1.0, false, 1, 1, Sides::Asks);
        c.cells(&t, 1, &mut col);
        assert_eq!((at(&col, i64::from(BTC_BASE) + MID as i64).unwrap().0, at(&col, i64::from(BTC_BASE) + MID as i64 - 1)), (6.0, None));
        // Apart: each row in its side's ramp, the price's row in the asks', the more of it.
        c.set(0.0, 0.0, 1.0, false, 1, 1, Sides::Apart);
        assert_eq!((c.colour(3, -1.0), c.colour(3, 2.0)), (1_000 + 3, 1_000 + LUT as u32 + 3));
        c.set(0.0, 0.0, 1.0, false, 1, 1, Sides::Summed);
        assert_eq!(c.colour(3, 2.0), 4, "summed: the colormap");
        assert_eq!(t.sides_at(1, i64::from(BTC_BASE) + MID as i64), (4.0, 6.0));
    }

    #[test]
    fn the_servers_columns_go_in_behind_what_was_recorded() {
        use tradoor_codec::heat::{encode, quantize, Column};
        let t = tape_new(60_000.0);
        S.with_borrow_mut(|s| s.input.copy_from_slice(&column(0, 9.0)));
        tape_put(t, 11.0 * 60_000.0, 25.0, BTC_BASE, 60_000.0, 0.0);
        let bytes = encode(&[Column { k: 10, base: i64::from(BTC_BASE), q: vec![quantize(3.0); ROWS], bid: 0 }, Column { k: 11, base: i64::from(BTC_BASE), q: vec![quantize(3.0); ROWS], bid: 0 }]);
        let p = heat_bytes(bytes.len());
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len()) };
        assert_eq!(tape_history_in(t, bytes.len(), 25.0, 0, 0.0, 0.0), 2.0);
        with_tape(t, (), |t, _, _| {
            assert!((t.at(10, 2300) - 3.0).abs() < 0.1, "the server's minute");
            assert_eq!(t.at(11, 2300), 9.0, "this page's own minute stays");
        });
        assert_eq!(tape_history_in(t, 3, 25.0, 0, 0.0, 0.0), -1.0);
    }

    #[test]
    fn older_browser_and_server_records_fit_the_active_price_grid() {
        use tradoor_codec::heat::{encode, quantize, size_of, Column};
        let standard = tape_new(60_000.0);
        let bid = quantize(2.0);
        let size = quantize(8.0);
        let mut around_price = vec![0; ROWS];
        around_price[MID] = size;
        around_price[MID + 1] = size;
        let browser = encode(&[Column { k: 200, base: 3000 - MID as i64, q: around_price.clone(), bid }]);
        let p = heat_bytes(browser.len());
        unsafe { std::ptr::copy_nonoverlapping(browser.as_ptr(), p, browser.len()) };
        assert_eq!(tape_fine_in(standard, browser.len(), 20.0, 0, 25.0), 1.0);

        let server = encode(&[Column { k: 9, base: 2400 - MID as i64, q: around_price, bid }]);
        let p = heat_bytes(server.len());
        unsafe { std::ptr::copy_nonoverlapping(server.as_ptr(), p, server.len()) };
        assert_eq!(tape_history_in(standard, server.len(), 25.0, 0, 25.0, 0.0), 1.0);
        with_tape(standard, (), |t, _, _| {
            assert_eq!(t.step, 25.0);
            assert!(t.holds(9) && t.holds(10));
        });

        let wide = tape_new(60_000.0);
        assert_eq!(tape_history_in(wide, server.len(), 25.0, 0, 100.0, 0.0), 1.0);
        with_tape(wide, (), |t, _, _| {
            let (bids, asks) = t.sides_at(9, 600);
            assert_eq!(t.step, 100.0);
            assert!((f64::from(bids) - size_of(bid)).abs() < 0.01);
            assert!((f64::from(bids + asks) - 2.0 * size_of(size)).abs() < 0.01);
        });
    }

    #[test]
    fn what_this_browser_keeps_goes_out_packed_and_comes_back() {
        let a = tape_new(SAMPLE_MS);
        let b = tape_new(SAMPLE_MS);
        S.with_borrow_mut(|s| s.input.copy_from_slice(&column(10, 2.0)));
        tape_put(a, 40.0 * SAMPLE_MS, 25.0, 100, 1.0, 0.5);
        tape_put(a, 43.0 * SAMPLE_MS, 25.0, 100, 1.0, 0.5);
        let len = tape_pack(a, 40.0, 1_200) as usize;
        assert!(len > 0 && len < 4 * ROWS, "two columns, the second a handful of bytes: {len}");
        let packed = S.with_borrow(|s| s.bytes.clone());
        assert_eq!(tape_fine_in(b, len, 25.0, 0, 0.0), 2.0);
        assert_eq!((tape_newest(b), tape_oldest(b), tape_step(b)), (43.0, 40.0, 25.0));
        with_tape(b, (), |t, _, _| assert!(t.holds(40) && !t.holds(41) && (t.at(43, 110) - 20.0).abs() < 0.5));
        assert_eq!(tape_pack(a, 1_000.0, 20), 0, "none held: nothing");
        tape_free(a);
        assert_eq!(tape_new(SAMPLE_MS), a);
        // Into a tape of minutes: the columns are one, the book at the last of them.
        let m = tape_new(60_000.0);
        let at = heat_bytes(packed.len());
        unsafe { std::ptr::copy_nonoverlapping(packed.as_ptr(), at, packed.len()) };
        assert_eq!(tape_fine_in(m, packed.len(), 25.0, 0, 0.0), 2.0);
        assert_eq!(tape_newest(m), 2.0);
        with_tape(m, (), |t, _, _| assert!((t.at(2, 110) - 20.0).abs() < 0.5));
        assert_eq!(tape_fine_in(m, packed.len(), 50.0, 0, 0.0), -1.0, "another row height: passed over");
        S.with_borrow_mut(|s| s.input.copy_from_slice(&column(10, 4.0)));
        tape_put(m, 43.0 * SAMPLE_MS, 25.0, 100, 1.0, 0.5);
        assert_eq!(tape_fine_in(m, packed.len(), 25.0, 1, 0.0), 2.0);
        with_tape(m, (), |t, _, _| assert_eq!(t.at(2, 110), 40.0, "restored aggregation leaves the live column alone"));
    }
}
