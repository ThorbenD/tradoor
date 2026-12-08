//! Metric series (TDS1): rows at a fixed step, each a few numeric columns, for
//! the history the server records beside candles — liquidations, the long/short
//! ratio, open interest, funding. A column's values are integers × 10^-scale; a
//! row may leave any column out. See docs/format.md for the byte layout.

use crate::partition::CodecError;
use crate::varint::{put_u, Reader};

pub const SERIES_MAGIC: &[u8; 4] = b"TDS1";

/// Rows oldest first; `cols[c][r]` is column c of row r, NaN where left out.
#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    /// Milliseconds between rows; every time is a multiple of it.
    pub step: i64,
    pub scales: Vec<u8>,
    pub time: Vec<i64>,
    pub cols: Vec<Vec<f64>>,
}

fn pow10(scale: u8) -> f64 {
    let mut p = 1.0;
    for _ in 0..scale {
        p *= 10.0;
    }
    p
}

impl Series {
    pub fn empty(step: i64, scales: &[u8]) -> Self {
        Self { step, scales: scales.to_vec(), time: Vec::new(), cols: vec![Vec::new(); scales.len()] }
    }

    pub fn len(&self) -> usize {
        self.time.len()
    }

    pub fn is_empty(&self) -> bool {
        self.time.is_empty()
    }

    pub fn push(&mut self, time: i64, row: &[f64]) {
        self.time.push(time);
        for (c, col) in self.cols.iter_mut().enumerate() {
            col.push(row.get(c).copied().unwrap_or(f64::NAN));
        }
    }

    pub fn row(&self, r: usize) -> Vec<f64> {
        self.cols.iter().map(|c| c[r]).collect()
    }

    pub fn encode(&self) -> Result<Vec<u8>, CodecError> {
        if self.step <= 0 || self.step > u32::MAX as i64 {
            return Err(CodecError::Misaligned(self.step));
        }
        let mut out = Vec::with_capacity(32 + self.len() * (1 + self.cols.len() * 2));
        out.extend_from_slice(SERIES_MAGIC);
        out.extend_from_slice(&(self.step as u32).to_le_bytes());
        out.push(self.scales.len() as u8);
        out.extend_from_slice(&self.scales);
        out.extend_from_slice(&(self.len() as u32).to_le_bytes());
        let first = self.time.first().copied().unwrap_or(0);
        out.extend_from_slice(&first.to_le_bytes());
        for (i, &t) in self.time.iter().enumerate() {
            if t.rem_euclid(self.step) != 0 {
                return Err(CodecError::Misaligned(t));
            }
            if i > 0 {
                let prev = self.time[i - 1];
                if t <= prev {
                    return Err(CodecError::NotAscending(t));
                }
                put_u(&mut out, ((t - prev) / self.step) as u64);
            }
        }
        for (col, &scale) in self.cols.iter().zip(&self.scales) {
            let p = pow10(scale);
            let mut last = 0i64;
            for &v in col {
                // 0 is a left-out value; a present one is its zigzag delta, plus one.
                if !v.is_finite() {
                    put_u(&mut out, 0);
                    continue;
                }
                let n = (v * p).round();
                if n.abs() >= 9.0e18 {
                    return Err(CodecError::BadNumber(format!("{v}")));
                }
                let n = n as i64;
                let d = n.wrapping_sub(last);
                put_u(&mut out, (((d << 1) ^ (d >> 63)) as u64).wrapping_add(1));
                last = n;
            }
        }
        Ok(out)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = Reader::new(bytes);
        if r.take(4) != Some(SERIES_MAGIC.as_slice()) {
            return Err(CodecError::BadMagic);
        }
        let step = r.take(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or(CodecError::Truncated)? as i64;
        let n_cols = r.u8().ok_or(CodecError::Truncated)? as usize;
        let scales = r.take(n_cols).ok_or(CodecError::Truncated)?.to_vec();
        let count = r.u32_le().ok_or(CodecError::Truncated)? as usize;
        let first = r.i64_le().ok_or(CodecError::Truncated)?;
        if step <= 0 || count > 50_000_000 {
            return Err(CodecError::Truncated);
        }
        let mut time = Vec::with_capacity(count);
        if count > 0 {
            time.push(first);
        }
        for i in 1..count {
            let d = r.u().ok_or(CodecError::Truncated)? as i64;
            time.push(time[i - 1] + d * step);
        }
        let mut cols = Vec::with_capacity(n_cols);
        for &scale in &scales {
            let p = pow10(scale);
            let mut col = Vec::with_capacity(count);
            let mut last = 0i64;
            for _ in 0..count {
                let z = r.u().ok_or(CodecError::Truncated)?;
                if z == 0 {
                    col.push(f64::NAN);
                    continue;
                }
                let z = z - 1;
                let d = ((z >> 1) as i64) ^ -((z & 1) as i64);
                last = last.wrapping_add(d);
                col.push(last as f64 / p);
            }
            cols.push(col);
        }
        if !r.is_empty() {
            return Err(CodecError::TrailingBytes);
        }
        Ok(Self { step, scales, time, cols })
    }

    /// The rows from `from` (inclusive) to `to` (exclusive).
    pub fn slice(&self, from: i64, to: i64) -> Self {
        let a = self.time.partition_point(|&t| t < from);
        let b = self.time.partition_point(|&t| t < to).max(a);
        Self { step: self.step, scales: self.scales.clone(), time: self.time[a..b].to_vec(), cols: self.cols.iter().map(|c| c[a..b].to_vec()).collect() }
    }

    /// Both series' rows; where both have a time, `self`'s row is kept, its
    /// left-out columns filled from `other`'s.
    pub fn merge(&self, other: &Series) -> Series {
        let mut out = Series::empty(self.step, &self.scales);
        let (mut i, mut j) = (0, 0);
        let width = self.cols.len();
        let at = |s: &Series, r: usize, c: usize| s.cols.get(c).map_or(f64::NAN, |col| col[r]);
        while i < self.len() || j < other.len() {
            let (a, b) = (self.time.get(i).copied(), other.time.get(j).copied());
            match (a, b) {
                (Some(ta), Some(tb)) if ta == tb => {
                    let row: Vec<f64> = (0..width).map(|c| if at(self, i, c).is_finite() { at(self, i, c) } else { at(other, j, c) }).collect();
                    out.push(ta, &row);
                    i += 1;
                    j += 1;
                }
                (Some(ta), Some(tb)) if ta < tb => {
                    out.push(ta, &self.row(i));
                    i += 1;
                }
                (Some(ta), None) => {
                    out.push(ta, &self.row(i));
                    i += 1;
                }
                (_, Some(tb)) => {
                    let row: Vec<f64> = (0..width).map(|c| at(other, j, c)).collect();
                    out.push(tb, &row);
                    j += 1;
                }
                (None, None) => break,
            }
        }
        out
    }

    #[cfg(feature = "gzip")]
    pub fn encode_gz(&self) -> Result<Vec<u8>, CodecError> {
        use std::io::Write;
        let raw = self.encode()?;
        let mut gz = flate2::write::GzEncoder::new(Vec::with_capacity(raw.len() / 3), flate2::Compression::best());
        gz.write_all(&raw).expect("writing to a Vec cannot fail");
        Ok(gz.finish().expect("writing to a Vec cannot fail"))
    }

    #[cfg(feature = "gzip")]
    pub fn decode_gz(bytes: &[u8]) -> Result<Self, CodecError> {
        Self::decode(&crate::partition::gunzip(bytes)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Series {
        let mut s = Series::empty(60_000, &[4, 2]);
        s.push(120_000, &[1.2345, 100.5]);
        s.push(180_000, &[f64::NAN, -3.25]);
        s.push(600_000, &[0.0, f64::NAN]);
        s
    }

    fn same(a: &Series, b: &Series) -> bool {
        a.step == b.step && a.scales == b.scales && a.time == b.time && a.cols.iter().zip(&b.cols).all(|(x, y)| x.iter().zip(y).all(|(p, q)| (p - q).abs() < 1e-9 || (p.is_nan() && q.is_nan())))
    }

    #[test]
    fn a_series_round_trips_with_its_gaps_and_left_out_values() {
        let s = sample();
        let back = Series::decode(&s.encode().unwrap()).unwrap();
        assert!(same(&s, &back), "{back:?}");
        let empty = Series::empty(3_600_000, &[2]);
        assert!(same(&empty, &Series::decode(&empty.encode().unwrap()).unwrap()));
    }

    #[test]
    fn times_off_the_step_or_out_of_order_are_refused() {
        let mut s = Series::empty(60_000, &[0]);
        s.push(30_000, &[1.0]);
        assert_eq!(s.encode(), Err(CodecError::Misaligned(30_000)));
        let mut s = Series::empty(60_000, &[0]);
        s.push(120_000, &[1.0]);
        s.push(60_000, &[1.0]);
        assert_eq!(s.encode(), Err(CodecError::NotAscending(60_000)));
        assert_eq!(Series::decode(b"TDC1"), Err(CodecError::BadMagic));
    }

    #[test]
    fn merging_keeps_the_first_series_and_fills_its_holes() {
        let mut other = Series::empty(60_000, &[4, 2]);
        other.push(60_000, &[9.0, 9.0]);
        other.push(180_000, &[7.0, 7.0]);
        let m = sample().merge(&other);
        assert_eq!(m.time, [60_000, 120_000, 180_000, 600_000]);
        assert_eq!(m.row(2), [7.0, -3.25]);
        assert_eq!(m.slice(120_000, 600_000).time, [120_000, 180_000]);
    }

    #[cfg(feature = "gzip")]
    #[test]
    fn a_day_of_minutes_is_small() {
        let mut s = Series::empty(60_000, &[4, 4, 2, 2]);
        for m in 0..1440i64 {
            if m % 3 == 0 {
                s.push(m * 60_000, &[(m % 7) as f64 * 0.013, (m % 5) as f64 * 0.021, (m % 7) as f64 * 1234.56, (m % 5) as f64 * 2345.67]);
            }
        }
        let gz = s.encode_gz().unwrap();
        assert!(gz.len() < 8_000, "{} bytes", gz.len());
        assert!(same(&s, &Series::decode_gz(&gz).unwrap()));
    }
}
