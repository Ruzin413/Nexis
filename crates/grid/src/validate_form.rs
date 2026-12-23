//! Data validation on screen: its dialog, the drop-down list in a cell, and
//! the messages.

use ed_model::sheet::{Allowed, Bounds, Message, Relation, Severity, Validation};
use gpui::{
    Context, IntoElement, Pixels, Point, SharedString, UniformListScrollHandle, anchored, deferred,
    div, point, prelude::*, px, rgb, uniform_list,
};

use crate::entry::number_edit_text;
use crate::form::{Control, Dialog, Row, checked, choice, chosen, text};
use crate::menu::popup;
use crate::rule_form::{as_formula, show_formula};
use crate::view::{Button, SheetView, short_message, theme};

const ROW: f32 = 24.0;

/// The open drop-down list of the active cell.
pub(crate) struct ListMenu {
    items: Vec<SharedString>,
    pub(crate) chosen: usize,
    /// The lines are what a total row can show.
    pub(crate) totals: bool,
    pos: Point<Pixels>,
    width: Pixels,
    scroll: UniformListScrollHandle,
}

const KINDS: [&str; 8] = [
    "Any value",
    "A list to choose from",
    "Whole number",
    "Any number",
    "Date",
    "Time",
    "Text of a length",
    "What a formula allows",
];
const LIST: usize = 1;
const DATE: usize = 4;
const TIME: usize = 5;
const CUSTOM: usize = 7;

const RELATIONS: [(Relation, &str); 8] = [
    (Relation::Between, "between"),
    (Relation::NotBetween, "not between"),
    (Relation::Equal, "equal to"),
    (Relation::NotEqual, "not equal to"),
    (Relation::Greater, "greater than"),
    (Relation::Less, "less than"),
    (Relation::GreaterOrEqual, "greater than or equal to"),
    (Relation::LessOrEqual, "less than or equal to"),
];

// The places of the controls.
const PAGE: usize = 0;
const KIND: usize = 1;
const RELATION: usize = 2;
const A: usize = 3;
const B: usize = 4;
const ITEMS: usize = 5;
const FORMULA: usize = 6;
const BLANK: usize = 7;
const DROPDOWN: usize = 8;
const PROMPT_TITLE: usize = 9;
const PROMPT: usize = 10;
const CHECKS: usize = 11;
const SEVERITY: usize = 12;
const ERROR_TITLE: usize = 13;
const ERROR: usize = 14;

struct Validate {
    /// The rule the cells had, for what the dialog does not show.
    old: Validation,
}

impl Validate {
    fn controls(&self, view: &SheetView, cx: &mut Context<SheetView>) -> Vec<Control> {
        let v = &self.old;
        let date1904 = view.book.workbook().date1904;
        let (kind, bounds) = match &v.kind {
            Allowed::Any => (0, None),
            Allowed::List(_) => (LIST, None),
            Allowed::Whole(b) => (2, Some(b)),
            Allowed::Decimal(b) => (3, Some(b)),
            Allowed::Date(b) => (DATE, Some(b)),
            Allowed::Time(b) => (TIME, Some(b)),
            Allowed::TextLength(b) => (6, Some(b)),
            Allowed::Custom(_) => (CUSTOM, None),
        };
        let bound = |f: &str| match (kind, f.parse()) {
            (DATE, Ok(n)) => number_edit_text(n, "m/d/yyyy", date1904),
            (TIME, Ok(n)) => number_edit_text(n, "h:mm:ss", date1904),
            _ => show_formula(f),
        };
        let relation = bounds.and_then(|b| RELATIONS.iter().position(|r| r.0 == b.op));
        let a = bounds.map(|b| bound(&b.a)).unwrap_or_default();
        let b = bounds.and_then(|b| b.b.as_deref()).map(bound);
        let items = match &v.kind {
            Allowed::List(f) => show_formula(f),
            _ => String::new(),
        };
        let formula = match &v.kind {
            Allowed::Custom(f) => format!("={f}"),
            _ => String::new(),
        };
        let words = |m: &Option<Message>| {
            let m = m.clone().unwrap_or_default();
            (m.title, m.text)
        };
        let (prompt_title, prompt) = words(&v.prompt);
        let (error_title, error) = words(&v.error);
        let relations: Vec<&str> = RELATIONS.iter().map(|r| r.1).collect();
        vec![
            choice(
                &["What may be entered", "Input message", "Error message"],
                0,
            ),
            choice(&KINDS, kind),
            choice(&relations, relation.unwrap_or(0)),
            view.new_field(&a, "Value or =formula", cx),
            view.new_field(&b.unwrap_or_default(), "Value or =formula", cx),
            view.new_field(&items, "Yes, No or =A1:A9", cx),
            view.new_field(&formula, "=B2>100", cx),
            Control::Check(v.allow_blank),
            Control::Check(v.dropdown),
            view.new_field(&prompt_title, "Title", cx),
            view.new_text(&prompt, "Shown while a cell is selected", cx),
            Control::Check(v.checks),
            choice(
                &[
                    "Stop: refuse the entry",
                    "Warning: ask",
                    "Information: tell",
                ],
                match v.severity {
                    Severity::Stop => 0,
                    Severity::Warning => 1,
                    Severity::Information => 2,
                },
            ),
            view.new_field(&error_title, "Title", cx),
            view.new_text(&error, "Shown when an entry is not allowed", cx),
        ]
    }

    fn read(
        &self,
        view: &SheetView,
        controls: &[Control],
        cx: &Context<SheetView>,
    ) -> Result<Validation, String> {
        let date1904 = view.book.workbook().date1904;
        let at = |i| chosen(controls, i);
        let formula = |i| as_formula(&text(controls, i, cx), date1904);
        let bounds = || {
            let op = RELATIONS[at(RELATION)].0;
            Ok::<_, String>(Bounds {
                op,
                a: formula(A)?,
                b: match op.sign() {
                    Some(_) => None,
                    None => Some(formula(B)?),
                },
            })
        };
        let kind = match at(KIND) {
            0 => Allowed::Any,
            LIST => {
                let typed = text(controls, ITEMS, cx);
                if typed.trim().is_empty() {
                    return Err("Enter the choices, or the cells they are in".into());
                }
                Allowed::List(match typed.trim().strip_prefix('=') {
                    Some(_) => as_formula(&typed, date1904)?,
                    // Even one number is a list of texts.
                    None => format!("\"{}\"", typed.trim().replace('"', "\"\"")),
                })
            }
            2 => Allowed::Whole(bounds()?),
            3 => Allowed::Decimal(bounds()?),
            DATE => Allowed::Date(bounds()?),
            TIME => Allowed::Time(bounds()?),
            6 => Allowed::TextLength(bounds()?),
            _ => {
                let typed = text(controls, FORMULA, cx);
                let typed = typed.trim().trim_start_matches('=');
                if typed.is_empty() {
                    return Err("Enter a formula, such as =B2>100".into());
                }
                Allowed::Custom(as_formula(&format!("={typed}"), date1904)?)
            }
        };
        let message = |title, body| {
            let (title, text) = (text(controls, title, cx), text(controls, body, cx));
            (!title.is_empty() || !text.is_empty()).then_some(Message { title, text })
        };
        Ok(Validation {
            kind,
            allow_blank: checked(controls, BLANK),
            dropdown: checked(controls, DROPDOWN),
            prompt: message(PROMPT_TITLE, PROMPT),
            checks: checked(controls, CHECKS),
            severity: match at(SEVERITY) {
                0 => Severity::Stop,
                1 => Severity::Warning,
                _ => Severity::Information,
            },
            error: message(ERROR_TITLE, ERROR),
            ranges: Vec::new(),
        })
    }
}

impl Dialog for Validate {
    fn title(&self) -> SharedString {
        "What the selected cells take".into()
    }

    fn rows(&self, controls: &[Control]) -> Vec<Row> {
        let at = |i| chosen(controls, i);
        let mut rows = vec![Row::new("Set", [PAGE])];
        match at(PAGE) {
            0 => {
                rows.push(Row::new("Allow", [KIND]));
                match at(KIND) {
                    0 => return rows,
                    LIST => {
                        rows.push(Row::new("Choices", [ITEMS]));
                        rows.push(Row::new("Show the list in the cell", [DROPDOWN]));
                    }
                    CUSTOM => rows.push(Row::new("Is true", [FORMULA])),
                    _ => {
                        rows.push(Row::new("", [RELATION]));
                        rows.push(match RELATIONS[at(RELATION)].0.sign() {
                            Some(_) => Row::new("", [A]),
                            None => Row::new("", [A, B]),
                        });
                    }
                }
                rows.push(Row::new("Blank is fine too", [BLANK]));
            }
            1 => {
                rows.push(Row::new("Title", [PROMPT_TITLE]));
                rows.push(Row::new("Message", [PROMPT]));
            }
            _ => {
                rows.push(Row::new("Check what is entered", [CHECKS]));
                rows.push(Row::new("If not allowed", [SEVERITY]));
                rows.push(Row::new("Title", [ERROR_TITLE]));
                rows.push(Row::new("Message", [ERROR]));
            }
        }
        rows
    }

    fn extras(&self) -> Vec<(&'static str, usize)> {
        vec![("Allow anything", 0)]
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        _: &mut Vec<Control>,
        _: usize,
        cx: &mut Context<SheetView>,
    ) -> bool {
        let ranges = view.rects();
        view.formatting(cx, |book, sheet, _| {
            book.set_validation_on(sheet, &ranges, None)
        });
        true
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let v = self.read(view, controls, cx)?;
        // A rule that allows all and says nothing is none.
        let v = Some(v).filter(|v| v.kind != Allowed::Any || v.prompt.is_some());
        let ranges = view.rects();
        let result = view.book.set_validation_on(view.sheet, &ranges, v);
        result.map_err(|e| short_message(&e))?;
        view.after_book_change(cx);
        Ok(())
    }
}

/// Tells that an entry is not allowed. The cell is still being edited.
struct Refusal {
    message: Message,
    severity: Severity,
}

const KEEP: usize = 0;
const DROP: usize = 1;

impl Dialog for Refusal {
    fn title(&self) -> SharedString {
        match self.message.title.is_empty() {
            true => "This entry is not allowed here".into(),
            false => self.message.title.clone().into(),
        }
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        let text = match self.message.text.is_empty() {
            true => "The cell only takes certain values.",
            false => &self.message.text,
        };
        vec![Row::new(text.to_owned(), [])]
    }

    fn confirm(&self) -> &'static str {
        match self.severity {
            Severity::Information => "Keep it",
            _ => "Change it",
        }
    }

    fn extras(&self) -> Vec<(&'static str, usize)> {
        match self.severity {
            Severity::Stop => vec![("Take it back", DROP)],
            Severity::Warning => vec![("Keep it anyway", KEEP), ("Take it back", DROP)],
            Severity::Information => vec![("Take it back", DROP)],
        }
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        _: &mut Vec<Control>,
        which: usize,
        cx: &mut Context<SheetView>,
    ) -> bool {
        match which {
            KEEP => view.keep_entry(cx),
            _ => view.edit = None,
        }
        true
    }

    fn apply(
        &self,
        view: &mut SheetView,
        _: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        match (self.severity, &mut view.edit) {
            (Severity::Information, _) => view.keep_entry(cx),
            (_, Some(e)) => e.line.select_all(),
            _ => {}
        }
        Ok(())
    }
}

impl SheetView {
    /// Opens the dialog that says what the selected cells take.
    pub fn open_validation(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let old = self.book.validation_at(self.sheet, self.sel.active);
        let old = old.cloned().unwrap_or(Validation {
            allow_blank: true,
            dropdown: true,
            checks: true,
            ..Validation::default()
        });
        let dialog = Validate { old };
        let controls = dialog.controls(self, cx);
        self.open_form(dialog, controls, cx);
    }

    /// Says that `v` does not take the entry. Editing goes on behind it.
    pub(crate) fn refuse(&mut self, v: &Validation, cx: &mut Context<Self>) {
        let dialog = Refusal {
            message: v.error.clone().unwrap_or_default(),
            severity: v.severity,
        };
        self.open_form(dialog, Vec::new(), cx);
    }

    /// Whether the active cell has a list to choose from.
    pub(crate) fn has_list(&self) -> bool {
        if self.total_at_selection().is_some() {
            return true;
        }
        let v = self.book.validation_at(self.sheet, self.sel.active);
        v.is_some_and(|v| v.dropdown && matches!(v.kind, Allowed::List(_)))
    }

    /// Opens the drop-down list of the active cell, or with the list open
    /// closes it.
    pub fn open_list(&mut self, cx: &mut Context<Self>) {
        if self.list.take().is_some() {
            return self.done(cx);
        }
        let active = self.sel.active;
        if self.total_at_selection().is_some() {
            return self.open_totals(cx);
        }
        let Some(items) = self.book.list_at(self.sheet, active) else {
            return self.open_values(cx);
        };
        if !self.finish_edit(cx) {
            return;
        }
        self.show_list(items, cx);
    }

    /// Alt+Down in a cell without a list offers the texts of its column.
    fn open_values(&mut self, cx: &mut Context<Self>) {
        let items = self.book.column_texts(self.sheet, self.sel.active);
        if !items.is_empty() && self.finish_edit(cx) {
            self.show_list(items, cx);
        }
    }

    pub(crate) fn show_list(&mut self, items: Vec<String>, cx: &mut Context<Self>) {
        let layout = self.layout.as_ref();
        let Some(b) = layout.and_then(|l| self.shown_bounds(l, self.sel.active)) else {
            return;
        };
        let now = crate::clip::cell_text(&self.book, self.sheet, self.sel.active);
        self.close_panels();
        let scroll = UniformListScrollHandle::new();
        let chosen = items.iter().position(|i| *i == now).unwrap_or(0);
        scroll.scroll_to_item(chosen, gpui::ScrollStrategy::Center);
        self.list = Some(ListMenu {
            chosen,
            totals: false,
            items: items.into_iter().map(Into::into).collect(),
            pos: b.bottom_left(),
            width: b.size.width.max(px(140.)),
            scroll,
        });
        self.done(cx);
    }

    /// An arrow key in the open list. False when none is open.
    pub(crate) fn list_step(&mut self, down: bool, cx: &mut Context<Self>) -> bool {
        let Some(l) = &mut self.list else {
            return false;
        };
        l.chosen = match down {
            true => (l.chosen + 1).min(l.items.len().saturating_sub(1)),
            false => l.chosen.saturating_sub(1),
        };
        l.scroll
            .scroll_to_item(l.chosen, gpui::ScrollStrategy::Nearest);
        cx.notify();
        true
    }

    /// Enters the chosen line of the open list. False when none is open.
    pub(crate) fn list_choose(&mut self, which: Option<usize>, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.list.take() else {
            return false;
        };
        if l.totals {
            self.choose_total(which.unwrap_or(l.chosen), cx);
        } else if let Some(item) = l.items.get(which.unwrap_or(l.chosen)) {
            let result = self.book.enter(self.sheet, self.sel.active, item);
            self.message = result.err().map(|e| short_message(&e));
            self.after_book_change(cx);
        }
        self.done(cx);
        true
    }

    pub(crate) fn render_list(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let l = self.list.as_ref()?;
        let view = cx.entity();
        let rows = uniform_list("cell-list", l.items.len(), move |range, _, cx| {
            let Some(l) = &view.read(cx).list else {
                return Vec::new();
            };
            let row = |i: usize| {
                let view = view.clone();
                div()
                    .id(("cell-list-item", i))
                    .w_full()
                    .h(px(ROW))
                    .px_2()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .cursor_pointer()
                    .when(i == l.chosen, |d| d.bg(rgb(theme::HEADER_ACTIVE)))
                    .hover(|s| s.bg(rgb(theme::RIBBON)))
                    .child(l.items[i].clone())
                    .on_click(move |_, _, cx| {
                        view.update(cx, |v, cx| {
                            v.list_choose(Some(i), cx);
                        })
                    })
            };
            range.filter(|i| *i < l.items.len()).map(row).collect()
        })
        .track_scroll(&l.scroll)
        .h(px((l.items.len() as f32 * ROW).clamp(ROW, 8.0 * ROW)));
        let body = popup()
            .w(l.width)
            .child(rows)
            .on_mouse_down_out(cx.listener(|v, _, _, cx| {
                v.list = None;
                cx.notify();
            }));
        Some(deferred(anchored().position(l.pos).snap_to_window().child(body)).with_priority(1))
    }

    /// The input message of the active cell.
    pub(crate) fn render_prompt(&self) -> Option<impl IntoElement + use<>> {
        let panel = self.list.is_some() || self.form.is_some() || self.menu.is_some();
        if panel || self.filter_menu.is_some() {
            return None;
        }
        let v = self.book.validation_at(self.sheet, self.sel.active)?;
        let m = v.prompt.clone()?;
        let b = self.shown_bounds(self.layout.as_ref()?, self.sel.active)?;
        let pos = b.bottom_left() + point(px(12.), px(6.));
        Some(card(pos, m.title, m.text))
    }

    /// Where the arrow beside the active cell is drawn.
    pub(crate) fn list_button(&self) -> Option<Button> {
        self.has_list().then_some(Button::List)
    }
}

/// A small yellow card with a bold title.
pub(crate) fn card(pos: Point<Pixels>, title: String, text: String) -> impl IntoElement + use<> {
    let body = card_body(title, text);
    deferred(anchored().position(pos).snap_to_window().child(body))
}

/// The card without a place.
pub(crate) fn card_body(title: String, text: String) -> gpui::Div {
    let title = Some(title).filter(|t| !t.is_empty());
    div()
        .max_w(px(260.))
        .max_h(px(420.))
        .overflow_hidden()
        .px_2()
        .py_1()
        .rounded_sm()
        .border_1()
        .border_color(rgb(0xc8b96a))
        .bg(rgb(0xfffbe6))
        .text_size(px(12.))
        .text_color(rgb(theme::TEXT))
        .shadow_md()
        .children(title.map(|t| {
            div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(SharedString::from(t))
        }))
        .child(SharedString::from(text))
}
