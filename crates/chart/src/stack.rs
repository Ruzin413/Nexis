//! Where values and bars go, before any pixels.

use crate::model::{Blanks, Grouping, Series};

/// From where to where a point reaches on the value axis.
pub(crate) type Span = Option<(f64, f64)>;

/// Every point's span, by series. `split` stacks negative values downwards
/// on their own, as bars do. Without `gaps` a missing value counts as zero.
pub(crate) fn spans(
    series: &[Series],
    grouping: Grouping,
    split: bool,
    blanks: Blanks,
    gaps: bool,
) -> Vec<Vec<Span>> {
    let n = series
        .iter()
        .map(|s| s.values.cells.len())
        .max()
        .unwrap_or(0);
    let value = |s: &Series, i: usize| {
        let zero = blanks == Blanks::Zero || !gaps;
        s.values.number(i).or(zero.then_some(0.0))
    };
    if grouping == Grouping::Standard {
        return series
            .iter()
            .map(|s| {
                let len = s.values.cells.len();
                (0..len).map(|i| Some((0.0, value(s, i)?))).collect()
            })
            .collect();
    }
    let mut totals = vec![0.0; if grouping == Grouping::Percent { n } else { 0 }];
    for (i, t) in totals.iter_mut().enumerate() {
        *t = series
            .iter()
            .filter_map(|s| s.values.number(i))
            .map(f64::abs)
            .sum();
    }
    // Short series count as missing up to the longest, but thousands of
    // them next to a very long one must not fill the memory.
    let pad = series.len().saturating_mul(n) <= 4_000_000;
    let mut up = vec![0.0f64; n];
    let mut down = vec![0.0f64; n];
    series
        .iter()
        .map(|s| {
            let len = if pad { n } else { s.values.cells.len() };
            (0..len)
                .map(|i| {
                    let mut v = value(s, i)?;
                    if let Some(t) = totals.get(i) {
                        v = if *t > 0.0 { v / t } else { 0.0 };
                    }
                    let base = if split && v < 0.0 {
                        &mut down[i]
                    } else {
                        &mut up[i]
                    };
                    let from = *base;
                    *base = (from + v).clamp(-1e290, 1e290);
                    Some((from, *base))
                })
                .collect()
        })
        .collect()
}

/// Start and width of bar `i` of `n` within its category, in shares of the
/// category's room. `gap` and `overlap` are percent of a bar's width.
pub(crate) fn bar_slot(i: usize, n: usize, gap: f32, overlap: f32) -> (f64, f64) {
    let (gap, overlap) = (gap as f64 / 100.0, overlap as f64 / 100.0);
    let widths = n as f64 - (n as f64 - 1.0) * overlap;
    let w = 1.0 / (widths + gap);
    (w * (gap / 2.0 + i as f64 * (1.0 - overlap)), w)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Cell, Data};

    fn series(rows: &[&[Option<f64>]]) -> Vec<Series> {
        rows.iter()
            .map(|r| Series {
                values: Data {
                    cells: r
                        .iter()
                        .map(|v| v.map_or(Cell::Empty, Cell::Number))
                        .collect(),
                    ..Data::default()
                },
                ..Series::default()
            })
            .collect()
    }

    #[test]
    fn stacks_add_up_with_negatives_apart() {
        let s = series(&[
            &[Some(1.0), Some(-2.0), None],
            &[Some(3.0), Some(5.0), Some(4.0)],
            &[Some(-4.0), Some(-1.0), Some(2.0)],
        ]);
        let got = spans(&s, Grouping::Stacked, true, Blanks::Gap, true);
        assert_eq!(got[0], [Some((0.0, 1.0)), Some((0.0, -2.0)), None]);
        assert_eq!(
            got[1],
            [Some((1.0, 4.0)), Some((0.0, 5.0)), Some((0.0, 4.0))]
        );
        assert_eq!(
            got[2],
            [Some((0.0, -4.0)), Some((-2.0, -3.0)), Some((4.0, 6.0))]
        );
        // Lines and areas simply add.
        let got = spans(&s, Grouping::Stacked, false, Blanks::Gap, true);
        assert_eq!(got[2][0], Some((4.0, 0.0)));
    }

    #[test]
    fn thousands_of_short_series_stay_small() {
        let long = vec![Some(1.0); 1_000_000];
        let mut rows: Vec<&[Option<f64>]> = vec![&[Some(1.0)]; 4000];
        rows.push(&long);
        let got = spans(&series(&rows), Grouping::Stacked, true, Blanks::Zero, true);
        assert!(got.iter().map(Vec::len).sum::<usize>() <= 1_004_000);
        assert_eq!(got[4000][0], Some((4000.0, 4001.0)));
    }

    #[test]
    fn shares_are_of_the_absolute_total() {
        let s = series(&[
            &[Some(1.0), Some(-1.0), Some(0.0)],
            &[Some(3.0), Some(3.0), Some(0.0)],
        ]);
        let got = spans(&s, Grouping::Percent, true, Blanks::Gap, true);
        assert_eq!(
            got[0],
            [Some((0.0, 0.25)), Some((0.0, -0.25)), Some((0.0, 0.0))]
        );
        assert_eq!(
            got[1],
            [Some((0.25, 1.0)), Some((0.0, 0.75)), Some((0.0, 0.0))]
        );
    }

    #[test]
    fn bars_share_the_category() {
        let close = |a: (f64, f64), b: (f64, f64)| {
            assert!(
                (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9,
                "{a:?} {b:?}"
            );
        };
        // One bar, gap 150%: 0.4 wide with 0.3 on each side.
        close(bar_slot(0, 1, 150.0, 0.0), (0.3, 0.4));
        // Two bars, gap 100%: three equal parts, half a part at each end.
        close(bar_slot(1, 2, 100.0, 0.0), (0.5, 1.0 / 3.0));
        // Stacked: full overlap puts both in one place.
        close(bar_slot(1, 2, 100.0, 100.0), (0.25, 0.5));
        // Excel's default for new charts: 219% gap, bars 27% apart.
        close(bar_slot(0, 2, 219.0, -27.0), (1.095 / 4.46, 1.0 / 4.46));
    }
}
