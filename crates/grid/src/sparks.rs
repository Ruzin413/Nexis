//! Sparklines: the values they show, how they are drawn on the screen and on
//! paper, and changing them.

use std::collections::HashMap;
use std::sync::Arc;

use ed_formula::{Area, CellAddr};
use ed_model::sheet::{
    CellRef, CellValue, Spark, SparkBlanks, SparkEnd, SparkGroup, SparkKind, sparks_fit,
};
use ed_model::sheet::{Sheet, SheetPart};
use ed_render::{Color, DisplayList, Item, PathCmd, Point, Rect as Box2};

use crate::book::{Book, BookError};
use crate::charts::sheet_area;
use crate::nav::Rect;

/// One place along a sparkline.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Dot {
    Value(f64),
    /// Nothing, which parts a line.
    Gap,
    /// Nothing, but a line goes on over it.
    Skip,
}

impl Dot {
    fn value(self) -> Option<f64> {
        match self {
            Dot::Value(v) => Some(v),
            _ => None,
        }
    }
}

/// What a sparkline shows.
#[derive(Clone, Debug, Default, PartialEq)]
struct Series {
    dots: Vec<Dot>,
    /// Where each stands from left to right, 0 to 1; empty if evenly.
    along: Vec<f64>,
    /// The part of the width that one of them has.
    slot: f64,
}

impl Series {
    fn ends(&self) -> Option<(f64, f64)> {
        let mut all = self.dots.iter().filter_map(|d| d.value());
        let first = all.next()?;
        Some(all.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v))))
    }
}

struct Read {
    group: usize,
    areas: Vec<Area>,
    series: Series,
    /// Drawn for a cell this wide and high, at a scale.
    drawn: Option<([f32; 3], Arc<DisplayList>)>,
}

/// The sparklines seen so far.
#[derive(Default)]
pub(crate) struct SparkCache {
    /// The group of each cell, and the place in it, by sheet.
    places: HashMap<usize, HashMap<CellRef, (usize, usize)>>,
    read: HashMap<(usize, CellRef), Read>,
    /// The ends of all values of a group.
    shared: HashMap<(usize, usize), Option<(f64, f64)>>,
}

impl SparkCache {
    pub fn reset(&mut self) {
        *self = SparkCache::default();
    }

    /// Forgets the sparklines that show one of these cells.
    pub fn changed<'a>(&mut self, cells: impl Iterator<Item = &'a CellAddr> + Clone) {
        /// From here on reading them again is less work than looking.
        const MANY: usize = 1_000;
        if self.read.is_empty() {
            return;
        }
        if cells.clone().nth(MANY).is_some() {
            self.read.clear();
            self.shared.clear();
            return;
        }
        let shows = |a: &Area, c: &CellAddr| {
            a.sheet == c.sheet
                && (a.first_row..=a.last_row).contains(&c.row)
                && (a.first_col..=a.last_col).contains(&c.col)
        };
        let shared = &mut self.shared;
        let mut others = Vec::new();
        self.read.retain(|(sheet, _), r| {
            let used = cells.clone().any(|c| r.areas.iter().any(|a| shows(a, c)));
            if used && shared.remove(&(*sheet, r.group)).is_some() {
                others.push((*sheet, r.group));
            }
            !used
        });
        // The others of the group stand on the same axis.
        for ((sheet, _), r) in &mut self.read {
            if others.contains(&(*sheet, r.group)) {
                r.drawn = None;
            }
        }
    }
}

impl Book {
    pub fn sparks(&self, sheet: usize) -> &[SparkGroup] {
        self.sheet(sheet).map_or(&[], |s| &s.sparks)
    }

    /// The group of the sparkline in a cell, and its place there.
    pub fn spark_at(&self, sheet: usize, at: CellRef) -> Option<(usize, usize)> {
        let groups = self.sparks(sheet);
        if groups.is_empty() {
            return None;
        }
        let mut cache = self.spark_cache.borrow_mut();
        let places = cache.places.entry(sheet).or_insert_with(|| {
            let mut places = HashMap::new();
            for (g, group) in groups.iter().enumerate() {
                places.extend(group.sparks.iter().enumerate().map(|(i, s)| (s.at, (g, i))));
            }
            places
        });
        places.get(&at).copied()
    }

    /// The sparkline of a cell drawn `w` by `h` pixels large.
    pub fn sparkline(
        &self,
        sheet: usize,
        at: CellRef,
        w: f32,
        h: f32,
        zoom: f32,
    ) -> Option<Arc<DisplayList>> {
        let (g, i) = self.spark_at(sheet, at)?;
        let group = self.sparks(sheet).get(g)?;
        let size = [w, h, zoom];
        let mut cache = self.spark_cache.borrow_mut();
        let cache = &mut *cache;
        let known = cache.read.get(&(sheet, at)).and_then(|r| r.drawn.as_ref());
        if let Some((s, list)) = known
            && *s == size
        {
            return Some(list.clone());
        }
        let of_all = [group.min, group.max].contains(&SparkEnd::Shared);
        let all = match (of_all, cache.shared.get(&(sheet, g))) {
            (false, _) => None,
            (true, Some(ends)) => *ends,
            (true, None) => {
                let mut all: Option<(f64, f64)> = None;
                for s in &group.sparks {
                    let r = self.read_spark(cache, sheet, g, group, s);
                    all = match (all, r.series.ends()) {
                        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
                        (a, b) => a.or(b),
                    };
                }
                cache.shared.insert((sheet, g), all);
                all
            }
        };
        let read = self.read_spark(cache, sheet, g, group, group.sparks.get(i)?);
        let list = Arc::new(draw(group, &read.series, all, w, h, zoom));
        read.drawn = Some((size, list.clone()));
        Some(list)
    }

    fn read_spark<'c>(
        &self,
        cache: &'c mut SparkCache,
        sheet: usize,
        g: usize,
        group: &SparkGroup,
        s: &Spark,
    ) -> &'c mut Read {
        cache.read.entry((sheet, s.at)).or_insert_with(|| {
            let mut areas = self.chart_areas(sheet, &s.source).unwrap_or_default();
            let mut series = Series::default();
            for a in &areas {
                self.dots(a, group, &mut series.dots);
            }
            series.slot = 1.0 / series.dots.len().max(1) as f64;
            let dates = group.dates.as_ref();
            if let Some(dates) = dates.and_then(|f| self.chart_areas(sheet, f)) {
                let mut days = Vec::new();
                for a in &dates {
                    self.dots(a, group, &mut days);
                }
                by_date(&mut series, &days);
                areas.extend(dates);
            }
            Read {
                group: g,
                areas,
                series,
                drawn: None,
            }
        })
    }

    fn dots(&self, a: &Area, group: &SparkGroup, out: &mut Vec<Dot>) {
        let sheet = a.sheet as usize;
        let Some(s) = self.sheet(sheet) else { return };
        for row in a.first_row..=a.last_row {
            if !group.show_hidden && s.hidden_rows.contains(row) {
                continue;
            }
            for col in a.first_col..=a.last_col {
                if !group.show_hidden && s.hidden_cols.contains(col) {
                    continue;
                }
                out.push(match &*self.value_at(sheet, CellRef { row, col }) {
                    CellValue::Number(n) => Dot::Value(*n),
                    CellValue::Bool(b) => Dot::Value(f64::from(*b)),
                    CellValue::Text(_) => Dot::Value(0.0),
                    CellValue::Error(_) => Dot::Skip,
                    CellValue::Empty => match group.blanks {
                        SparkBlanks::Gap => Dot::Gap,
                        SparkBlanks::Zero => Dot::Value(0.0),
                        SparkBlanks::Joined => Dot::Skip,
                    },
                });
            }
        }
    }

    /// Puts sparklines of the cells in `source` into those of `to`: one for
    /// each row or column of the values, whichever there are as many of as
    /// cells.
    pub fn add_sparks(
        &mut self,
        sheet: usize,
        kind: SparkKind,
        source: (usize, Rect),
        to: Rect,
    ) -> Result<(), BookError> {
        let name = self.sheet(source.0).map(|s| s.name.clone());
        let name = name.unwrap_or_default();
        let sparks = sparks_of(&name, source.1, to)?;
        let mut groups = without(self.sparks(sheet), &[to]);
        groups.push(SparkGroup::new(kind, sparks));
        self.set_sparks("Sparklines", sheet, groups)
    }

    /// The cells that a whole group shows, if they are one range on one
    /// sheet, and the cells it is in.
    pub(crate) fn spark_group_cells(&self, sheet: usize, g: usize) -> Option<(usize, Rect, Rect)> {
        let group = self.sparks(sheet).get(g)?;
        let mut all: Option<(usize, Rect, Rect)> = None;
        for s in &group.sparks {
            let (on, r) = self.cells_named(sheet, &s.source)?;
            let at = Rect::cell(s.at);
            all = Some(match all {
                Some((before, ..)) if before != on => return None,
                Some((_, source, to)) => (on, source.union(&r), to.union(&at)),
                None => (on, r, at),
            });
        }
        all
    }

    /// Lets a group show other cells or be in others; its looks stay.
    pub(crate) fn move_spark_group(
        &mut self,
        sheet: usize,
        g: usize,
        source: (usize, Rect),
        to: Rect,
    ) -> Result<(), BookError> {
        let name = self.sheet(source.0).map(|s| s.name.clone());
        let sparks = sparks_of(&name.unwrap_or_default(), source.1, to)?;
        let mut groups = self.sparks(sheet).to_vec();
        let Some(like) = groups.get(g).cloned() else {
            return Ok(());
        };
        groups.remove(g);
        let mut groups = without(&groups, &[to]);
        groups.push(SparkGroup { sparks, ..like });
        self.set_sparks("Edit sparklines", sheet, groups)
    }

    /// Lets one sparkline show other cells.
    pub(crate) fn set_spark_source(
        &mut self,
        sheet: usize,
        at: CellRef,
        source: (usize, Rect),
    ) -> Result<(), BookError> {
        if source.1.rows() > 1 && source.1.cols() > 1 {
            return Err(BookError::Refused(
                "One sparkline shows one row or one column of values.",
            ));
        }
        let name = self.sheet(source.0).map(|s| s.name.clone());
        let source = spark_area(&name.unwrap_or_default(), source.1);
        let mut groups = self.sparks(sheet).to_vec();
        let all = groups.iter_mut().flat_map(|g| &mut g.sparks);
        for s in all.filter(|s| s.at == at) {
            s.source.clone_from(&source);
        }
        self.set_sparks("Edit sparkline", sheet, groups)
    }

    /// Changes the groups that have sparklines in `ranges`.
    pub fn change_sparks(
        &mut self,
        label: &str,
        sheet: usize,
        ranges: &[Rect],
        f: impl Fn(&mut SparkGroup),
    ) -> Result<(), BookError> {
        let mut groups = self.sparks(sheet).to_vec();
        for g in groups.iter_mut().filter(|g| touches(g, ranges)) {
            f(g);
        }
        self.set_sparks(label, sheet, groups)
    }

    /// Takes the sparklines in `ranges` away, or their whole groups.
    pub fn clear_sparks(
        &mut self,
        sheet: usize,
        ranges: &[Rect],
        groups: bool,
    ) -> Result<(), BookError> {
        let old = self.sparks(sheet);
        let left = match groups {
            true => old
                .iter()
                .filter(|g| !touches(g, ranges))
                .cloned()
                .collect(),
            false => without(old, ranges),
        };
        self.set_sparks("Clear sparklines", sheet, left)
    }

    /// Makes one group of the sparklines in `ranges`, which look like the
    /// one in `like` from then on.
    pub fn group_sparks(
        &mut self,
        sheet: usize,
        ranges: &[Rect],
        like: CellRef,
    ) -> Result<(), BookError> {
        let old = self.sparks(sheet);
        let chosen: Vec<Spark> = inside(old, ranges).cloned().collect();
        let like = self.spark_at(sheet, like).map(|(g, _)| g);
        let like = like.or_else(|| old.iter().position(|g| touches(g, ranges)));
        let Some(like) = like.and_then(|g| old.get(g)).cloned() else {
            return Ok(());
        };
        let mut groups = without(old, ranges);
        groups.push(SparkGroup {
            sparks: chosen,
            ..like
        });
        self.set_sparks("Group sparklines", sheet, groups)
    }

    /// Lets every sparkline in `ranges` have looks and an axis of its own.
    pub fn ungroup_sparks(&mut self, sheet: usize, ranges: &[Rect]) -> Result<(), BookError> {
        let old = self.sparks(sheet);
        let mut groups = without(old, ranges);
        for g in old {
            let own = inside(std::slice::from_ref(g), ranges);
            groups.extend(own.map(|s| SparkGroup {
                sparks: vec![s.clone()],
                ..g.clone()
            }));
        }
        self.set_sparks("Ungroup sparklines", sheet, groups)
    }

    fn set_sparks(
        &mut self,
        label: &str,
        sheet: usize,
        groups: Vec<SparkGroup>,
    ) -> Result<(), BookError> {
        if groups == self.sparks(sheet) {
            return Ok(());
        }
        if !sparks_fit(&groups) {
            return Err(BookError::Refused("Sparklines cannot be made like this."));
        }
        self.set_part(label, sheet, SheetPart::Sparks(groups))
    }

    /// The sparklines after `from` is filled over the rest of `to`; `None`
    /// if there are none to fill.
    pub(crate) fn sparks_filled(
        &self,
        sheet: usize,
        from: Rect,
        to: Rect,
        skip: impl Fn(u32) -> bool,
    ) -> Option<Vec<SparkGroup>> {
        let old = self.sparks(sheet);
        if !old.iter().any(|g| touches(g, &[to])) {
            return None;
        }
        let mut groups = old.to_vec();
        for g in &mut groups {
            let chosen = g.sparks.iter().filter(|s| from.contains(s.at));
            let chosen: Vec<Spark> = chosen.cloned().collect();
            g.sparks
                .retain(|s| from.contains(s.at) || !to.contains(s.at) || skip(s.at.row));
            let steps = |start: u32, end: u32, own: u32, size: u32| {
                let first = start + (own - start % size + size) % size;
                (first..=end).step_by(size as usize)
            };
            for s in chosen {
                let rows = steps(to.top, to.bottom, s.at.row % from.rows(), from.rows());
                for row in rows.filter(|r| !skip(*r)) {
                    for col in steps(to.left, to.right, s.at.col % from.cols(), from.cols()) {
                        let at = CellRef { row, col };
                        if !from.contains(at) {
                            g.sparks.push(moved(&s, at));
                        }
                    }
                }
            }
        }
        groups.retain(|g| !g.sparks.is_empty());
        Some(groups)
    }
}

/// The same sparkline in another cell, for the cells as far from it.
fn moved(s: &Spark, at: CellRef) -> Spark {
    let rows = i64::from(at.row) - i64::from(s.at.row);
    let cols = i64::from(at.col) - i64::from(s.at.col);
    let source = crate::clip::shift_formula(&s.source, rows, cols);
    let gone = source.contains("#REF!");
    Spark {
        at,
        source: if gone { String::new() } else { source },
    }
}

/// Sparklines of a clip: a group with its sparklines in there, and the place
/// of each from the corner.
pub(crate) type Copied = (SparkGroup, Vec<CellRef>);

/// `copied` with its corner at each of `corners`. Cut ones still show the
/// same cells.
pub(crate) fn pasted(
    copied: &Copied,
    corners: impl Iterator<Item = CellRef>,
    area: Rect,
    transpose: bool,
    cut: bool,
) -> SparkGroup {
    let (group, places) = copied;
    let mut sparks = Vec::new();
    for corner in corners {
        for (s, place) in group.sparks.iter().zip(places) {
            let (row, col) = match transpose {
                true => (place.col, place.row),
                false => (place.row, place.col),
            };
            let at = CellRef {
                row: corner.row + row,
                col: corner.col + col,
            };
            if area.contains(at) {
                sparks.push(match cut {
                    true => Spark { at, ..s.clone() },
                    false => moved(s, at),
                });
            }
        }
    }
    SparkGroup {
        sparks,
        ..group.clone()
    }
}

/// The sparklines that `place` has a place for.
pub(crate) fn copied(s: &Sheet, place: impl Fn(CellRef) -> Option<CellRef>) -> Vec<Copied> {
    let mut out = Vec::new();
    for g in &s.sparks {
        let of = g
            .sparks
            .iter()
            .filter_map(|s| Some((s.clone(), place(s.at)?)));
        let (sparks, places): (Vec<_>, Vec<_>) = of.unzip();
        if !sparks.is_empty() {
            let group = SparkGroup {
                sparks,
                ..g.clone()
            };
            out.push((group, places));
        }
    }
    out
}

fn holds(ranges: &[Rect], at: CellRef) -> bool {
    ranges.iter().any(|r| r.contains(at))
}

fn touches(g: &SparkGroup, ranges: &[Rect]) -> bool {
    g.sparks.iter().any(|s| holds(ranges, s.at))
}

fn inside<'a>(groups: &'a [SparkGroup], ranges: &'a [Rect]) -> impl Iterator<Item = &'a Spark> {
    let all = groups.iter().flat_map(|g| &g.sparks);
    all.filter(move |s| holds(ranges, s.at))
}

pub(crate) fn without(groups: &[SparkGroup], ranges: &[Rect]) -> Vec<SparkGroup> {
    let mut out = groups.to_vec();
    for g in &mut out {
        g.sparks.retain(|s| !holds(ranges, s.at));
    }
    out.retain(|g| !g.sparks.is_empty());
    out
}

/// `Sheet1!A1:F1`, as Excel writes it: without `$`.
pub(crate) fn spark_area(sheet: &str, r: Rect) -> String {
    let full = sheet_area(sheet, r);
    match full.rsplit_once('!') {
        Some((sheet, cells)) => format!("{sheet}!{}", cells.replace('$', "")),
        None => full,
    }
}

/// The sparklines of `source` for the cells of `to`.
fn sparks_of(sheet: &str, source: Rect, to: Rect) -> Result<Vec<Spark>, BookError> {
    /// More than anybody looks at, and quick to make.
    const MOST: u32 = 100_000;
    if to.rows() > 1 && to.cols() > 1 {
        return Err(BookError::Refused(
            "Choose one row or one column of cells for the sparklines.",
        ));
    }
    let count = to.rows().max(to.cols());
    if count > MOST {
        return Err(BookError::Refused("These are too many cells at once."));
    }
    let down = to.rows() > 1;
    // Cells below each other suit the rows of the values first.
    let by_rows = match (source.rows() == count, source.cols() == count) {
        _ if count == 1 => None,
        (true, true) => Some(down),
        (true, false) => Some(true),
        (false, true) => Some(false),
        (false, false) => {
            return Err(BookError::Refused(
                "Choose as many cells for the sparklines as the values have rows or columns.",
            ));
        }
    };
    let one = |i: u32| {
        let r = match by_rows {
            None => source,
            Some(true) => Rect {
                top: source.top + i,
                bottom: source.top + i,
                ..source
            },
            Some(false) => Rect {
                left: source.left + i,
                right: source.left + i,
                ..source
            },
        };
        Spark {
            at: CellRef {
                row: to.top + if down { i } else { 0 },
                col: to.left + if down { 0 } else { i },
            },
            source: spark_area(sheet, r),
        }
    };
    Ok((0..count).map(one).collect())
}

/// Puts the values where their dates are; those without one are left out.
fn by_date(series: &mut Series, days: &[Dot]) {
    let mut all: Vec<(f64, Dot)> = days
        .iter()
        .zip(&series.dots)
        .filter_map(|(day, dot)| Some((day.value().filter(|d| d.is_finite())?, *dot)))
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (Some(first), Some(last)) = (all.first(), all.last()) else {
        series.dots.clear();
        return;
    };
    let (first, span) = (first.0, last.0 - first.0);
    let steps = all.windows(2).map(|w| w[1].0 - w[0].0);
    let least = steps.filter(|s| *s > 0.0).fold(f64::INFINITY, f64::min);
    series.slot = match least.is_finite() {
        true => (least / (span + least)).max(0.002),
        false => 1.0,
    };
    let slot = series.slot;
    let place = |day: f64| match span > 0.0 {
        true => slot / 2.0 + (day - first) / span * (1.0 - slot),
        false => 0.5,
    };
    series.along = all.iter().map(|a| place(a.0)).collect();
    series.dots = all.into_iter().map(|a| a.1).collect();
}

/// Points per pixel, the other way round.
const PER_POINT: f32 = 96.0 / 72.0;
/// The room Excel leaves at the sides, and above and below, in points.
const SIDE: f32 = 1.2;
const ABOVE: f32 = 2.3;
/// The part of its place that a column fills.
const FILLED: f64 = 1.0 / 1.4;

fn draw(
    group: &SparkGroup,
    series: &Series,
    all: Option<(f64, f64)>,
    w: f32,
    h: f32,
    zoom: f32,
) -> DisplayList {
    let mut out = DisplayList::default();
    let point = PER_POINT * zoom;
    let (side, above) = ((SIDE * point).min(w / 4.0), (ABOVE * point).min(h / 4.0));
    let (wide, high) = (w - 2.0 * side, h - 2.0 * above);
    let Some(own) = series.ends() else { return out };
    if wide <= 0.0 || high <= 0.0 {
        return out;
    }
    let pick = |end: SparkEnd, own: f64, all: Option<f64>| match end {
        SparkEnd::Own => own,
        SparkEnd::Shared => all.unwrap_or(own),
        SparkEnd::At(v) => v,
    };
    let (mut lo, mut hi) = match group.kind {
        SparkKind::WinLoss => (-1.0, 1.0),
        _ => (
            pick(group.min, own.0, all.map(|a| a.0)),
            pick(group.max, own.1, all.map(|a| a.1)),
        ),
    };
    if hi <= lo {
        // As Excel does with values that are all the same.
        (lo, hi) = match (lo, hi) {
            (0.0, 0.0) => (-1.0, 1.0),
            (l, h) if l == h => (l.min(0.0), h.max(0.0)),
            _ => return out,
        };
    }
    // Halves, so that the largest numbers do not run over.
    let half = hi / 2.0 - lo / 2.0;
    let part = |v: f64| ((hi / 2.0 - v / 2.0) / half).clamp(-20.0, 20.0) as f32;
    let y = |v: f64| above + part(v) * high;
    let count = series.dots.len();
    let x = |i: usize| {
        let along = match series.along.get(i) {
            Some(a) => *a,
            None => (i as f64 + 0.5) / count as f64,
        };
        let along = if group.right_to_left {
            1.0 - along
        } else {
            along
        };
        side + along as f32 * wide
    };
    let color = |c: u32| Color(c << 8 | 0xff);
    if group.axis && lo <= 0.0 && 0.0 <= hi {
        let thick = (0.5 * point).max(1.0);
        out.items.push(Item::Rect {
            rect: Box2::new(side, y(0.0) - thick / 2.0, wide, thick),
            color: color(group.colors.axis),
        });
    }
    let (marks, colors) = (&group.marks, &group.colors);
    let first = series.dots.iter().position(|d| d.value().is_some());
    let last = series.dots.iter().rposition(|d| d.value().is_some());
    // As in Excel the lowest point goes before the highest one.
    let marked = |i: usize, v: f64| {
        let all = [
            (marks.low && v == own.0, colors.low),
            (marks.high && v == own.1, colors.high),
            (marks.first && first == Some(i), colors.first),
            (marks.last && last == Some(i), colors.last),
            (marks.negative && v < 0.0, colors.negative),
        ];
        all.iter().find(|m| m.0).map(|m| m.1)
    };
    let values = series.dots.iter().enumerate();
    let values = values.filter_map(|(i, d)| Some((i, d.value()?)));
    if group.kind == SparkKind::Line {
        let stroke = (group.weight as f32 * point).max(0.5);
        let cmds = outline(series, &x, &y);
        if !cmds.is_empty() {
            out.items.push(Item::Path {
                cmds,
                color: color(colors.series),
                stroke: Some(stroke),
            });
        }
        let half = 0.5 * point + 1.2 * stroke;
        // Marks of all points only where they can be told apart.
        let every = marks.all && count as f32 * half < wide * 2.0;
        for (i, v) in values {
            let c = marked(i, v).or(every.then_some(colors.markers));
            let Some(c) = c else { continue };
            if v < lo || v > hi {
                continue;
            }
            let (x, y) = (x(i), y(v));
            out.items.push(Item::Path {
                cmds: vec![
                    PathCmd::MoveTo(Point::new(x, y - half)),
                    PathCmd::LineTo(Point::new(x + half, y)),
                    PathCmd::LineTo(Point::new(x, y + half)),
                    PathCmd::LineTo(Point::new(x - half, y)),
                    PathCmd::Close,
                ],
                color: color(c),
                stroke: None,
            });
        }
        return out;
    }
    let bar = ((series.slot * FILLED) as f32 * wide).max(0.5);
    let zero = 0.0_f64.clamp(lo, hi);
    // Of many columns at one place only the highest and the lowest show.
    let mut seen: HashMap<(i32, bool), usize> = HashMap::new();
    let crowded = count as f32 > wide * 2.0;
    for (i, v) in values {
        let shown = match group.kind {
            SparkKind::WinLoss if v == 0.0 => continue,
            SparkKind::WinLoss => v.signum(),
            _ if v == 0.0 && lo <= 0.0 && 0.0 <= hi => continue,
            _ => v.clamp(lo, hi),
        };
        let (from, to) = (y(zero), y(shown));
        let up = to < from || to == from && zero == lo;
        let tall = (from - to).abs().max(zoom.min(1.0));
        let item = Item::Rect {
            rect: Box2::new(
                x(i) - bar / 2.0,
                if up { from - tall } else { from },
                bar,
                tall,
            ),
            color: color(marked(i, v).unwrap_or(colors.series)),
        };
        if crowded {
            let place = (x(i) as i32, up);
            if let Some(&at) = seen.get(&place)
                && let Some(Item::Rect { rect, .. }) = out.items.get(at)
            {
                if rect.h < tall {
                    out.items[at] = item;
                }
                continue;
            }
            seen.insert(place, out.items.len());
        }
        out.items.push(item);
    }
    out
}

/// The line through the values. Where many fall on one pixel it goes through
/// the highest and lowest of them.
fn outline(series: &Series, x: &dyn Fn(usize) -> f32, y: &dyn Fn(f64) -> f32) -> Vec<PathCmd> {
    let mut cmds = Vec::new();
    let mut open = false;
    let mut put = |p: Point, open: &mut bool| {
        cmds.push(match *open {
            true => PathCmd::LineTo(p),
            false => PathCmd::MoveTo(p),
        });
        *open = true;
    };
    // The points at the same pixel: first, lowest, highest, last.
    let mut same: Option<[Point; 4]> = None;
    let mut flush = |same: &mut Option<[Point; 4]>, open: &mut bool| {
        let Some([first, low, high, last]) = same.take() else {
            return;
        };
        let mut before = None;
        for p in [first, low, high, last] {
            if before != Some(p) {
                put(p, open);
            }
            before = Some(p);
        }
    };
    for (i, d) in series.dots.iter().enumerate() {
        match d {
            Dot::Skip => {}
            Dot::Gap => {
                flush(&mut same, &mut open);
                open = false;
            }
            Dot::Value(v) => {
                let p = Point::new(x(i), y(*v));
                match &mut same {
                    Some([first, low, high, last]) if first.x.floor() == p.x.floor() => {
                        if p.y > low.y {
                            *low = p;
                        }
                        if p.y < high.y {
                            *high = p;
                        }
                        *last = p;
                    }
                    _ => {
                        flush(&mut same, &mut open);
                        same = Some([p; 4]);
                    }
                }
            }
        }
    }
    flush(&mut same, &mut open);
    cmds
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::sheet::SparkMarks;

    fn series(values: &[f64]) -> Series {
        Series {
            dots: values.iter().map(|v| Dot::Value(*v)).collect(),
            along: Vec::new(),
            slot: 1.0 / values.len() as f64,
        }
    }

    fn group(kind: SparkKind) -> SparkGroup {
        SparkGroup::new(kind, Vec::new())
    }

    /// Color, top and height of the columns, in parts of the room for them.
    fn columns(g: &SparkGroup, values: &[f64]) -> Vec<(u32, f32, f32)> {
        let list = draw(g, &series(values), None, 156.0, 80.0, 1.0);
        let above = ABOVE * PER_POINT;
        let high = 80.0 - 2.0 * above;
        let round = |v: f32| (v / high * 100.0).round() / 100.0;
        let of = |i: &Item| match i {
            Item::Rect { rect, color } => (color.0 >> 8, round(rect.y - above), round(rect.h)),
            other => panic!("{other:?}"),
        };
        list.items.iter().map(of).collect()
    }

    // The numbers in these tests are measured in a PDF of real Excel.
    #[test]
    fn columns_stand_where_excel_puts_them() {
        let blue = 0x37_60_92;
        let g = group(SparkKind::Column);
        let got = columns(&g, &[1.0, 2.0, 3.0, 5.0]);
        let sliver = got[0];
        assert!(sliver.2 < 0.03 && sliver.1 > 0.96, "{sliver:?}");
        assert_eq!(
            got[1..],
            [(blue, 0.75, 0.25), (blue, 0.5, 0.5), (blue, 0.0, 1.0)]
        );
        let got = columns(&g, &[-2.0, 3.0, -1.0, 4.0]);
        let at = [(0.67, 0.33), (0.17, 0.5), (0.67, 0.17), (0.0, 0.67)];
        assert_eq!(got, at.map(|(y, h)| (blue, y, h)));
        // All below zero: they hang from the highest one.
        let got = columns(&g, &[-5.0, -3.0, -1.0, -2.0]);
        assert_eq!((got[0], got[1]), ((blue, 0.0, 1.0), (blue, 0.0, 0.5)));
        assert_eq!(columns(&g, &[3.0, 3.0]), [(blue, 0.0, 1.0); 2]);
        assert_eq!(columns(&g, &[0.0, 0.0]), []);
    }

    #[test]
    fn wins_go_up_and_losses_down() {
        let got = columns(&group(SparkKind::WinLoss), &[-2.0, 3.0, 0.0, 0.1]);
        let red = 0xD0_00_00;
        let blue = 0x37_60_92;
        assert_eq!(got, [(red, 0.5, 0.5), (blue, 0.0, 0.5), (blue, 0.0, 0.5)]);
    }

    #[test]
    fn marks_have_the_order_of_excel() {
        let mut g = group(SparkKind::Column);
        g.marks = SparkMarks {
            high: true,
            low: true,
            first: true,
            last: true,
            negative: true,
            all: false,
        };
        (g.colors.high, g.colors.low) = (1, 2);
        (g.colors.first, g.colors.last, g.colors.negative) = (3, 4, 5);
        let colors = |v: &[f64]| columns(&g, v).iter().map(|c| c.0).collect::<Vec<_>>();
        assert_eq!(colors(&[1.0, 2.0, -1.0, -2.0]), [3, 1, 5, 2]);
        assert_eq!(colors(&[-4.0, 5.0, -1.0, -4.0]), [2, 1, 5, 2]);
        assert_eq!(colors(&[3.0, 3.0, 3.0]), [2, 2, 2]);
    }

    #[test]
    fn gaps_part_a_line_and_errors_do_not() {
        let mut s = series(&[1.0, 2.0, 3.0, 4.0]);
        let starts = |s: &Series| {
            let list = draw(&group(SparkKind::Line), s, None, 100.0, 20.0, 1.0);
            let Some(Item::Path { cmds, .. }) = list.items.first() else {
                panic!("no line");
            };
            let starts = cmds.iter().filter(|c| matches!(c, PathCmd::MoveTo(_)));
            (starts.count(), cmds.len())
        };
        assert_eq!(starts(&s), (1, 4));
        s.dots[1] = Dot::Skip;
        assert_eq!(starts(&s), (1, 3));
        s.dots[1] = Dot::Gap;
        assert_eq!(starts(&s), (2, 3));
    }

    #[test]
    fn many_values_make_few_pieces() {
        let many: Vec<f64> = (0..200_000).map(|i| f64::from(i % 97) - 40.0).collect();
        let s = series(&many);
        for kind in [SparkKind::Line, SparkKind::Column, SparkKind::WinLoss] {
            let list = draw(&group(kind), &s, None, 100.0, 20.0, 1.0);
            let parts = list.items.iter().map(|i| match i {
                Item::Path { cmds, .. } => cmds.len(),
                _ => 1,
            });
            assert!(parts.sum::<usize>() < 500, "{kind:?}");
        }
    }

    #[test]
    fn dates_set_the_distances() {
        let mut s = series(&[1.0, 2.0, 3.0]);
        by_date(
            &mut s,
            &[Dot::Value(10.0), Dot::Value(8.0), Dot::Value(12.0)],
        );
        assert_eq!(s.dots, [2.0, 1.0, 3.0].map(Dot::Value));
        let third = 1.0 / 3.0;
        for (got, want) in s.along.iter().zip([third / 2.0, 0.5, 1.0 - third / 2.0]) {
            assert!((got - want).abs() < 1e-9);
        }
    }

    #[test]
    fn the_largest_numbers_do_no_harm() {
        for kind in [SparkKind::Line, SparkKind::Column, SparkKind::WinLoss] {
            let s = series(&[f64::MAX, f64::MIN, 0.0, f64::MIN_POSITIVE]);
            let list = draw(&group(kind), &s, None, 100.0, 20.0, 1.0);
            for i in &list.items {
                if let Item::Rect { rect, .. } = i {
                    assert!(rect.y.is_finite() && rect.h.is_finite() && rect.h < 30.0);
                }
            }
        }
    }
}
