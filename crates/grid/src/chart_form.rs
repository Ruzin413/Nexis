//! The dialog that changes a chart's type, title and legend. Everything else
//! in the chart stays as its file has it, unless the type changes.

use ed_chart::{Chart, LegendPosition, PlotKind};
use ed_model::sheet::{ChartPart, DrawingKind};
use gpui::{Context, SharedString};

use crate::book::Book;
use crate::charts::{ChartKind, GREY_TEXT, Labels, Parts, escape, new_chart, refs_in, with_refs};
use crate::form::{Control, Dialog, Row, choice, chosen, text};
use crate::view::{SheetView, short_message};

const KINDS: [(ChartKind, &str); 5] = [
    (ChartKind::Column, "Columns"),
    (ChartKind::Bar, "Bars"),
    (ChartKind::Line, "Lines"),
    (ChartKind::Pie, "Pie"),
    (ChartKind::Scatter, "Scatter"),
];

/// A legend's place in the file format, and in words.
const LEGENDS: [(&str, &str); 5] = [
    ("", "None"),
    ("b", "Below"),
    ("r", "On the right"),
    ("t", "Above"),
    ("l", "On the left"),
];

/// What the dialog changes. `None` leaves it as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartEdit {
    pub kind: Option<ChartKind>,
    /// Empty for none.
    pub title: Option<String>,
    /// `b`, `r`, `t` or `l`, or empty for none.
    pub legend: Option<&'static str>,
}

/// The kind of a chart, if it is one that can be made here.
pub(crate) fn kind_of(c: &Chart) -> Option<ChartKind> {
    let [plot] = c.plots.as_slice() else {
        return None;
    };
    match plot.kind {
        PlotKind::Bar { horizontal, .. } if horizontal => Some(ChartKind::Bar),
        PlotKind::Bar { .. } => Some(ChartKind::Column),
        PlotKind::Line { .. } => Some(ChartKind::Line),
        PlotKind::Pie { .. } => Some(ChartKind::Pie),
        PlotKind::Scatter { .. } => Some(ChartKind::Scatter),
        _ => None,
    }
}

/// The title as it shows.
fn title_of(c: &Chart) -> String {
    let Some(title) = &c.title else {
        return String::new();
    };
    let own = title.text.as_ref().map(|t| t.text.clone());
    let first = c.plots.iter().flat_map(|p| &p.series).next();
    let named = first.and_then(|s| s.name.as_ref()).map(|n| n.text.clone());
    own.or(named).unwrap_or_default()
}

fn legend_of(c: &Chart) -> &'static str {
    match c.legend.as_ref().map(|l| l.position) {
        None => "",
        Some(LegendPosition::Bottom) => "b",
        Some(LegendPosition::Top) => "t",
        Some(LegendPosition::Left) => "l",
        Some(_) => "r",
    }
}

/// The element `name` at the start of `text`, blanks aside: where it ends.
fn element(text: &str, name: &str) -> Option<usize> {
    let start = text.len() - text.trim_start().len();
    let rest = text[start..].strip_prefix('<')?.strip_prefix(name)?;
    if !rest.starts_with(['>', '/', ' ', '\n', '\r', '\t']) {
        return None;
    }
    let tag = rest.find('>')?;
    if rest[..tag].ends_with('/') {
        return Some(text.len() - rest.len() + tag + 1);
    }
    let close = format!("</{name}>");
    let end = rest.find(&close)? + close.len();
    Some(text.len() - rest.len() + end)
}

/// The prefix of the chart's names, such as `c:`, and where what is in its
/// `chart` element starts.
fn inside_chart(xml: &str) -> Option<(String, usize)> {
    let mut from = 0;
    while let Some(i) = xml[from..].find('<') {
        let start = from + i + 1;
        let end = start + xml[start..].find('>')?;
        let name = xml[start..end]
            .split_whitespace()
            .next()
            .unwrap_or_default();
        if name == "chart" || name.ends_with(":chart") {
            return Some((name.trim_end_matches("chart").to_owned(), end + 1));
        }
        from = end + 1;
    }
    None
}

fn set_title(xml: &str, title: &str) -> Option<String> {
    let (p, start) = inside_chart(xml)?;
    let mut end = start;
    for name in ["title", "autoTitleDeleted"] {
        end += element(&xml[end..], &format!("{p}{name}")).unwrap_or(0);
    }
    let a = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"";
    let new = match title.is_empty() {
        true => format!("<{p}autoTitleDeleted val=\"1\"/>"),
        false => format!(
            "<{p}title><{p}tx><{p}rich><a:bodyPr {a}/><a:lstStyle {a}/><a:p {a}><a:pPr><a:defRPr sz=\"1400\" b=\"0\">{GREY_TEXT}</a:defRPr></a:pPr><a:r><a:rPr lang=\"en-US\" sz=\"1400\" b=\"0\">{GREY_TEXT}</a:rPr><a:t>{}</a:t></a:r></a:p></{p}rich></{p}tx><{p}overlay val=\"0\"/></{p}title><{p}autoTitleDeleted val=\"0\"/>",
            escape(title)
        ),
    };
    Some(format!("{}{new}{}", &xml[..start], &xml[end..]))
}

fn set_legend(xml: &str, place: &str) -> Option<String> {
    let (p, _) = inside_chart(xml)?;
    let close = format!("</{p}plotArea>");
    let start = xml.find(&close)? + close.len();
    let end = start + element(&xml[start..], &format!("{p}legend")).unwrap_or(0);
    let new = match place.is_empty() {
        true => String::new(),
        false => {
            format!("<{p}legend><{p}legendPos val=\"{place}\"/><{p}overlay val=\"0\"/></{p}legend>")
        }
    };
    Some(format!("{}{new}{}", &xml[..start], &xml[end..]))
}

/// The same series drawn as another kind.
fn as_kind(c: &Chart, kind: ChartKind) -> Option<ChartPart> {
    let all = c.plots.iter().flat_map(|p| &p.series);
    let parts = all.map(|s| {
        let labels = s.categories.as_ref().and_then(|d| {
            let number = |c: &ed_chart::Cell| !matches!(c, ed_chart::Cell::Text(_));
            let kind = match d.levels > 1 {
                true => Labels::Levels,
                false if d.cells.iter().all(number) => Labels::Numbers,
                false => Labels::Texts,
            };
            Some((d.formula.clone()?, kind))
        });
        Some(Parts {
            name: s.name.as_ref().and_then(|n| n.formula.clone()),
            labels,
            values: s.values.formula.clone()?,
        })
    });
    let mut parts: Vec<Parts> = parts.collect::<Option<_>>()?;
    if kind == ChartKind::Pie {
        parts.truncate(1);
    }
    (!parts.is_empty()).then(|| new_chart(kind, &parts))
}

impl Book {
    /// Changes a chart, as one undo step.
    pub fn edit_chart(
        &mut self,
        sheet: usize,
        index: usize,
        edit: &ChartEdit,
    ) -> Result<(), String> {
        let unread = || "This chart cannot be read".to_owned();
        let chart = self.chart(sheet, index).ok_or_else(unread)?;
        let mut list = self.drawings(sheet).to_vec();
        let Some(DrawingKind::Chart(part)) = list.get_mut(index).map(|d| &mut d.kind) else {
            return Err(unread());
        };
        let mut xml = with_refs(&part.xml, &part.refs);
        let mut title = edit.title.clone();
        if let Some(kind) = edit.kind.filter(|k| kind_of(&chart) != Some(*k)) {
            let own = "The values of this chart are not in cells, so its type stays";
            xml = as_kind(&chart, kind).ok_or(own)?.xml.to_string();
            // A title that was typed in stays with the chart.
            let typed = chart.title.as_ref().and_then(|t| t.text.as_ref());
            title = title.or(typed.map(|t| t.text.clone()));
        }
        if let Some(title) = title {
            xml = set_title(&xml, title.trim()).ok_or_else(unread)?;
        }
        if let Some(place) = edit.legend {
            xml = set_legend(&xml, place).ok_or_else(unread)?;
        }
        if ed_chart::read(xml.as_bytes()).is_err() {
            return Err(unread());
        }
        *part = ChartPart {
            refs: refs_in(&xml),
            xml: xml.into(),
        };
        let done = self.set_drawings("Change chart", sheet, list);
        done.map_err(|e| short_message(&e))
    }
}

struct EditChart {
    index: usize,
    kind: usize,
    title: String,
    legend: usize,
}

impl Dialog for EditChart {
    fn title(&self) -> SharedString {
        "Chart".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![
            Row::new("Type", [0]),
            Row::new("Title", [1]),
            Row::new("Legend", [2]),
        ]
    }

    fn extras(&self) -> Vec<(&'static str, usize)> {
        vec![("Delete chart", 0)]
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        _: &mut Vec<Control>,
        _: usize,
        cx: &mut Context<SheetView>,
    ) -> bool {
        view.drawings.picked = Some(self.index);
        view.delete_drawing(cx);
        true
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let (kind, legend) = (chosen(controls, 0), chosen(controls, 2));
        let title = text(controls, 1, cx);
        let edit = ChartEdit {
            kind: KINDS.get(kind).map(|k| k.0).filter(|_| kind != self.kind),
            title: (title != self.title).then_some(title),
            legend: (legend != self.legend).then_some(LEGENDS[legend].0),
        };
        if edit != ChartEdit::default() {
            view.book.edit_chart(view.sheet, self.index, &edit)?;
            view.after_book_change(cx);
        }
        Ok(())
    }
}

impl SheetView {
    /// Opens the dialog for the selected chart.
    pub fn open_chart(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.drawings.picked else {
            return;
        };
        let Some(chart) = self.book.chart(self.sheet, index) else {
            return;
        };
        let kind = kind_of(&chart).and_then(|k| KINDS.iter().position(|x| x.0 == k));
        let mut kinds: Vec<&str> = KINDS.iter().map(|k| k.1).collect();
        if kind.is_none() {
            kinds.push("As it is");
        }
        let kind = kind.unwrap_or(KINDS.len());
        let place = legend_of(&chart);
        let legend = LEGENDS.iter().position(|l| l.0 == place).unwrap_or(0);
        let title = title_of(&chart);
        let legends: Vec<&str> = LEGENDS.iter().map(|l| l.1).collect();
        let controls = vec![
            choice(&kinds, kind),
            self.new_field(&title, "No title", cx),
            choice(&legends, legend),
        ];
        let dialog = EditChart {
            index,
            kind,
            title,
            legend,
        };
        self.open_form(dialog, controls, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_and_legends_are_put_in_their_places() {
        let bare = "<c:chartSpace><c:chart><c:plotArea>x</c:plotArea><c:plotVisOnly/></c:chart></c:chartSpace>";
        let with = set_title(bare, "a & b").unwrap();
        assert!(with.contains("<a:t>a &amp; b</a:t>"));
        assert!(with.contains("</c:title><c:autoTitleDeleted val=\"0\"/><c:plotArea>"));
        assert_eq!(
            set_title(&with, "").unwrap(),
            bare.replace(
                "<c:plotArea>",
                "<c:autoTitleDeleted val=\"1\"/><c:plotArea>"
            )
        );
        let with = set_legend(bare, "r").unwrap();
        assert!(with.contains("</c:plotArea><c:legend><c:legendPos val=\"r\"/>"));
        assert_eq!(set_legend(&with, "").unwrap(), bare);
        assert_eq!(set_title("<c:x>", "a"), None);
    }
}
