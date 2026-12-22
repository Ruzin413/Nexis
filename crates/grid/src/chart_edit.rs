//! What the chart dialog can change, on the chart engine's model.

use ed_chart::{
    Axis, AxisKind, Chart, Kind, Legend, LegendPosition, Marker, MarkerSymbol, Plot, PlotKind,
    Series, Stacking, TextSource, TextStyle, Title,
};

use crate::charts::LOOK;

/// The title as it shows.
pub(crate) fn title_of(c: &Chart) -> String {
    let Some(title) = &c.title else {
        return String::new();
    };
    let own = title.text.as_ref().map(|t| t.text.clone());
    let first = c.plots.iter().flat_map(|p| &p.series).next();
    let named = first.and_then(|s| s.name.as_ref()).map(|n| n.text.clone());
    own.or(named).unwrap_or_default()
}

/// How a new title or legend looks.
fn grey_text(c: &Chart, size: f32) -> TextStyle {
    let known = c.axes.first().and_then(|a| a.style.color.clone());
    TextStyle {
        size: Some(size),
        bold: Some(false),
        color: known,
        ..TextStyle::default()
    }
}

fn retitle(old: Option<Title>, text: &str, style: TextStyle) -> Option<Title> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let mut title = old.unwrap_or_else(|| Title {
        style,
        ..Title::default()
    });
    title.text = Some(TextSource {
        formula: None,
        text: text.to_owned(),
    });
    Some(title)
}

/// An empty text takes the title away.
pub(crate) fn set_title(c: &mut Chart, text: &str) {
    let style = grey_text(c, LOOK.text_size * 1.5);
    c.title = retitle(c.title.take(), text, style);
}

pub(crate) fn set_legend(c: &mut Chart, place: Option<LegendPosition>) {
    let style = grey_text(c, LOOK.text_size);
    c.legend = place.map(|position| Legend {
        position,
        layout: Default::default(),
        ..c.legend.take().unwrap_or(Legend {
            style,
            ..Legend::default()
        })
    });
}

/// The axes people can change, by their place in the chart: for names, for
/// values, and the ones on the other side.
pub(crate) fn axes(c: &Chart) -> Vec<(usize, &'static str)> {
    let mut names = 0;
    let mut values = 0;
    let xy = !c.axes.iter().any(|a| a.kind != AxisKind::Value);
    let one = |(i, a): (usize, &Axis)| match a.kind {
        AxisKind::Series => None,
        AxisKind::Value => {
            values += 1;
            let name = match (xy, values) {
                (true, 1) => "X",
                (true, 2) => "Y",
                (false, 1) => "Values",
                _ => "Values, second axis",
            };
            Some((i, name))
        }
        AxisKind::Category | AxisKind::Date => {
            names += 1;
            // The second set of names is the first one again.
            (names == 1).then_some((i, "Names"))
        }
    };
    c.axes.iter().enumerate().filter_map(one).collect()
}

pub(crate) fn axis_title(a: &Axis) -> String {
    let text = a.title.as_ref().and_then(|t| t.text.as_ref());
    text.map(|t| t.text.clone()).unwrap_or_default()
}

pub(crate) fn set_axis_title(c: &mut Chart, axis: usize, text: &str) {
    let style = grey_text(c, LOOK.text_size + 1.0);
    if let Some(a) = c.axes.get_mut(axis) {
        a.title = retitle(a.title.take(), text, style);
    }
}

/// The places of the series, plot and series in it, in their own order.
fn places(c: &Chart) -> Vec<(usize, usize)> {
    let mut all: Vec<(usize, (usize, usize))> = Vec::new();
    for (p, plot) in c.plots.iter().enumerate() {
        let one = plot.series.iter().enumerate();
        all.extend(one.map(|(i, s)| (s.index, (p, i))));
    }
    all.sort();
    all.into_iter().map(|(_, at)| at).collect()
}

pub(crate) fn series(c: &Chart) -> Vec<&Series> {
    let all = places(c).into_iter();
    all.map(|(p, i)| &c.plots[p].series[i]).collect()
}

pub(crate) fn series_mut(c: &mut Chart, n: usize) -> Option<&mut Series> {
    let (p, i) = places(c).get(n).copied()?;
    c.plots.get_mut(p)?.series.get_mut(i)
}

/// Takes a series out. The last one stays.
pub(crate) fn remove_series(c: &mut Chart, n: usize) -> bool {
    let all = places(c);
    let Some(&(p, i)) = all.get(n).filter(|_| all.len() > 1) else {
        return false;
    };
    c.plots[p].series.remove(i);
    c.plots.retain(|p| !p.series.is_empty());
    drop_unused_axes(c);
    true
}

fn drop_unused_axes(c: &mut Chart) {
    let Chart { plots, axes, .. } = c;
    axes.retain(|a| plots.iter().any(|p| p.axes.contains(&a.id)));
}

/// What draws one series of a chart that mixes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum DrawnAs {
    Area,
    Columns,
    Line,
}

/// A series' part in a mixed chart; `second`: on the axis at the right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Share {
    pub second: bool,
    pub drawn: DrawnAs,
}

fn drawn(p: &Plot) -> Option<DrawnAs> {
    match p.kind {
        _ if p.three_d => None,
        PlotKind::Area { .. } => Some(DrawnAs::Area),
        PlotKind::Line { .. } => Some(DrawnAs::Line),
        PlotKind::Bar { horizontal, .. } if !horizontal => Some(DrawnAs::Columns),
        _ => None,
    }
}

/// What draws each series, or `None` for a chart whose series all have to
/// be of one kind.
pub(crate) fn shares(c: &Chart) -> Option<Vec<Share>> {
    let main = &c.plots.first()?.axes;
    let of: Option<Vec<Share>> = c
        .plots
        .iter()
        .map(|p| {
            Some(Share {
                second: p.axes != *main,
                drawn: drawn(p)?,
            })
        })
        .collect();
    let of = of?;
    Some(places(c).into_iter().map(|(p, _)| of[p]).collect())
}

/// Draws each series as `how` says. At least one stays on the main axis.
pub(crate) fn mix(c: &mut Chart, how: &[Share]) {
    let Some(old) = shares(c).filter(|s| s.len() == how.len() && s != how) else {
        return;
    };
    let mut how = how.to_vec();
    if how.iter().all(|h| h.second) {
        how.iter_mut().for_each(|h| h.second = false);
    }
    // Plots and axes of a new chart, for those this one does not have yet.
    let dummy = ed_chart::Table {
        labels: None,
        columns: vec![Default::default(); 2],
    };
    let fresh = Kind::ColumnLineSecond.chart(&dummy, &LOOK);
    let main = c.plots[0].axes.clone();
    let own = c.plots.iter().find(|p| p.axes != main);
    let second = own.map_or_else(|| fresh.plots[1].axes.clone(), |p| p.axes.clone());
    let all: Vec<(Share, Share, Series)> = places(c)
        .into_iter()
        .zip(old.iter().zip(&how))
        .map(|((p, i), (was, now))| (*was, *now, c.plots[p].series[i].clone()))
        .collect();
    let before: Vec<(Share, Plot)> = c
        .plots
        .iter()
        .filter_map(|p| {
            let share = Share {
                second: p.axes != main,
                drawn: drawn(p)?,
            };
            Some((share, p.clone()))
        })
        .collect();
    let mut wanted = how.clone();
    wanted.sort();
    wanted.dedup();
    c.plots = wanted
        .into_iter()
        .map(|share| {
            let same = before.iter().find(|(s, _)| *s == share);
            let like = same.or_else(|| before.iter().find(|(s, _)| s.drawn == share.drawn));
            let mut plot = match (like, share.drawn) {
                (Some((_, p)), _) => p.clone(),
                (None, DrawnAs::Columns) => fresh.plots[0].clone(),
                (None, DrawnAs::Line) => fresh.plots[1].clone(),
                (None, DrawnAs::Area) => {
                    let kind = Kind::Area(Stacking::Beside);
                    kind.chart(&dummy, &LOOK).plots.swap_remove(0)
                }
            };
            plot.axes = if share.second { &second } else { &main }.clone();
            plot.vary_colors = false;
            let here = all.iter().filter(|(_, now, _)| *now == share);
            plot.series = here
                .map(|(was, now, s)| {
                    let mut s = s.clone();
                    if was.drawn != now.drawn {
                        dress(&mut s, now.drawn);
                    }
                    s
                })
                .collect();
            plot
        })
        .collect();
    for a in fresh.axes {
        if second.contains(&a.id) && !c.axes.iter().any(|x| x.id == a.id) {
            c.axes.push(a);
        }
    }
    drop_unused_axes(c);
    // Columns need room at both ends of the axis.
    let columns = how.iter().any(|h| h.drawn == DrawnAs::Columns);
    for a in c.axes.iter_mut().filter(|a| a.kind == AxisKind::Value) {
        a.between = Some(columns || how.iter().all(|h| h.drawn == DrawnAs::Line));
    }
}

/// The looks one kind of drawing has and another does not; the color stays.
fn dress(s: &mut Series, drawn: DrawnAs) {
    use ed_chart::Fill;
    let color = match (&s.shape.fill, &s.shape.line) {
        (Fill::Solid(c), _) | (_, Fill::Solid(c)) => Fill::Solid(c.clone()),
        _ => Fill::Auto,
    };
    s.points.clear();
    s.smooth = false;
    if let Some(l) = &mut s.labels {
        l.position = None;
    }
    let line = drawn == DrawnAs::Line;
    s.marker = line.then(|| Marker {
        symbol: MarkerSymbol::None,
        ..Marker::default()
    });
    s.shape.line_width = line.then_some(2.25);
    (s.shape.fill, s.shape.line) = match line {
        true => (Fill::Auto, color),
        false => (color, Fill::Auto),
    };
}

/// Lets the series of `c` be those of `new`, with the looks they had. What
/// else the chart has, such as titles, stays.
pub(crate) fn take_series(c: &mut Chart, new: Chart) {
    let old: Vec<Series> = series(c).into_iter().cloned().collect();
    // What every series shows, those that are new show too.
    let labels = match old.iter().all(|s| s.labels.is_some()) {
        true => old.first().and_then(|s| s.labels.clone()),
        false => None,
    };
    let dressed = |s: Series| match old.iter().find(|o| o.index == s.index) {
        Some(o) => Series {
            index: s.index,
            name: s.name,
            categories: s.categories,
            values: s.values,
            sizes: s.sizes,
            points: Default::default(),
            point_labels: Default::default(),
            ..o.clone()
        },
        None => Series {
            labels: labels.clone(),
            ..s
        },
    };
    let lone = c.plots.len() == 1;
    let mut left: Vec<Series> = new.plots.into_iter().flat_map(|p| p.series).collect();
    left = left.into_iter().map(dressed).collect();
    if lone {
        c.plots[0].series = left;
        return;
    }
    // The last plot takes what the others had no series for.
    let last = c.plots.len().saturating_sub(1);
    for (i, p) in c.plots.iter_mut().enumerate() {
        let n = if i == last {
            left.len()
        } else {
            p.series.len()
        };
        p.series = left.drain(..n.min(left.len())).collect();
    }
    c.plots.retain(|p| !p.series.is_empty());
    drop_unused_axes(c);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_chart::{Column, Data, Fill, Table};

    fn chart(kind: Kind) -> Chart {
        let column = |n: f64| Column {
            name: Some(TextSource {
                formula: None,
                text: format!("s{n}"),
            }),
            data: Data {
                formula: Some(format!("A{n}")),
                cells: vec![ed_chart::Cell::Number(n)],
                ..Data::default()
            },
        };
        let table = Table {
            labels: None,
            columns: vec![column(1.0), column(2.0), column(3.0)],
        };
        kind.chart(&table, &LOOK)
    }

    fn names(p: &Plot) -> Vec<&str> {
        p.series
            .iter()
            .filter_map(|s| Some(s.name.as_ref()?.text.as_str()))
            .collect()
    }

    #[test]
    fn a_series_becomes_a_line_on_its_own_axis_and_goes_back() {
        let mut c = chart(Kind::Column(Stacking::Stacked));
        let before = c.clone();
        let mut how = shares(&c).unwrap();
        how[1] = Share {
            second: true,
            drawn: DrawnAs::Line,
        };
        mix(&mut c, &how);
        assert_eq!(c.plots.len(), 2);
        assert_eq!(names(&c.plots[0]), ["s1", "s3"]);
        assert_eq!(names(&c.plots[1]), ["s2"]);
        assert!(matches!(c.plots[1].kind, PlotKind::Line { .. }));
        assert_ne!(c.plots[0].axes, c.plots[1].axes);
        assert_eq!(c.axes.len(), 4);
        assert_eq!(shares(&c).unwrap(), how);
        let listed: Vec<_> = axes(&c).into_iter().map(|a| a.1).collect();
        assert_eq!(listed, ["Names", "Values", "Values, second axis"]);
        // In the order they came, wherever they are drawn.
        let all: Vec<_> = series(&c).iter().map(|s| s.index).collect();
        assert_eq!(all, [0, 1, 2]);
        how[1] = how[0];
        mix(&mut c, &how);
        assert_eq!((c.plots.len(), c.axes.len()), (1, 2));
        assert_eq!(names(&c.plots[0]), ["s1", "s2", "s3"]);
        assert_eq!(c.plots[0].kind, before.plots[0].kind);
    }

    #[test]
    fn one_series_always_stays_on_the_main_axis() {
        let mut c = chart(Kind::Line(Stacking::Beside));
        let how: Vec<Share> = shares(&c)
            .unwrap()
            .into_iter()
            .map(|s| Share { second: true, ..s })
            .collect();
        mix(&mut c, &how);
        assert!(shares(&c).unwrap().iter().all(|s| !s.second));
        assert_eq!(shares(&chart(Kind::Pie)), None);
        assert_eq!(shares(&chart(Kind::Bar(Stacking::Beside))), None);
    }

    #[test]
    fn titles_legends_and_series_come_and_go() {
        let mut c = chart(Kind::Column(Stacking::Beside));
        assert_eq!(title_of(&c), "");
        set_title(&mut c, " बिक्री ");
        assert_eq!(title_of(&c), "बिक्री");
        set_title(&mut c, "");
        assert!(c.title.is_none());
        set_legend(&mut c, Some(LegendPosition::Right));
        assert_eq!(c.legend.as_ref().unwrap().position, LegendPosition::Right);
        set_legend(&mut c, None);
        assert!(c.legend.is_none());
        let at = axes(&c)[1].0;
        set_axis_title(&mut c, at, "Rs");
        assert_eq!(axis_title(&c.axes[at]), "Rs");
        assert!(remove_series(&mut c, 0) && remove_series(&mut c, 0));
        assert!(!remove_series(&mut c, 0));
        assert_eq!(names(&c.plots[0]), ["s3"]);
    }

    #[test]
    fn new_cells_keep_the_looks() {
        let mut c = chart(Kind::Column(Stacking::Beside));
        let red = Fill::Solid(ed_chart::ChartColor::fixed(0xFF0000FF));
        series_mut(&mut c, 1).unwrap().shape.fill = red.clone();
        set_title(&mut c, "Mine");
        let mut new = chart(Kind::Column(Stacking::Beside));
        series_mut(&mut new, 1).unwrap().values.formula = Some("B9".into());
        take_series(&mut c, new);
        let s = series(&c)[1];
        assert_eq!(s.values.formula.as_deref(), Some("B9"));
        assert_eq!(s.shape.fill, red);
        assert_eq!(title_of(&c), "Mine");
    }

    #[test]
    fn more_series_show_the_labels_all_had() {
        let mut c = chart(Kind::Column(Stacking::Beside));
        let new = c.clone();
        remove_series(&mut c, 0);
        let value = ed_chart::Labels {
            value: true,
            ..Default::default()
        };
        for i in 0..2 {
            series_mut(&mut c, i).unwrap().labels = Some(value.clone());
        }
        take_series(&mut c, new.clone());
        assert!(series(&c).iter().all(|s| s.labels == Some(value.clone())));
        // With labels on some only, a new one has none.
        remove_series(&mut c, 2);
        series_mut(&mut c, 0).unwrap().labels = None;
        take_series(&mut c, new);
        assert_eq!(series(&c)[2].labels, None);
    }
}
