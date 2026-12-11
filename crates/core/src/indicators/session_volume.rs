//! A volume profile for every day, or for each day's Asian, European and US
//! stretch, from one-minute candles: what traded at each price, the point of
//! control and the value area, and where price stands against them since.

use crate::candle::Candle;
use crate::time::{civil, days_from_civil, weekday};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
/// Minutes further apart than this are history that is missing.
const HOLE: i64 = 6 * MINUTE;

/// One session's profile: `rows` price rows of `step` up from `low`.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionProfile {
    pub start: i64,
    pub end: i64,
    pub low: f64,
    pub step: f64,
    pub buy: Vec<f64>,
    pub sell: Vec<f64>,
    /// The row with the most traded.
    pub poc: usize,
    /// The value area's first and last row.
    pub area: (usize, usize),
    /// The session is over and no minute is missing at either end: what is read
    /// from it will not change.
    pub complete: bool,
}

impl SessionProfile {
    pub fn total(&self, row: usize) -> f64 {
        self.buy[row] + self.sell[row]
    }

    /// The middle of the point of control's row.
    pub fn poc_price(&self) -> f64 {
        self.low + self.step * (self.poc as f64 + 0.5)
    }

    /// The upper edge of the value area.
    pub fn vah(&self) -> f64 {
        self.low + self.step * (self.area.1 + 1) as f64
    }

    /// The lower edge of the value area.
    pub fn val(&self) -> f64 {
        self.low + self.step * self.area.0 as f64
    }
}

/// The nth Sunday of a month, or the last one where `n` is 0, at 00:00 UTC.
fn sunday(year: i64, month: u32, n: i64) -> i64 {
    let first = days_from_civil(year, month, 1) * DAY;
    if n > 0 {
        return first + (i64::from((7 - weekday(first)) % 7) + 7 * (n - 1)) * DAY;
    }
    let (y, m) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
    let last = days_from_civil(y, m, 1) * DAY - DAY;
    last - i64::from(weekday(last)) * DAY
}

/// London's opening, 08:00 there: an hour earlier in UTC from March's last Sunday to October's.
fn london_open(day: i64) -> i64 {
    let y = civil(day).year;
    let summer = day >= sunday(y, 3, 0) && day < sunday(y, 10, 0);
    day + 8 * HOUR - if summer { HOUR } else { 0 }
}

/// New York's opening, 09:30 there: an hour earlier in UTC from March's second Sunday to November's first.
fn new_york_open(day: i64) -> i64 {
    let y = civil(day).year;
    let summer = day >= sunday(y, 3, 2) && day < sunday(y, 11, 1);
    day + 14 * HOUR + 30 * MINUTE - if summer { HOUR } else { 0 }
}

/// The sessions holding any time from `from` to `to`: whole UTC days, or Asia (00:00 to London's
/// opening), Europe (to New York's) and the US (to the day's end), which cover a day without overlap.
pub fn sessions(from: i64, to: i64, split: bool) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    let mut day = from.div_euclid(DAY) * DAY;
    while day <= to {
        if split {
            let (london, new_york) = (london_open(day), new_york_open(day));
            out.extend([(day, london), (london, new_york), (new_york, day + DAY)]);
        } else {
            out.push((day, day + DAY));
        }
        day += DAY;
    }
    out.retain(|&(start, end)| end > from && start <= to);
    out
}

/// The rows holding `pct` of what traded, grown from the point of control by whichever neighbouring
/// row holds more, the upper one on a tie: as TradingView's volume profiles do it, unlike the two
/// rows at a time of a market profile.
fn value_area(total: &[f64], poc: usize, pct: f64) -> (usize, usize) {
    let target = total.iter().sum::<f64>() * pct;
    let (mut low, mut high, mut held) = (poc, poc, total[poc]);
    while held < target && (low > 0 || high + 1 < total.len()) {
        let up = total.get(high + 1).copied();
        let down = low.checked_sub(1).map(|r| total[r]);
        match (up, down) {
            (Some(u), d) if d.is_none_or(|d| u >= d) => (high, held) = (high + 1, held + u),
            (_, Some(d)) => (low, held) = (low - 1, held + d),
            _ => break,
        }
    }
    (low, high)
}

/// Each span's profile from `minutes` (oldest first): a candle's volume spread evenly over its range,
/// each row taking the share of the range that lies in it, split by what market buyers took of it. A span is left out where the minutes
/// begin after it did or have a hole inside it: part of a session is not its profile.
pub fn session_profiles(minutes: &[Candle], spans: &[(i64, i64)], rows: usize, value_area_pct: f64, now: i64) -> Vec<SessionProfile> {
    let rows = rows.max(1);
    let Some(first) = minutes.first().map(|c| c.open_time) else { return Vec::new() };
    let mut out = Vec::new();
    for &(start, end) in spans {
        if first > start {
            continue;
        }
        let a = minutes.partition_point(|c| c.open_time < start);
        let b = minutes.partition_point(|c| c.open_time < end);
        let held = &minutes[a..b];
        // A stretch missing from the loaded history (not a few minutes without a trade): what is left
        // is not the session's profile.
        let hole = held.windows(2).any(|w| w[1].open_time - w[0].open_time > HOLE)
            || held.first().is_some_and(|c| c.open_time - start >= HOLE)
            || (b < minutes.len() && held.last().is_some_and(|c| end - c.open_time > HOLE));
        if hole {
            continue;
        }
        let low = held.iter().map(|c| c.low).fold(f64::INFINITY, f64::min);
        let high = held.iter().map(|c| c.high).fold(f64::NEG_INFINITY, f64::max);
        if !(high >= low) {
            continue;
        }
        // One price all session: a row of nothing wide would divide by zero.
        let step = if high > low { (high - low) / rows as f64 } else { low.abs().max(1.0) * 1e-9 };
        let (mut buy, mut sell) = (vec![0.0; rows], vec![0.0; rows]);
        let row = |price: f64| (((price - low) / step) as usize).min(rows - 1);
        for c in held {
            if !(c.volume > 0.0) {
                continue;
            }
            let (from, to) = (row(c.low), row(c.high).max(row(c.low)));
            let bought = c.taker_buy.filter(|b| *b >= 0.0).unwrap_or(if c.close >= c.open { c.volume } else { 0.0 }).min(c.volume);
            for r in from..=to {
                let share = if c.high > c.low { (c.high.min(low + step * (r + 1) as f64) - c.low.max(low + step * r as f64)).max(0.0) / (c.high - c.low) } else { 1.0 };
                buy[r] += bought * share;
                sell[r] += (c.volume - bought) * share;
            }
        }
        let total: Vec<f64> = buy.iter().zip(&sell).map(|(a, b)| a + b).collect();
        let mut poc = 0;
        for (i, v) in total.iter().enumerate() {
            if *v > total[poc] {
                poc = i;
            }
        }
        if !(total[poc] > 0.0) {
            continue;
        }
        let area = value_area(&total, poc, value_area_pct);
        // Over, its first and last minutes both there.
        let complete = end <= now && held.first().is_some_and(|c| c.open_time == start) && held.last().is_some_and(|c| c.open_time == end - MINUTE);
        out.push(SessionProfile { start, end, low, step, buy, sell, poc, area, complete });
    }
    out
}

/// Where price stands against a value area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    InRange,
    /// Inside again, having closed outside since the session after it began.
    BackInRange,
    Above,
    Below,
}

/// `closes`: the closed candles' closes since the day began, oldest first; none without any.
/// A close on an edge counts as inside.
pub fn standing(closes: &[f64], val: f64, vah: f64) -> Option<Standing> {
    let last = *closes.last()?;
    Some(if last > vah {
        Standing::Above
    } else if last < val {
        Standing::Below
    } else if closes.iter().any(|&c| c > vah || c < val) {
        Standing::BackInRange
    } else {
        Standing::InRange
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::utc;

    fn minute(time: i64, low: f64, high: f64, volume: f64, buy: f64) -> Candle {
        Candle { open_time: time, open: low, high, low, close: high, volume, quote_volume: None, taker_buy: Some(buy) }
    }

    fn real_day() -> Vec<Candle> {
        include_str!("../../testdata/btcusdt_1m_2026-12-10.csv")
            .lines()
            .skip(1)
            .map(|l| {
                let v: Vec<f64> = l.split(',').map(|x| x.parse().unwrap()).collect();
                Candle { open_time: v[0] as i64, open: v[1], high: v[2], low: v[3], close: v[4], volume: v[5], quote_volume: None, taker_buy: Some(v[6]) }
            })
            .collect()
    }

    #[test]
    fn the_levels_a_traders_chart_showed_on_3_december() {
        // TradingView's session volume profile in a video, 800 rows, 70%, BTCUSDT perpetual, as the day
        // stood at 17:02 UTC: point of control 52,914.4, value area 50,818.9 to 55,757.9.
        let minutes: Vec<Candle> = include_str!("../../testdata/btcusdt_1m_2026-12-03.csv")
            .lines()
            .skip(1)
            .map(|l| {
                let v: Vec<f64> = l.split(',').map(|x| x.parse().unwrap()).collect();
                Candle { open_time: v[0] as i64, open: v[1], high: v[2], low: v[3], close: v[4], volume: v[5], quote_volume: None, taker_buy: Some(v[6]) }
            })
            .collect();
        let d = utc(2026, 11, 3);
        let p = &session_profiles(&minutes, &[(d, d + DAY)], 800, 0.7, d + 17 * HOUR)[0];
        assert!((p.poc_price() - 52_914.4).abs() < 1.0, "{}", p.poc_price());
        assert!((p.val() - 50_818.9).abs() < 0.05, "{}", p.val());
        // The second the picture was taken is not known: the upper edge moves by a row or two a minute.
        assert!((p.vah() - 55_757.9).abs() < 30.0, "{}", p.vah());
    }

    #[test]
    fn a_hand_worked_day() {
        let d = utc(2026, 11, 10);
        // Ten rows of 1 from 100 to 110.
        let minutes = [
            minute(d, 100.0, 102.0, 20.0, 20.0),
            minute(d + MINUTE, 104.0, 104.9, 50.0, 10.0),
            minute(d + 2 * MINUTE, 105.0, 105.9, 30.0, 30.0),
            minute(d + 3 * MINUTE, 104.0, 106.0, 20.0, 0.0),
            minute(d + 4 * MINUTE, 109.0, 110.0, 10.0, 5.0),
        ];
        let p = &session_profiles(&minutes, &[(d, d + DAY)], 10, 0.7, d + HOUR)[0];
        assert_eq!((p.low, p.step), (100.0, 1.0));
        let total: Vec<f64> = (0..10).map(|r| p.total(r)).collect();
        assert_eq!(total, [10.0, 10.0, 0.0, 0.0, 60.0, 40.0, 0.0, 0.0, 0.0, 10.0]);
        assert_eq!((p.buy[4], p.sell[4]), (10.0, 50.0), "what buyers took of each");
        // The point of control is row 4; 70% of 130 is 91, which rows 4 and 5 hold.
        assert_eq!((p.poc, p.area), (4, (4, 5)));
        assert_eq!((p.val(), p.poc_price(), p.vah()), (104.0, 104.5, 106.0));
        assert!(!p.complete, "the day still runs");
    }

    #[test]
    fn the_real_day_adds_up() {
        let minutes = real_day();
        assert_eq!(minutes.len(), 1440);
        let d = utc(2026, 11, 10);
        assert_eq!(minutes[0].open_time, utc(2026, 11, 10));
        let p = &session_profiles(&minutes, &[(d, d + DAY)], 100, 0.7, d + DAY)[0];
        let volume: f64 = minutes.iter().map(|c| c.volume).sum();
        let held: f64 = (0..100).map(|r| p.total(r)).sum();
        assert!((held - volume).abs() < 1e-6 * volume);
        let inside: f64 = (p.area.0..=p.area.1).map(|r| p.total(r)).sum();
        assert!(inside >= 0.7 * volume && inside < 0.8 * volume, "{inside} of {volume}");
        assert!(p.val() <= p.poc_price() && p.poc_price() <= p.vah() && p.complete);
    }

    #[test]
    fn a_day_the_minutes_begin_inside_is_left_out() {
        let minutes = real_day();
        let d = utc(2026, 11, 10);
        assert!(session_profiles(&minutes[1..], &[(d, d + DAY)], 100, 0.7, d + DAY).is_empty());
        // One with its last minute missing is drawn, but not as a finished one.
        let p = session_profiles(&minutes[..1439], &[(d, d + DAY)], 100, 0.7, d + 2 * DAY);
        assert!(p.len() == 1 && !p[0].complete);
        assert!(session_profiles(&[], &[(d, d + DAY)], 100, 0.7, d).is_empty());
    }

    #[test]
    fn a_day_with_a_hole_in_it_is_left_out() {
        let d = utc(2026, 11, 10);
        let holed = |from: usize, len: usize| {
            let mut m = real_day();
            m.drain(from..from + len);
            session_profiles(&m, &[(d, d + DAY)], 100, 0.7, d + DAY)
        };
        assert!(holed(600, 120).is_empty(), "two hours gone from the middle");
        // A few minutes without a trade, which a thin market has, do not make a hole.
        assert!(holed(600, 3).len() == 1 && holed(600, 3)[0].complete);
    }

    #[test]
    fn asia_europe_and_us_cover_a_day_without_overlap() {
        for (day, london, new_york) in [(utc(2026, 11, 10), 8 * HOUR, 14 * HOUR + 30 * MINUTE), (utc(2026, 6, 15), 7 * HOUR, 13 * HOUR + 30 * MINUTE)] {
            assert_eq!(sessions(day, day + DAY - 1, true), [(day, day + london), (day + london, day + new_york), (day + new_york, day + DAY)]);
            assert_eq!(sessions(day, day + DAY - 1, false), [(day, day + DAY)]);
        }
        // The days a stretch touches, and no more.
        let d = utc(2026, 11, 10);
        assert_eq!(sessions(d - HOUR, d + HOUR, false), [(d - DAY, d), (d, d + DAY)]);
    }

    #[test]
    fn where_price_stands_against_a_value_area() {
        let at = |closes: &[f64]| standing(closes, 100.0, 110.0);
        assert_eq!(at(&[105.0, 104.0]), Some(Standing::InRange));
        assert_eq!(at(&[105.0, 111.0]), Some(Standing::Above));
        assert_eq!(at(&[99.0]), Some(Standing::Below));
        assert_eq!(at(&[111.0, 108.0]), Some(Standing::BackInRange));
        assert_eq!(at(&[110.0, 100.0]), Some(Standing::InRange), "an edge counts inside");
        assert_eq!(at(&[]), None);
    }

    #[test]
    fn a_month_of_minutes_is_worked_out_quickly() {
        let day = real_day();
        let first = utc(2026, 10, 1);
        let month: Vec<Candle> = (0..31).flat_map(|d| day.iter().map(move |c| Candle { open_time: first + d * DAY + (c.open_time - utc(2026, 11, 10)), ..*c })).collect();
        let spans = sessions(first, first + 31 * DAY - 1, false);
        let started = std::time::Instant::now();
        let profiles = session_profiles(&month, &spans, 500, 0.7, first + 31 * DAY);
        let took = started.elapsed();
        assert_eq!(profiles.len(), 31);
        eprintln!("31 days at 500 rows: {took:?}");
        assert!(took.as_millis() < 500, "{took:?}");
    }
}
