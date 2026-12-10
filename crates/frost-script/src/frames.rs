//! Which of another timeframe's bars each of the chart's bars reads
//! (`timeframe(…)`): the last that had closed by the chart bar's own close,
//! and by `now`, so nothing past is ever seen early.
use tradoor_core::ChartTimeframe;

/// For each chart bar, the place in `opens` (a timeframe's bars by when they
/// open) it reads, and whether the newest chart bar's is late: due, and not
/// among them yet. A bar due and not given reads nothing, never the one before.
/// `chart` is the chart's timeframe where known, else its bars are `interval` long.
/// With `forming`, the newest chart bar reads the timeframe bar running at that moment.
pub(crate) fn rows(time: &[f64], chart: Option<ChartTimeframe>, interval: f64, opens: &[f64], tf: ChartTimeframe, now: f64, forming: bool) -> (Vec<Option<usize>>, bool) {
    let mut late = false;
    let at = time
        .iter()
        .enumerate()
        .map(|(i, &t)| {
            let end = chart.map_or(t + interval, |c| c.end(t as i64) as f64);
            let x = end.min(now);
            if forming && i + 1 == time.len() {
                // The one that holds the moment just before `x`.
                let open = tf.align(x as i64 - 1) as f64;
                let j = opens.iter().rposition(|&o| o == open);
                late = j.is_none() && !opens.is_empty();
                return j;
            }
            let j = opens.partition_point(|&o| tf.end(o as i64) as f64 <= x).checked_sub(1);
            // The newest given, or all after it still running, and a later one has closed
            // since: not here yet. A gap with closed bars past it is the market's own.
            late = j.is_some_and(|j| {
                (opens[j] as i64) < tf.align(tf.align(x as i64) - 1) && opens.get(j + 1).is_none_or(|&o| now.is_finite() && o >= tf.align(now as i64) as f64)
            });
            j.filter(|_| !late)
        })
        .collect();
    (at, late)
}
