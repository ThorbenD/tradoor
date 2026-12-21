//! The order book heatmap's columns as they are stored and sent: what rested in
//! the book at each price, sampled every few seconds (bins/server/src/heatmap.rs
//! records them; crates/heatmap-wasm reads them in the browser).
//!
//! A column is `ROWS` rows of a price step from row `base` up (rows are
//! `floor(price / step)`), each a size in coins. Sizes are kept on a log scale,
//! sixteen steps a doubling — within 2.2% of what rested, finer than any colour
//! of the heatmap shows — and a column is written as its change from the one
//! before at the same price: a book mostly stands still from one sample to the
//! next, so most rows change by nothing, and a run of rows that did not is one
//! number.
//!
//! Bids and asks are summed into the rows: the book never crosses, so a row
//! under the price holds bids alone and one over it asks alone. Only the row the
//! price is in (`MID`: `base` is always that row less `ROWS / 2`) may hold both,
//! and how much of it is bids is kept beside the rows, so the two sides can be
//! told apart in every column.
//!
//! ```text
//! 0, GRID                            varints: the 1024-row format with the middle row's bids
//! count                              varint
//! a column each:
//!   gap                              varint: columns skipped since the one before (the first: its index k)
//!   base                             signed varint: change from the one before's
//!   rows                             runs: unchanged rows (varint), then one change (signed varint),
//!                                    until ROWS rows are told; a run that ends the column needs no change
//!   bid                              signed varint: the middle row's bids, change from the one before's
//! ```
//!
//! The previous 256-row BTC grid (25 USD) measured some 110 bytes a column,
//! 64 deflated. Storage on the finer grid depends on the number of changed levels.

use crate::varint::{self, Reader};

/// Rows a column holds.
pub const ROWS: usize = 1_024;
/// The row the price was in when the column was taken: under it bids, over it asks.
pub const MID: usize = ROWS / 2;
const LEGACY_ROWS: usize = 256;
const LEGACY_SIDED: u64 = 1;
const GRID: u64 = 2;
/// Log steps a doubling of size.
const PER_DOUBLING: f64 = 16.0;
/// The smallest size told apart from none: a hundredth of a coin.
const UNIT: f64 = 100.0;

/// A size in coins as it is kept: 0 for none.
pub fn quantize(size: f64) -> u32 {
    if !(size > 0.0) {
        return 0;
    }
    ((1.0 + size * UNIT).log2() * PER_DOUBLING).round().clamp(1.0, f64::from(u32::MAX)) as u32
}

/// A kept size back in coins.
pub fn size_of(q: u32) -> f64 {
    if q == 0 { 0.0 } else { ((f64::from(q) / PER_DOUBLING).exp2() - 1.0) / UNIT }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    /// Its place in time: `floor(time / ms)` at the columns' own `ms`.
    pub k: i64,
    pub base: i64,
    /// `ROWS` kept sizes, the lowest row first.
    pub q: Vec<u32>,
    /// How much of row `MID` is bids, kept as a size is: the rest of it is asks.
    pub bid: u32,
}

impl Column {
    /// Row `r`'s bids and asks, in coins.
    pub fn sides(&self, r: usize) -> (f64, f64) {
        let size = size_of(self.q.get(r).copied().unwrap_or(0));
        match r.cmp(&(self.q.len() / 2)) {
            std::cmp::Ordering::Less => (size, 0.0),
            std::cmp::Ordering::Greater => (0.0, size),
            std::cmp::Ordering::Equal => {
                let bid = size_of(self.bid).min(size);
                (bid, size - bid)
            }
        }
    }
}

/// The columns, oldest first, as bytes.
pub fn encode(columns: &[Column]) -> Vec<u8> {
    let mut out = Vec::with_capacity(columns.len() * 128);
    if columns.is_empty() {
        varint::put_u(&mut out, 0);
        return out;
    }
    varint::put_u(&mut out, 0);
    varint::put_u(&mut out, GRID);
    varint::put_u(&mut out, columns.len() as u64);
    let mut before: Option<&Column> = None;
    for c in columns {
        let (gap, base_was) = match before {
            Some(b) => ((c.k - b.k - 1).max(0) as u64, b.base),
            None => (c.k.max(0) as u64, 0),
        };
        varint::put_u(&mut out, gap);
        varint::put_i(&mut out, c.base - base_was);
        let mut run = 0u64;
        for r in 0..ROWS {
            let was = before.map_or(0, |b| row_at(b, c.base + r as i64));
            let change = i64::from(c.q.get(r).copied().unwrap_or(0)) - i64::from(was);
            if change == 0 {
                run += 1;
            } else {
                varint::put_u(&mut out, run);
                varint::put_i(&mut out, change);
                run = 0;
            }
        }
        if run > 0 {
            varint::put_u(&mut out, run);
        }
        varint::put_i(&mut out, i64::from(c.bid) - i64::from(before.map_or(0, |b| b.bid)));
        before = Some(c);
    }
    out
}

/// What `encode` wrote, or none where the bytes are not a whole set of columns.
pub fn decode(bytes: &[u8]) -> Option<Vec<Column>> {
    decode_rows(bytes, ROWS, GRID)
}

/// Read a stored 256-row block before moving it to the current grid.
pub fn decode_legacy(bytes: &[u8]) -> Option<Vec<Column>> {
    decode_rows(bytes, LEGACY_ROWS, LEGACY_SIDED)
}

fn decode_rows(bytes: &[u8], rows: usize, format: u64) -> Option<Vec<Column>> {
    let mut r = Reader::new(bytes);
    let mut count = r.u()? as usize;
    // Written before the middle row's bids were kept: a count alone, that row taken as half each.
    let sided = count == 0 && !r.is_empty();
    if sided {
        if r.u()? != format {
            return None;
        }
        count = r.u()? as usize;
    } else if count != 0 && format != LEGACY_SIDED {
        return None;
    }
    let mut out: Vec<Column> = Vec::with_capacity(count.min(1 << 16));
    for _ in 0..count {
        let gap = r.u()? as i64;
        let (k, base) = match out.last() {
            Some(b) => (b.k + 1 + gap, b.base + r.i()?),
            None => (gap, r.i()?),
        };
        let mut q = vec![0u32; rows];
        let before = out.last();
        let mut row = 0usize;
        while row < rows {
            let run = r.u()? as usize;
            for (i, slot) in q.iter_mut().enumerate().skip(row).take(run.min(rows - row)) {
                *slot = before.map_or(0, |b| row_at(b, base + i as i64));
            }
            row = row.saturating_add(run);
            if row >= rows {
                break;
            }
            let was = before.map_or(0, |b| row_at(b, base + row as i64));
            q[row] = u32::try_from(i64::from(was) + r.i()?).ok()?;
            row += 1;
        }
        // Half the row: a doubling is PER_DOUBLING steps down.
        let bid = if sided { (i64::from(before.map_or(0, |b| b.bid)) + r.i()?) as u32 } else { q[rows / 2].saturating_sub(PER_DOUBLING as u32) };
        out.push(Column { k, base, q, bid });
    }
    r.is_empty().then_some(out)
}

/// A column's kept size at global row `g`, 0 outside it.
fn row_at(c: &Column, g: i64) -> u32 {
    let r = g - c.base;
    c.q.get(r as usize).copied().unwrap_or(0)
}

/// Spread each coarse row over the fine rows at the same prices. In the mixed
/// row, place bids below asks, meeting where the bid share ends. The old block
/// has no midprice within that row. An empty mixed row is centred geometrically.
pub fn regrid(column: &Column, from_step: f64, to_step: f64) -> Option<Column> {
    let ratio = from_step / to_step;
    let rounded = ratio.round();
    if !(from_step > 0.0 && to_step > 0.0 && (1.0..=ROWS as f64).contains(&rounded))
        || (ratio - rounded).abs() > 1e-9
    {
        return None;
    }
    let ratio = rounded as i64;
    let old_mid = column.q.len() / 2;
    let (bids, asks) = column.sides(old_mid);
    let per_row = (bids + asks) / ratio as f64;
    let bid_row = if per_row > 0.0 { bids / per_row } else { ratio as f64 / 2.0 };
    let mid_offset = (bid_row.floor() as i64).min(ratio - 1);
    let first = column.base.checked_mul(ratio)?;
    let base = first.checked_add(old_mid as i64 * ratio + mid_offset - MID as i64)?;
    let end = base.checked_add(ROWS as i64)?;
    let mut q = vec![0; ROWS];
    let mut bid = 0;
    let min_size = size_of(1);
    for (r, &size) in column.q.iter().enumerate().filter(|&(_, &size)| size > 0) {
        let start = first.checked_add(r as i64 * ratio)?;
        let stop = start.checked_add(ratio)?;
        let share = size_of(size) / ratio as f64;
        // Carry rounding error across subrows, especially when shares are
        // smaller than the codec's smallest positive size.
        let mut error = 0.0;
        let mut bid_error = 0.0;
        for g in start.max(base)..stop.min(end) {
            let i = (g - base) as usize;
            let bid_share = if r == old_mid {
                (bids - (g - start) as f64 * share).clamp(0.0, share)
            } else {
                0.0
            };
            let ask_wanted = share - bid_share + error;
            let bid_wanted = bid_share + bid_error;
            let ask_part = if bid_share < share && ask_wanted >= min_size / 2.0 { quantize(ask_wanted) } else { 0 };
            let bid_part = if bid_share > 0.0 && bid_wanted >= min_size / 2.0 { quantize(bid_wanted) } else { 0 };
            error = ask_wanted - size_of(ask_part);
            bid_error = bid_wanted - size_of(bid_part);
            q[i] = if ask_part == 0 { bid_part } else if bid_part == 0 { ask_part } else {
                quantize(size_of(ask_part) + size_of(bid_part))
            };
            if i == MID {
                bid = bid_part.min(q[i]);
            }
        }
    }
    Some(Column { k: column.k, base, q, bid })
}

/// Columns folded into wider ones `by` of them across, each the book as it
/// stood at the last of them — a snapshot just before the wider column closes,
/// so liquidity filled or pulled inside it is gone from it, as it was from the book.
pub fn fold(columns: &[Column], by: i64) -> Vec<Column> {
    let mut out: Vec<Column> = Vec::new();
    for c in columns {
        let k = c.k.div_euclid(by.max(1));
        match out.last_mut() {
            Some(o) if o.k == k => (o.base, o.q, o.bid) = (c.base, c.q.clone(), c.bid),
            _ => out.push(Column { k, ..c.clone() }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(k: i64, base: i64, f: impl Fn(usize) -> f64) -> Column {
        Column { k, base, q: (0..ROWS).map(|r| quantize(f(r))).collect(), bid: quantize(f(MID) / 3.0) }
    }

    #[test]
    fn sizes_keep_within_a_few_percent() {
        assert_eq!(quantize(0.0), 0);
        assert_eq!(size_of(0), 0.0);
        for size in [0.01, 0.5, 3.2, 47.0, 1_250.0] {
            let back = size_of(quantize(size));
            assert!((back / size - 1.0).abs() < 0.03, "{size} came back as {back}");
        }
    }

    #[test]
    fn columns_come_back_as_they_went() {
        let a = column(1_000, 2_300, |r| if r % 7 == 0 { 1.5 } else { 0.2 });
        // The next, moved up two rows, a wall added; then a gap of three.
        let b = column(1_001, 2_302, |r| if r == 100 { 40.0 } else if (r + 2) % 7 == 0 { 1.5 } else { 0.2 });
        let c = column(1_005, 2_302, |r| if r == 100 { 40.0 } else if (r + 2) % 7 == 0 { 1.5 } else { 0.2 });
        let bytes = encode(&[a.clone(), b.clone(), c.clone()]);
        assert_eq!(decode(&bytes).unwrap(), vec![a, b, c.clone()]);
        // A column that did not change is a handful of bytes.
        let same = encode(&[c.clone(), Column { k: 1_006, ..c }]);
        assert!(same.len() < encode(&[column(1_005, 2_302, |_| 1.0)]).len() + 6, "{}", same.len());
        assert!(decode(&bytes[..bytes.len() - 1]).is_none());
        assert_eq!(decode(&encode(&[])).unwrap(), vec![]);
    }

    #[test]
    fn the_middle_row_keeps_its_bids_and_unsided_legacy_columns_still_read() {
        let mut a = column(7, 500, |r| if r == MID { 9.0 } else { 1.0 });
        a.bid = quantize(6.0);
        let b = Column { k: 8, bid: quantize(2.0), ..a.clone() };
        let back = decode(&encode(&[a.clone(), b.clone()])).unwrap();
        assert_eq!(back, vec![a.clone(), b]);
        let (bid, ask) = back[0].sides(MID);
        assert!((bid - 6.0).abs() < 0.2 && (ask - 3.0).abs() < 0.3, "{bid} {ask}");
        assert_eq!(back[0].sides(MID - 1).1, 0.0, "under the price: bids alone");
        assert_eq!(back[0].sides(MID + 1).0, 0.0, "over it: asks alone");
        // The format before: a count, then the columns, no bids.
        let mut old = vec![1, 7];
        varint::put_i(&mut old, 500);
        varint::put_u(&mut old, 128);
        varint::put_i(&mut old, i64::from(a.q[MID]));
        varint::put_u(&mut old, 127);
        let was = decode_legacy(&old).unwrap();
        assert_eq!(was[0].q[128], a.q[MID]);
        assert!((size_of(was[0].bid) / size_of(a.q[MID]) - 0.5).abs() < 0.03, "half the row taken as bids");
        assert!(decode(&[0, 9, 0]).is_none(), "a format not known");
    }

    #[test]
    fn folding_keeps_the_book_as_it_stood_at_the_close() {
        let a = column(20, 100, |r| if r == 10 { 9.0 } else { 1.0 });
        let b = column(21, 101, |r| if r == 50 { 5.0 } else { 1.0 });
        let c = column(40, 101, |_| 2.0);
        let f = fold(&[a, b.clone(), c], 20);
        assert_eq!(f.len(), 2);
        assert_eq!((f[0].k, f[1].k), (1, 2));
        // a's wall was eaten before the wider column closed: gone from it.
        assert_eq!((f[0].base, &f[0].q), (b.base, &b.q));
    }

    #[test]
    fn legacy_width_and_middle_bids_are_read_before_regridding() {
        // Two 256-row columns at $25, with the second shifted up one row.
        // The first has a mixed $60,000 row and a $60,025 ask wall.
        let mut bytes = vec![0, 1, 2, 7];
        varint::put_i(&mut bytes, 2_400 - 128);
        for (run, size) in [(128, 10.0), (0, 40.0)] {
            varint::put_u(&mut bytes, run);
            varint::put_i(&mut bytes, i64::from(quantize(size)));
        }
        varint::put_u(&mut bytes, 126);
        varint::put_i(&mut bytes, i64::from(quantize(6.5)));
        bytes.extend_from_slice(&[0, 2, 0x80, 2, 0]);

        assert!(decode(&bytes).is_none());
        let old = decode_legacy(&bytes).unwrap();
        assert_eq!((old[1].base, old[1].q[127], old[1].q[128]), (2_273, quantize(10.0), quantize(40.0)));
        let fine = regrid(&old[0], 25.0, 5.0).unwrap();
        assert_eq!((fine.k, fine.base + MID as i64), (7, 12_003));
        let wall = (12_005 - fine.base) as usize;
        assert_eq!(fine.q[wall - 6], 0);
        assert_eq!(fine.q[wall + 5], 0);
        let wall_share = size_of(old[0].q[129]) / 5.0;
        assert!(fine.q[wall..wall + 5].iter().all(|&q| (size_of(q) - wall_share).abs() < 0.4));
        let (bids, asks) = (0..ROWS).map(|r| fine.sides(r)).fold((0.0, 0.0), |(b, a), (bid, ask)| (b + bid, a + ask));
        let (old_bid, old_ask) = old[0].sides(128);
        assert!((bids - old_bid).abs() < 0.1);
        assert!((asks - old_ask - size_of(old[0].q[129])).abs() < 0.3);
    }

    #[test]
    fn regridding_clips_edges_and_preserves_a_subquantum_split() {
        let mut old = Column { k: 7, base: 2_272, q: vec![0; 256], bid: 0 };
        old.q[0] = quantize(100.0);
        old.q[127] = 1;
        old.q[255] = quantize(100.0);
        let fine = regrid(&old, 25.0, 5.0).unwrap();
        assert_eq!(fine.q.iter().copied().sum::<u32>(), 1);
        assert_eq!(fine.base + fine.q.iter().position(|&q| q > 0).unwrap() as i64, 11_997);
        assert!(regrid(&old, 25.0, 4.0).is_none());
        assert!(regrid(&old, 25.0, 0.0).is_none());
    }

    #[test]
    fn regridding_small_mixed_sizes_keeps_their_bid_amount() {
        let mut old = Column { k: 7, base: 2_272, q: vec![0; 256], bid: 1 };
        old.q[128] = 4;
        let fine = regrid(&old, 25.0, 5.0).unwrap();
        let sums = (0..ROWS).map(|r| fine.sides(r)).fold((0.0, 0.0), |(b, a), (bid, ask)| (b + bid, a + ask));
        let legacy = old.sides(128);
        assert_eq!(sums.0, legacy.0);
        assert!((sums.1 - legacy.1).abs() <= size_of(1) / 2.0);
    }
}
