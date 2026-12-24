//! Connects the spreadsheet view to the window's buttons and status bar.

mod access;
mod charts;
mod data;
mod diagram;
mod formulas;
mod more;
mod objects;
pub use objects::choose_pictures;
mod page_layout;
mod paste;
mod pivots;
mod proposals;
mod review;
mod screen;
mod spelling;
mod tables;
mod tabs;
mod talks;

use ed_grid::format::general_number;
use ed_grid::{
    Book, BorderEdges, ChartKind, Dir, ListPainter, Merge, RuleStart, SelectionInfo, SheetView,
};
use ed_model::sheet::{Border, BorderLine, DEFAULT_FONT_SIZE, HAlign, Style, VAlign};
use ed_model::sheet_ops::Axis;
use ed_ui::actions::{AutoSum, Bold, Copy, Cut, EditState, Italic, Paste, Percent, Redo, Undo};
use ed_ui::{
    BorderChoice, CellVAlign, ChartChoice, FormatCommand, FormatState, MergeChoice, ParaAlign,
    RuleChoice, SheetCommand, SheetFormat,
};
use gpui::{App, Context, Entity, FocusHandle, Focusable, Window, WindowId, div, prelude::*};

use crate::options::GlyphMode;
use crate::paint::Painter;
use crate::proposed::Press;
use crate::view::AppShaper;
use proposals::{AcceptProposal, LastProposal, NextProposal, RejectProposal};

/// Draws charts the way slides are drawn. Its fonts are loaded for the first
/// chart.
struct ChartPainter {
    shaper: std::cell::OnceCell<AppShaper>,
    painter: Painter,
}

impl ListPainter for ChartPainter {
    fn shaper(&self) -> &dyn ed_text::Shaper {
        self.shaper.get_or_init(crate::shaper)
    }

    fn paint(
        &mut self,
        list: &ed_render::DisplayList,
        origin: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let shaper = self.shaper.get_or_init(crate::shaper);
        self.painter.paint(list, origin, shaper, None, window, cx);
    }

    fn paint_with(
        &mut self,
        list: &ed_render::DisplayList,
        media: &std::collections::BTreeMap<String, ed_model::doc::Media>,
        origin: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let shaper = self.shaper.get_or_init(crate::shaper);
        self.painter
            .paint(list, origin, shaper, Some(media), window, cx);
    }
}

fn chart_kind(kind: ChartChoice) -> ChartKind {
    match kind {
        ChartChoice::Column => ChartKind::Column,
        ChartChoice::Bar => ChartKind::Bar,
        ChartChoice::Line => ChartKind::Line,
        ChartChoice::Pie => ChartKind::Pie,
        ChartChoice::Scatter => ChartKind::Scatter,
    }
}

/// As far as Excel goes.
const MAX_INDENT: u32 = 250;

/// Does what the sheet asks of its window.
pub(crate) fn answer(
    sheet: &Entity<SheetView>,
    event: &ed_grid::SheetEvent,
    window: &mut Window,
    cx: &mut App,
) {
    use ed_grid::SheetEvent as E;
    match event {
        E::ChartGallery => charts::open_gallery(sheet, window, cx),
        E::PlaceSheet => tabs::open_place(sheet, window, cx),
        E::HiddenSheets => tabs::open_hidden(sheet, window, cx),
        E::PasteSpecial => paste::open(sheet, window, cx),
        E::Diagram { fresh } => diagram::open(sheet, *fresh, window, cx),
        E::Review(what) => review::open(sheet, *what, window, cx),
        E::SelectionChanged | E::Changed | E::Proposal(_) => {}
    }
}

pub(crate) fn key_bindings() -> Vec<gpui::KeyBinding> {
    let mut all = diagram::key_bindings();
    all.extend(proposals::key_bindings());
    all
}

/// The sheet, answering the commands the ribbon and title strip send.
pub struct SheetPane {
    sheet: Entity<SheetView>,
    /// The window of the pane; others can show the same sheet.
    window: Option<WindowId>,
    tiles: tables::Tiles,
    pivot_tiles: pivots::Tiles,
    letters: objects::Letters,
}

impl SheetPane {
    pub fn new(cx: &mut Context<Self>) -> Self {
        add_bundled_fonts(cx);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let now = now.map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0));
        if let Some(local) = ed_store::local_time(now) {
            ed_grid::set_local_time(now, &local.date, &local.time);
        }
        let sheet = cx.new(|cx| {
            let mut view = SheetView::new(Book::new(), cx);
            view.set_painter(ChartPainter {
                shaper: std::cell::OnceCell::new(),
                painter: Painter::new(GlyphMode::Atlas),
            });
            view.set_corrector(spelling::corrector());
            view.set_author(&std::env::var("USERNAME").unwrap_or_default());
            view
        });
        Self::of(sheet, cx)
    }

    /// One more pane that shows the same workbook.
    pub fn of(sheet: Entity<SheetView>, cx: &mut Context<Self>) -> Self {
        cx.observe(&sheet, |_, _, cx| cx.notify()).detach();
        Self {
            sheet,
            window: None,
            tiles: tables::Tiles::default(),
            pivot_tiles: pivots::Tiles::default(),
            letters: objects::Letters::default(),
        }
    }

    pub fn in_window(mut self, window: &Window) -> Self {
        self.window = Some(window.window_handle().window_id());
        self
    }

    /// Puts the part of this pane's window into the view, to be read.
    pub fn turn(&self, cx: &mut Context<Self>) {
        if let Some(id) = self.window {
            self.sheet.update(cx, |s, _| s.turn_to(id));
        }
    }

    pub fn turn_back(&self, cx: &mut Context<Self>) {
        self.sheet.update(cx, |s, _| s.back_to_front());
    }

    /// A command comes from the ribbon of this pane's window.
    fn enter(&self, cx: &mut Context<Self>) {
        if let Some(id) = self.window {
            self.sheet.update(cx, |s, cx| s.enter_window(id, cx));
        }
    }

    pub fn view(&self) -> Entity<SheetView> {
        self.sheet.clone()
    }

    pub fn edit_state(&self, cx: &App) -> EditState {
        let info = self.sheet.read(cx).selection_info();
        EditState {
            can_undo: info.can_undo,
            can_redo: info.can_redo,
            has_selection: true,
            words: None,
        }
    }

    /// The active cell's formatting, for the ribbon.
    pub fn format_state(&self, cx: &App) -> SheetFormat {
        let sheet = self.sheet.read(cx);
        let table = tables::state(sheet);
        let pivot = pivots::state(sheet);
        let sheets = &sheet.book().workbook().sheets;
        SheetFormat {
            chosen: objects::state(sheet),
            object_pane: sheet.objects_pane_shows(),
            fancy: self.letters.state(sheet),
            more: more::state(sheet, self.sheet.entity_id(), cx),
            page: page_layout::state(sheet),
            chart: charts::state(sheet),
            view: screen::state(sheet),
            tabs: tabs::state(sheet),
            copied: sheet.has_copied(),
            painting: sheet.is_painting(),
            formulas: formulas::state(sheet),
            look: data::look_state(sheet),
            note: sheet.has_note(),
            table_styles: self.tiles.of(sheet, table.as_ref()),
            table,
            pivot_styles: self.pivot_tiles.of(sheet, pivot.as_ref()),
            pivot,
            has_pivots: sheets.iter().any(|s| !s.pivots.is_empty()),
            ..objects::text_format(sheet)
                .unwrap_or_else(|| ribbon_format(&sheet.selection_info().style))
        }
    }

    /// Shows the selected cells in a font without changing them; `None` ends
    /// that.
    pub fn try_font(&mut self, name: Option<&str>, cx: &mut Context<Self>) {
        let sheet = self.sheet.clone();
        // The text of a drawing keeps its font until one is chosen.
        let name = name.filter(|_| objects::text_format(sheet.read(cx)).is_none());
        sheet.update(cx, |s, cx| s.try_font(name, cx));
    }

    /// Formatting from the buttons the three ribbons share.
    pub fn format(&mut self, command: FormatCommand, cx: &mut Context<Self>) {
        self.enter(cx);
        let sheet = self.sheet.clone();
        if objects::format(&sheet, &command, cx) {
            return;
        }
        sheet.update(cx, |s, cx| {
            s.leave_dialog(cx);
            let now = s.selection_info().style;
            // Without a size of its own a cell has the workbook's.
            let normal = s.book().default_font().1;
            match command {
                FormatCommand::Bold => s.toggle_bold(cx),
                FormatCommand::Italic => s.toggle_italic(cx),
                FormatCommand::Underline => s.format_selection(
                    "Underline",
                    |c| {
                        c.underline = !now.underline;
                        c.underline_kind = Default::default();
                    },
                    cx,
                ),
                FormatCommand::Strike => {
                    s.format_selection("Strikethrough", |c| c.strike = !now.strike, cx)
                }
                FormatCommand::Align(align) => {
                    let align = match align {
                        ParaAlign::Left => HAlign::Left,
                        ParaAlign::Center => HAlign::Center,
                        ParaAlign::Right => HAlign::Right,
                        ParaAlign::Justify => HAlign::Justify,
                    };
                    // Pressed again, the content decides, as in Excel.
                    let on = now.h_align == align;
                    let align = if on { HAlign::General } else { align };
                    s.format_selection("Alignment", |c| c.h_align = align, cx)
                }
                FormatCommand::Size(size) => {
                    s.format_selection("Font size", |c| c.font_size = Some(size.into()), cx)
                }
                FormatCommand::Grow(up) => s.format_selection(
                    "Font size",
                    |c| c.font_size = Some(step_size(c.font_size.unwrap_or(normal), up)),
                    cx,
                ),
                FormatCommand::Font(name) => {
                    s.format_selection("Font", |c| c.font_name = Some(name.clone()), cx)
                }
                FormatCommand::Color(color) => {
                    s.format_selection("Font color", |c| c.font_color = color, cx)
                }
                FormatCommand::Indent(more) => s.format_selection(
                    "Indent",
                    |c| {
                        c.indent = match more {
                            true => (c.indent + 1).min(MAX_INDENT),
                            false => c.indent.saturating_sub(1),
                        };
                        // An indent needs a side to start from.
                        if c.indent > 0 && !matches!(c.h_align, HAlign::Left | HAlign::Right) {
                            c.h_align = HAlign::Left;
                        }
                    },
                    cx,
                ),
                FormatCommand::Highlight(_)
                | FormatCommand::Bullets
                | FormatCommand::Numbers
                | FormatCommand::Style(_)
                | FormatCommand::LineSpacing(_)
                | FormatCommand::ParaSpacing(..) => {}
            }
        });
    }

    /// Commands only the spreadsheet ribbon has.
    pub fn command(&mut self, command: SheetCommand, cx: &mut Context<Self>) {
        self.enter(cx);
        // An open dialog is about other cells than the command. How the sheet
        // shows may change behind it.
        if !matches!(command, SheetCommand::View(_) | SheetCommand::Pivot(_)) {
            self.sheet.update(cx, |s, cx| s.leave_dialog(cx));
        }
        // What has a file of its own does its own work.
        let command = match command {
            SheetCommand::Chart(c) => return charts::run(self, c, cx),
            SheetCommand::Object(c) => return objects::run(self, c, cx),
            SheetCommand::More(c) => return more::run(self, c, cx),
            SheetCommand::View(c) => return screen::run(self, c, cx),
            SheetCommand::Page(c) => return page_layout::run(self, c, cx),
            SheetCommand::Tabs(c) => return tabs::run(self, c, cx),
            SheetCommand::Paste(c) => return paste::run(self, c, cx),
            SheetCommand::Formula(c) => return formulas::run(self, c, cx),
            SheetCommand::Data(c) => return data::run(self, c, cx),
            SheetCommand::Table(c) => return tables::run(self, c, cx),
            SheetCommand::Pivot(c) => return pivots::run(self, c, cx),
            command => command,
        };
        let sheet = self.sheet.clone();
        if sheet.update(cx, |s, cx| objects::on_objects(s, &command, cx)) {
            return;
        }
        sheet.update(cx, |s, cx| match command {
            SheetCommand::VAlign(v) => {
                let v = match v {
                    CellVAlign::Top => VAlign::Top,
                    CellVAlign::Middle => VAlign::Center,
                    CellVAlign::Bottom => VAlign::Bottom,
                };
                s.format_selection("Alignment", |c| c.v_align = v, cx)
            }
            SheetCommand::Wrap => {
                let wrap = !s.selection_info().style.wrap;
                s.format_selection("Wrap text", |c| c.wrap = wrap, cx)
            }
            SheetCommand::Fill(color) => s.format_selection(
                "Fill color",
                |c| (c.fill_color, c.pattern) = (color, None),
                cx,
            ),
            SheetCommand::Borders(choice) => {
                let (edges, line) = border_choice(choice);
                s.set_borders(edges, line, cx)
            }
            SheetCommand::NumberFormat(code) => s.set_number_format(code, cx),
            SheetCommand::Merge(MergeChoice::Center) => s.merge(Merge::Center, cx),
            SheetCommand::Merge(MergeChoice::Across) => s.merge(Merge::Across, cx),
            SheetCommand::Merge(MergeChoice::One) => s.merge(Merge::One, cx),
            SheetCommand::Merge(MergeChoice::Unmerge) => s.unmerge(cx),
            SheetCommand::InsertRows => s.insert_rows(cx),
            SheetCommand::InsertColumns => s.insert_cols(cx),
            SheetCommand::DeleteRows => s.delete_rows(cx),
            SheetCommand::DeleteColumns => s.delete_cols(cx),
            SheetCommand::HideRows => s.set_hidden(Axis::Rows, true, cx),
            SheetCommand::UnhideRows => s.set_hidden(Axis::Rows, false, cx),
            SheetCommand::HideColumns => s.set_hidden(Axis::Cols, true, cx),
            SheetCommand::UnhideColumns => s.set_hidden(Axis::Cols, false, cx),
            SheetCommand::FitRows => s.fit_rows(cx),
            SheetCommand::FreezeHere => s.freeze_at_selection(cx),
            SheetCommand::FreezeTopRow => s.freeze(1, 0, cx),
            SheetCommand::FreezeFirstColumn => s.freeze(0, 1, cx),
            SheetCommand::Unfreeze => s.freeze(0, 0, cx),
            SheetCommand::Sort { descending } => s.sort_by_active(descending, cx),
            SheetCommand::FilterByCell => s.filter_by_active(cx),
            SheetCommand::ClearFilter => s.remove_filter(cx),
            SheetCommand::OpenSort => s.open_sort(cx),
            SheetCommand::ToggleFilter => s.toggle_filter(cx),
            SheetCommand::ReapplyFilter => s.reapply_filter(cx),
            SheetCommand::Find => s.open_find(false, cx),
            SheetCommand::Replace => s.open_find(true, cx),
            SheetCommand::NewRule(rule) => s.open_rule(rule_start(rule), cx),
            SheetCommand::ColorScale(colors) => s.add_scale(colors, cx),
            SheetCommand::DataBars(color) => s.add_bars(color, cx),
            SheetCommand::IconSet(set) => s.add_icons(set, cx),
            SheetCommand::ManageRules => s.open_rules(cx),
            SheetCommand::ClearRules { whole_sheet } => s.clear_rules(whole_sheet, cx),
            SheetCommand::InsertChart(kind) => s.insert_chart(chart_kind(kind), cx),
            SheetCommand::Names => s.open_names(cx),
            SheetCommand::Validation => s.open_validation(cx),
            SheetCommand::EditNote => s.edit_note(cx),
            SheetCommand::DeleteNotes => s.delete_notes(cx),
            SheetCommand::NextNote { back } => s.next_note(back, cx),
            SheetCommand::FillDown => s.fill_into_selection(Dir::Down, cx),
            SheetCommand::FillRight => s.fill_into_selection(Dir::Right, cx),
            SheetCommand::Chart(_)
            | SheetCommand::Object(_)
            | SheetCommand::More(_)
            | SheetCommand::View(_)
            | SheetCommand::Tabs(_)
            | SheetCommand::Paste(_)
            | SheetCommand::Page(_)
            | SheetCommand::Formula(_)
            | SheetCommand::Data(_)
            | SheetCommand::Table(_)
            | SheetCommand::Pivot(_) => {}
        });
    }

    pub fn status(&self, cx: &App) -> String {
        let sheet = self.sheet.read(cx);
        status_text(&sheet.selection_info()) + &formulas::hint(sheet)
    }
}

/// Fonts the app brings that are not installed.
fn add_bundled_fonts(cx: &App) {
    let text = cx.text_system();
    let have = text.all_font_names();
    let missing = ed_text::BUNDLED
        .iter()
        .filter(|f| !f.slanted && !have.iter().any(|n| n == f.family))
        .map(|f| std::borrow::Cow::Borrowed(f.data))
        .collect();
    if let Err(e) = text.add_fonts(missing) {
        eprintln!("the bundled fonts cannot be used in the spreadsheet: {e}");
    }
}

fn ribbon_format(style: &Style) -> SheetFormat {
    let align = match style.h_align {
        HAlign::General => None,
        HAlign::Left => Some(ParaAlign::Left),
        HAlign::Center => Some(ParaAlign::Center),
        HAlign::Right => Some(ParaAlign::Right),
        HAlign::Justify => Some(ParaAlign::Justify),
    };
    SheetFormat {
        text: FormatState {
            bold: style.bold,
            italic: style.italic,
            underline: style.underline,
            strike: style.strike,
            size: Some(style.font_size.unwrap_or(DEFAULT_FONT_SIZE) as f32),
            font: style.font_name.clone(),
            color: style.font_color,
            ..FormatState::default()
        },
        align,
        v_align: match style.v_align {
            VAlign::Top => CellVAlign::Top,
            VAlign::Center => CellVAlign::Middle,
            VAlign::Bottom => CellVAlign::Bottom,
        },
        wrap: style.wrap,
        fill: style.fill_color,
        number_format: style.number_format.clone(),
        ..SheetFormat::default()
    }
}

/// The next size up or down in the ribbon's list; off its ends, one point
/// down to 1, or no further up.
fn step_size(size: f64, up: bool) -> f64 {
    let mut sizes = ed_ui::shell::SIZES.iter().map(|s| f64::from(*s));
    if up {
        sizes.find(|s| *s > size).unwrap_or(size)
    } else {
        sizes
            .rev()
            .find(|s| *s < size)
            .unwrap_or((size - 1.0).max(1.0))
    }
}

fn rule_start(choice: RuleChoice) -> RuleStart {
    match choice {
        RuleChoice::Greater => RuleStart::Greater,
        RuleChoice::Less => RuleStart::Less,
        RuleChoice::Between => RuleStart::Between,
        RuleChoice::Equal => RuleStart::Equal,
        RuleChoice::Text => RuleStart::Text,
        RuleChoice::Dates => RuleStart::Dates,
        RuleChoice::Duplicates => RuleStart::Duplicates,
        RuleChoice::Top => RuleStart::Top,
        RuleChoice::Bottom => RuleStart::Bottom,
        RuleChoice::AboveAverage => RuleStart::AboveAverage,
        RuleChoice::BelowAverage => RuleStart::BelowAverage,
        RuleChoice::Formula => RuleStart::Formula,
    }
}

fn border_choice(choice: BorderChoice) -> (BorderEdges, Option<Border>) {
    let thin = Some(Border::default());
    let thick = Some(Border {
        line: BorderLine::Thick,
        color: None,
    });
    match choice {
        BorderChoice::None => (BorderEdges::All, None),
        BorderChoice::All => (BorderEdges::All, thin),
        BorderChoice::Outside => (BorderEdges::Outside, thin),
        BorderChoice::ThickOutside => (BorderEdges::Outside, thick),
        BorderChoice::Top => (BorderEdges::Top, thin),
        BorderChoice::Bottom => (BorderEdges::Bottom, thin),
        BorderChoice::Left => (BorderEdges::Left, thin),
        BorderChoice::Right => (BorderEdges::Right, thin),
    }
}

/// `Ready`, with average, count and sum when several cells are selected.
fn status_text(info: &SelectionInfo) -> String {
    let mut text = String::from(if info.editing { "Edit" } else { "Ready" });
    if let Some(r) = info.records {
        text += &format!("    {} of {} records found", r.shown, r.all);
    }
    let single = info.ranges.len() < 2 && info.rect.is_cell();
    if single {
        return text;
    }
    let stats = &info.stats;
    let number = |n| general_number(n, 11).unwrap_or_default();
    if let Some(average) = stats.average {
        text += &format!("    Average: {}", number(average));
    }
    if stats.count > 0 {
        text += &format!("    Count: {}", stats.count);
    }
    if stats.numbers > 0 {
        text += &format!("    Sum: {}", number(stats.sum));
    }
    text
}

impl Focusable for SheetPane {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.sheet.focus_handle(cx)
    }
}

impl Render for SheetPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let several = self.sheet.read(cx).window_count() > 1;
        if several {
            self.turn(cx);
            let sheet = self.sheet.clone();
            cx.defer(move |cx| sheet.update(cx, |s, _| s.back_to_front()));
        }
        let watch = several.then(|| ed_grid::windows::watch(self.sheet.clone()));
        macro_rules! forward {
            ($root:expr, $($action:ty => $call:expr),* $(,)?) => {
                $root$(.on_action({
                    let sheet = self.sheet.clone();
                    move |_: &$action, _: &mut Window, cx: &mut App| sheet.update(cx, $call)
                }))*
            };
        }
        forward!(div().size_full().children(watch),
            Undo => |s, cx| s.undo(cx),
            Redo => |s, cx| s.redo(cx),
            Cut => |s, cx| s.cut(cx),
            Copy => |s, cx| s.copy(cx),
            Paste => |s, cx| s.paste(cx),
            Bold => |s, cx| s.toggle_bold(cx),
            Italic => |s, cx| s.toggle_italic(cx),
            Percent => |s, cx| s.set_number_format("0%", cx),
            AutoSum => |s, cx| s.auto_sum(cx),
        )
        .flex()
        .flex_col()
        .on_action(cx.listener(|v, _: &NextProposal, w, cx| v.press(Press::On, w, cx)))
        .on_action(cx.listener(|v, _: &LastProposal, w, cx| v.press(Press::Back, w, cx)))
        .on_action(cx.listener(|v, _: &AcceptProposal, w, cx| v.press(Press::Accept, w, cx)))
        .on_action(cx.listener(|v, _: &RejectProposal, w, cx| v.press(Press::Reject, w, cx)))
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(self.sheet.clone())
                .child(proposals::layer(self.sheet.clone())),
        )
        .children(self.render_proposals(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_grid::{Records, nav::Rect};
    use ed_model::sheet::CellRef;

    #[test]
    fn sizes_step_through_the_list() {
        assert_eq!(step_size(11.0, true), 12.0);
        assert_eq!(step_size(12.0, false), 11.0);
        assert_eq!(step_size(13.0, true), 14.0);
        assert_eq!(step_size(96.0, true), 96.0);
        assert_eq!(step_size(120.0, false), 96.0);
        assert_eq!(step_size(8.0, false), 7.0);
        assert_eq!(step_size(1.0, false), 1.0);
    }

    #[test]
    fn the_ribbon_shows_the_cell_format() {
        let state = ribbon_format(&Style {
            underline: true,
            font_name: Some("Kalimati".into()),
            font_size: Some(14.0),
            h_align: HAlign::Right,
            v_align: VAlign::Center,
            fill_color: Some(0xFFFF00),
            ..Style::default()
        });
        assert!(state.text.underline && !state.text.bold && !state.wrap);
        assert_eq!(state.text.font.as_deref(), Some("Kalimati"));
        assert_eq!(state.text.size, Some(14.0));
        assert_eq!(state.align, Some(ParaAlign::Right));
        assert_eq!(state.v_align, CellVAlign::Middle);
        assert_eq!(state.fill, Some(0xFFFF00));
        assert_eq!(ribbon_format(&Style::default()).align, None);
    }

    #[test]
    fn status_shows_totals_only_for_ranges() {
        let at = |row, col| CellRef { row, col };
        let mut book = Book::new();
        for (row, text) in [(0, "10"), (1, "20"), (2, "note")] {
            book.enter(0, at(row, 0), text).unwrap();
        }
        let info = |rect: Rect| SelectionInfo {
            sheet: 0,
            sheet_name: "Sheet1".into(),
            name: rect.name(),
            active: rect.top_left(),
            rect,
            ranges: vec![rect],
            stats: book.stats(0, rect),
            records: None,
            bold: false,
            italic: false,
            number_format: String::new(),
            style: Style::default(),
            editing: false,
            can_undo: false,
            can_redo: false,
        };
        assert_eq!(status_text(&info(Rect::cell(at(0, 0)))), "Ready");
        let filtered = SelectionInfo {
            records: Some(Records { shown: 1, all: 2 }),
            ..info(Rect::cell(at(0, 0)))
        };
        assert_eq!(status_text(&filtered), "Ready    1 of 2 records found");
        assert_eq!(
            status_text(&info(Rect::spanning(at(0, 0), at(2, 0)))),
            "Ready    Average: 15    Count: 3    Sum: 30"
        );
    }
}
