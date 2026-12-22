//! The rows and columns of a pivot table: which items, subtotals and totals
//! follow each other, and what stands beside and above them.

use std::collections::HashMap;

use super::calc::{Results, Tree};
use super::items::Items;
use super::source::plain_text;
use super::{Out, ShowFn};
use crate::sheet::{CellValue, LineKind, Pivot, PivotAxis, PivotForm, PivotLayout, PivotLine};

/// One row or column of results.
struct Line {
    kind: LineKind,
    node: u32,
    /// The place on the axis of what the line is named after.
    level: usize,
    value: Option<usize>,
    /// Whether it has results.
    shows: bool,
}

struct Axis<'a> {
    pivot: &'a Pivot,
    items: &'a HashMap<usize, Items>,
    tree: &'a Tree,
    levels: Vec<PivotAxis>,
    /// Groups have a row of their own, above their items.
    outline: bool,
    date1904: bool,
    show: ShowFn,
}

impl Axis<'_> {
    fn has_fields(&self) -> bool {
        self.fields_from(0)
    }

    fn fields_from(&self, level: usize) -> bool {
        let deeper = self.levels.iter().skip(level);
        deeper.into_iter().any(|l| *l != PivotAxis::Values)
    }

    fn values_from(&self, level: usize) -> Option<usize> {
        let deeper = self.levels.iter().skip(level);
        Some(level + deeper.into_iter().position(|l| *l == PivotAxis::Values)?)
    }

    fn lines(&self, total: bool) -> Vec<Line> {
        let mut out = Vec::new();
        self.walk(0, 0, None, &mut out);
        if total && self.has_fields() {
            self.per_value(LineKind::GrandTotal, 0, 0, None, &mut out);
        }
        out
    }

    /// A line for `node`, or one for every value if their names are still to
    /// come on this axis.
    fn per_value(
        &self,
        kind: LineKind,
        node: u32,
        level: usize,
        value: Option<usize>,
        out: &mut Vec<Line>,
    ) {
        let values = match self.values_from(level) {
            Some(_) if value.is_none() => (0..self.pivot.values.len()).map(Some).collect(),
            _ => vec![value],
        };
        out.extend(values.into_iter().map(|value| Line {
            kind,
            node,
            level,
            value,
            shows: true,
        }));
    }

    fn walk(&self, node: u32, level: usize, value: Option<usize>, out: &mut Vec<Line>) {
        let last = level + 1 >= self.levels.len();
        let group = |node, value, shows| Line {
            kind: LineKind::Group,
            node,
            level,
            value,
            shows,
        };
        let field = match self.levels.get(level) {
            None => {
                return out.push(Line {
                    kind: LineKind::Item,
                    node,
                    level: level.saturating_sub(1),
                    value,
                    shows: true,
                });
            }
            Some(PivotAxis::Values) => {
                for v in 0..self.pivot.values.len() {
                    if self.outline && !last {
                        out.push(group(node, Some(v), false));
                    }
                    self.walk(node, level + 1, Some(v), out);
                }
                return;
            }
            Some(PivotAxis::Field(f)) => *f,
        };
        let inner = self.fields_from(level + 1);
        let values = self.values_from(level + 1);
        let field = &self.pivot.fields[field];
        for &child in &self.tree.children[node as usize] {
            let folded = inner && !field.collapsed.is_empty() && {
                let item = self.item(child, level);
                field
                    .collapsed
                    .iter()
                    .any(|c| super::items::same_item(c, item))
            };
            if folded {
                if self.outline && values.is_some() {
                    out.push(group(child, value, false));
                }
                let level = values.unwrap_or(level);
                self.per_value(LineKind::Item, child, level, value, out);
                continue;
            }
            let subtotal = field.subtotal && inner;
            let below = subtotal && (!self.outline || values.is_some());
            if self.outline && !last {
                out.push(group(child, value, subtotal && !below));
            }
            self.walk(child, level + 1, value, out);
            if below {
                self.per_value(LineKind::Subtotal, child, level, value, out);
            }
        }
    }

    /// How many fields come before `level`.
    fn depth(&self, level: usize) -> usize {
        let before = self.levels.iter().take(level);
        before.filter(|l| **l != PivotAxis::Values).count()
    }

    fn item(&self, node: u32, level: usize) -> &CellValue {
        let (items, rank) = self.found(self.tree.rank[node as usize], self.depth(level));
        &items.values[rank]
    }

    fn found(&self, rank: u32, depth: usize) -> (&Items, usize) {
        (&self.items[&self.tree.fields[depth]], rank as usize)
    }

    /// What is written for the levels of a line, as far as it goes: an item
    /// with its number format, or the name of a value.
    fn labels(&self, line: &Line) -> Vec<Option<(CellValue, &str)>> {
        let path = self.tree.path(line.node);
        let mut out = Vec::with_capacity(self.levels.len());
        for (level, l) in self.levels.iter().enumerate().take(line.level + 1) {
            out.push(match l {
                PivotAxis::Values => line.value.map(|v| (self.value_name(v), "")),
                PivotAxis::Field(_) => {
                    let depth = self.depth(level);
                    path.get(depth).map(|rank| {
                        let (items, i) = self.found(*rank, depth);
                        (items.labels[i].clone(), items.format.as_str())
                    })
                }
            });
        }
        out
    }

    fn value_name(&self, value: usize) -> CellValue {
        let v = self.pivot.values.get(value);
        CellValue::Text(v.map(|v| v.name.clone()).unwrap_or_default())
    }

    /// The words for a subtotal or a grand total.
    fn total_name(&self, line: &Line) -> String {
        let name = line.value.filter(|_| self.values_from(0).is_some());
        let name = name.map(|v| plain_text(&self.value_name(v)));
        if line.kind == LineKind::GrandTotal {
            let own = self.pivot.total_caption.as_deref();
            let plain = || own.unwrap_or("Grand Total").to_owned();
            return name.map_or_else(plain, |n| format!("Total {n}"));
        }
        let label = self.labels(line).pop().flatten();
        let label = label.map(|(v, format)| match &v {
            CellValue::Number(_) if !format.is_empty() => (self.show)(&v, format, self.date1904),
            v => plain_text(v),
        });
        let label = label.unwrap_or_default();
        let deeper = self.values_from(line.level + 1).is_some();
        match name.filter(|_| deeper) {
            Some(name) => format!("{label} {name}"),
            None => format!("{label} Total"),
        }
    }

    fn describe(&self, line: &Line) -> PivotLine {
        let path = self.tree.path(line.node).into_iter().enumerate();
        // Folded away, the line of a group stands for all of it.
        let folded = line.kind == LineKind::Item && line.level + 1 < self.levels.len();
        PivotLine {
            kind: if folded { LineKind::Group } else { line.kind },
            level: line.level as u32,
            items: path
                .map(|(depth, rank)| {
                    let (items, i) = self.found(rank, depth);
                    items.values[i].clone()
                })
                .collect(),
            value: line.value.unwrap_or(0) as u32,
        }
    }

    fn caption(&self, level: PivotAxis) -> String {
        match level {
            PivotAxis::Values => "Values".to_owned(),
            PivotAxis::Field(f) => self.pivot.fields[f].shown_name().to_owned(),
        }
    }

    /// The labels of the lines, each at its place along the axis and its
    /// level, where a level is only written when it changes.
    fn write(&self, lines: &[Line], mut put: impl FnMut(usize, usize, CellValue, &str)) {
        let mut before: Vec<Option<(CellValue, &str)>> = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            match line.kind {
                LineKind::GrandTotal | LineKind::Subtotal => {
                    let name = CellValue::Text(self.total_name(line));
                    put(i, line.level, name, "");
                }
                LineKind::Group => {
                    if let Some(Some((label, format))) = self.labels(line).pop() {
                        put(i, line.level, label, format);
                    }
                }
                LineKind::Item => {
                    let labels = self.labels(line);
                    let same = labels.iter().zip(&before).take_while(|(a, b)| a == b);
                    // In the outline the groups are written above.
                    let from = match self.outline {
                        true => line.level,
                        false => same.count(),
                    };
                    for (level, label) in labels.iter().enumerate().skip(from) {
                        if let Some((label, format)) = label {
                            put(i, level, label.clone(), format);
                        }
                    }
                    before = labels;
                }
            }
        }
    }
}

/// Fills the cells of a pivot table, counted from its top left corner.
pub(super) fn lay_out(
    pivot: &Pivot,
    items: &HashMap<usize, Items>,
    results: &Results<'_>,
    date1904: bool,
    show: ShowFn,
) -> (PivotLayout, Vec<Out>) {
    let several = pivot.values.len() > 1;
    let levels = |axis: &[PivotAxis]| -> Vec<PivotAxis> {
        let kept = axis.iter().filter(|a| several || **a != PivotAxis::Values);
        kept.copied().collect()
    };
    let axis = |levels, tree, outline| Axis {
        pivot,
        items,
        tree,
        levels,
        outline,
        date1904,
        show,
    };
    let row_levels = levels(&pivot.rows);
    let mut col_levels = levels(&pivot.cols);
    if several
        && !row_levels.contains(&PivotAxis::Values)
        && !col_levels.contains(&PivotAxis::Values)
    {
        col_levels.push(PivotAxis::Values);
    }
    let rows = axis(row_levels, &results.rows, pivot.form != PivotForm::Tabular);
    let cols = axis(col_levels, &results.cols, false);
    let has_values = !pivot.values.is_empty();
    let mut row_lines = rows.lines(pivot.row_total);
    let mut col_lines = cols.lines(pivot.col_total);
    if !has_values && rows.levels.is_empty() {
        row_lines.clear();
    }
    if !has_values && cols.levels.is_empty() {
        col_lines.clear();
    }

    let compact = pivot.form == PivotForm::Compact;
    let one_value = pivot.values.first().filter(|_| !several);
    let header_rows = match cols.has_fields() {
        true => 1 + cols.levels.len(),
        false => 1,
    };
    let header_cols = match rows.levels.len() {
        0 => usize::from(one_value.is_some() && cols.has_fields()),
        _ if compact => 1,
        n => n,
    };

    let mut cells = Vec::new();
    let mut put =
        |row: usize, col: usize, value: CellValue, format: &str, indent: Option<usize>| {
            cells.push(Out {
                row: row as u32,
                col: col as u32,
                value,
                format: format.to_owned(),
                indent: indent.map(|i| i as u32),
            });
        };
    let text = |s: &str| CellValue::Text(s.to_owned());

    // Above the results.
    if cols.has_fields() {
        if let Some(v) = one_value.filter(|_| !rows.levels.is_empty()) {
            put(0, 0, text(&v.name), "", None);
        }
        let width = header_cols + col_lines.len();
        if compact {
            put(
                0,
                header_cols,
                text(pivot.col_caption.as_deref().unwrap_or("Column Labels")),
                "",
                None,
            );
        } else {
            for (i, l) in cols.levels.iter().enumerate() {
                if header_cols + i < width {
                    put(0, header_cols + i, text(&cols.caption(*l)), "", None);
                }
            }
        }
        cols.write(&col_lines, |i, level, label, format| {
            put(1 + level, header_cols + i, label, format, None);
        });
    } else if cols.values_from(0).is_some() {
        cols.write(&col_lines, |i, _, label, _| {
            put(0, header_cols + i, label, "", None)
        });
    } else if let Some(v) = one_value {
        put(0, header_cols, text(&v.name), "", None);
    }

    // Beside them.
    let last = header_rows - 1;
    if compact && !rows.levels.is_empty() {
        let name = match rows.has_fields() {
            true => pivot.row_caption.as_deref().unwrap_or("Row Labels"),
            false => "Values",
        };
        put(last, 0, text(name), "", None);
    } else {
        for (i, l) in rows.levels.iter().enumerate() {
            put(last, i, text(&rows.caption(*l)), "", None);
        }
    }
    rows.write(&row_lines, |i, level, label, format| match compact {
        true => put(header_rows + i, 0, label, format, Some(level)),
        false => put(header_rows + i, level, label, format, None),
    });
    if let Some(v) = one_value.filter(|_| rows.levels.is_empty() && header_cols > 0) {
        put(header_rows, 0, text(&v.name), "", None);
    }

    for (r, row) in row_lines.iter().enumerate().filter(|(_, l)| l.shows) {
        for (c, col) in col_lines.iter().enumerate() {
            let value = row.value.or(col.value).unwrap_or(0);
            if let Some(result) = results.get(row.node, col.node, value) {
                cells.push(Out {
                    row: (header_rows + r) as u32,
                    col: (header_cols + c) as u32,
                    value: result,
                    format: pivot.values[value].format().to_owned(),
                    indent: None,
                });
            }
        }
    }
    let layout = PivotLayout {
        header_rows: header_rows as u32,
        header_cols: header_cols as u32,
        rows: row_lines.iter().map(|l| rows.describe(l)).collect(),
        cols: col_lines.iter().map(|l| cols.describe(l)).collect(),
    };
    (layout, cells)
}
