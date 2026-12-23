//! Insert Function: finding a function by what it does, and filling in its
//! arguments with a line of help for each and the result while typing.

use std::sync::Mutex;

use ed_formula::{
    Expr, FunctionGuide, FunctionKind, Value, argument_at, evaluate_array, function_guide,
    function_guides, parse, search_functions,
};
use ed_model::sheet::CellRef;
use gpui::{
    Context, IntoElement, SharedString, anchored, deferred, div, point, prelude::*, px, rgb,
};

use crate::book::{Book, from_value};
use crate::entry::Entry;
use crate::form::{Control, Dialog, Row, choice, chosen, text};
use crate::format::show;
use crate::nav::Rect;
use crate::rules::Seen;
use crate::view::{Mode, SheetView, Target, short_message, theme};

/// Functions the search shows at once.
const SHOWN: usize = 8;
/// Boxes for arguments; formulas with more are typed.
const BOXES: usize = 30;
const ALL_BOXES: [usize; BOXES] = {
    let mut all = [0; BOXES];
    let mut i = 0;
    while i < BOXES {
        all[i] = i;
        i += 1;
    }
    all
};
const SEARCH: usize = 0;
const KIND: usize = 1;

/// The functions of one kind, for the ribbon.
#[derive(Clone, Debug)]
pub struct FunctionShelf {
    pub name: &'static str,
    /// Name and what it does, by name. Older names are left out.
    pub functions: Vec<(&'static str, &'static str)>,
}

/// The functions chosen last, the newest first. Until some were, those that
/// are needed most.
static RECENT: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
const USUAL: [&str; 10] = [
    "SUM", "AVERAGE", "IF", "COUNT", "MAX", "MIN", "SUMIF", "COUNTIF", "VLOOKUP", "ROUND",
];

pub(crate) fn used_function(name: &str) {
    let Some(guide) = function_guide(name) else {
        return;
    };
    let mut list = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|n| *n != guide.name);
    list.insert(0, guide.name);
    list.truncate(USUAL.len());
}

/// The names of the functions chosen, the newest first, to be kept for the
/// next start.
pub fn chosen_functions() -> Vec<&'static str> {
    RECENT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Brings back what [`chosen_functions`] gave. Unknown names are left out.
pub fn remember_functions<'a>(names: impl DoubleEndedIterator<Item = &'a str>) {
    names.rev().for_each(used_function);
}

/// Ten functions with what they do, those used last first.
pub fn recent_functions() -> Vec<(&'static str, &'static str)> {
    let list = RECENT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let rest = USUAL.into_iter().filter(|n| !list.contains(n));
    let all: Vec<&str> = list.iter().copied().chain(rest).collect();
    let guides = all.into_iter().filter_map(function_guide);
    guides.take(USUAL.len()).map(|g| (g.name, g.help)).collect()
}

/// All functions by kind, in the order Excel has them.
pub fn function_shelves() -> Vec<FunctionShelf> {
    let shelf = |kind: FunctionKind| {
        let of = |g: &&FunctionGuide| g.kind == kind && g.newer.is_none();
        let mut functions: Vec<_> = function_guides()
            .iter()
            .filter(of)
            .map(|g| (g.name, g.help))
            .collect();
        functions.sort();
        FunctionShelf {
            name: kind.name(),
            functions,
        }
    };
    FunctionKind::ALL.into_iter().map(shelf).collect()
}

impl Book {
    /// What a formula would show in a cell, without entering it.
    pub fn try_formula(&self, sheet: usize, at: CellRef, formula: &str) -> Result<String, String> {
        let entry = self.bound(sheet, at, Entry::Formula(formula.to_owned()));
        let entry = entry.map_err(|e| short_message(&e.into()))?;
        let bound = match &entry {
            Entry::Formula(f) => f,
            _ => formula,
        };
        let expr = parse(bound).map_err(|e| e.message.to_string())?;
        let ctx = self.context(sheet, at);
        let all = evaluate_array(&expr, &Seen::of(self), &ctx);
        let first = all.get(0, 0).cloned().unwrap_or(Value::Blank);
        let shown = show(&from_value(first), "", ctx.date1904).text;
        let mut shown = shown.unwrap_or_default();
        if all.rows() > 1 || all.cols() > 1 {
            shown += &format!(" … in {} × {} cells", all.rows(), all.cols());
        }
        Ok(shown)
    }
}

/// Where the function goes: a cell, and what is already typed around it.
#[derive(Clone)]
struct Into {
    sheet: usize,
    at: CellRef,
    before: String,
    after: String,
}

/// Looks for a function.
struct Search {
    into: Into,
    found: Vec<&'static FunctionGuide>,
}

fn kinds() -> Vec<&'static str> {
    let kinds = FunctionKind::ALL.into_iter().map(FunctionKind::name);
    std::iter::once("All kinds").chain(kinds).collect()
}

impl Search {
    fn look(&mut self, controls: &[Control], question: &str) {
        self.found = search_functions(question);
        if let Some(i) = chosen(controls, KIND).checked_sub(1) {
            self.found.retain(|g| g.kind == FunctionKind::ALL[i]);
        }
    }
}

impl Dialog for Search {
    fn title(&self) -> SharedString {
        "Insert Function".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        let mut rows = vec![Row::new("What to do", [SEARCH]), Row::new("Kind", [KIND])];
        let line = |(i, g): (usize, &&FunctionGuide)| Row {
            buttons: vec![("Use", i)],
            ..Row::new(format!("{}  ·  {} {}", g.name, g.help, g.help_nepali), [])
        };
        rows.extend(self.found.iter().take(SHOWN).enumerate().map(line));
        let more = match self.found.len() {
            0 => "Nothing found. Try other words, such as \"add\", \"average\" or \"औसत\".".into(),
            n if n > SHOWN => format!("{} more: type what you want to do", n - SHOWN),
            _ => String::new(),
        };
        if !more.is_empty() {
            rows.push(Row::new(more, []));
        }
        rows
    }

    fn confirm(&self) -> &'static str {
        "Use the first"
    }

    fn beside(&self) -> bool {
        true
    }

    fn preview(
        &mut self,
        _: &mut SheetView,
        controls: &mut Vec<Control>,
        cx: &mut Context<SheetView>,
    ) {
        let question = text(controls, SEARCH, cx);
        self.look(controls, &question);
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        _: &mut Vec<Control>,
        which: usize,
        cx: &mut Context<SheetView>,
    ) -> bool {
        if let Some(g) = self.found.get(which) {
            view.ask_arguments(self.into.clone(), g, &[], cx);
        }
        false
    }

    fn apply(
        &self,
        view: &mut SheetView,
        _: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let first = self.found.first().ok_or("No function was found")?;
        view.ask_arguments(self.into.clone(), first, &[], cx);
        Ok(())
    }
}

/// The arguments of a function.
struct Arguments {
    into: Into,
    guide: &'static FunctionGuide,
    result: String,
}

/// The call, without the arguments left out at its end.
fn call(name: &str, args: &[String]) -> String {
    let given = args.iter().rposition(|a| !a.trim().is_empty());
    let args = &args[..given.map_or(0, |i| i + 1)];
    let args: Vec<&str> = args.iter().map(|a| a.trim()).collect();
    format!("{name}({})", args.join(","))
}

impl Arguments {
    fn call(&self, controls: &[Control], cx: &gpui::App) -> String {
        let args: Vec<_> = (0..controls.len()).map(|i| text(controls, i, cx)).collect();
        call(self.guide.name, &args)
    }

    /// The first argument that is needed and not there.
    fn missing(&self, controls: &[Control], cx: &gpui::App) -> Option<&'static str> {
        let needed = self.guide.arguments.iter().enumerate();
        let mut needed = needed.filter(|(_, a)| !a.optional);
        let empty = |i| text(controls, i, cx).trim().is_empty();
        needed.find(|(i, _)| empty(*i)).map(|(_, a)| a.name)
    }

    fn look(&mut self, view: &SheetView, controls: &[Control], cx: &gpui::App) {
        self.result = match self.missing(controls, cx) {
            Some(name) => format!("Fill in {name} to see the result"),
            None => {
                let (into, call) = (&self.into, self.call(controls, cx));
                match view.book.try_formula(into.sheet, into.at, &call) {
                    Ok(shown) => format!("Result: {shown}"),
                    Err(why) => why,
                }
            }
        };
    }
}

impl Dialog for Arguments {
    fn title(&self) -> SharedString {
        self.guide.signature().into()
    }

    fn rows(&self, controls: &[Control]) -> Vec<Row> {
        let mut rows = vec![
            Row::new(self.guide.help, []),
            Row::new(self.guide.help_nepali, []),
        ];
        rows.extend((0..controls.len()).filter_map(|i| {
            let (name, a) = self.guide.argument(i)?;
            let name = if a.optional {
                name
            } else {
                format!("{name} *")
            };
            Some(Row::new(name, [i]))
        }));
        rows.push(Row::new(self.result.clone(), []));
        rows
    }

    fn extras(&self) -> Vec<(&'static str, usize)> {
        vec![("Other function…", 0)]
    }

    fn beside(&self) -> bool {
        true
    }

    fn ranges(&self) -> &'static [usize] {
        &ALL_BOXES
    }

    fn preview(
        &mut self,
        view: &mut SheetView,
        controls: &mut Vec<Control>,
        cx: &mut Context<SheetView>,
    ) {
        // Another box as soon as the last one is used.
        let last = controls.len().wrapping_sub(1);
        if self.guide.repeats > 0
            && controls.len() < BOXES
            && !text(controls, last, cx).trim().is_empty()
        {
            for i in controls.len()..controls.len() + self.guide.repeats {
                if let Some((_, a)) = self.guide.argument(i) {
                    controls.push(view.new_field("", a.help, cx));
                }
            }
        }
        self.look(view, controls, cx);
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        _: &mut Vec<Control>,
        _: usize,
        cx: &mut Context<SheetView>,
    ) -> bool {
        view.search_function(self.into.clone(), cx);
        false
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        if let Some(name) = self.missing(controls, cx) {
            return Err(format!("{name} is needed"));
        }
        let call = self.call(controls, cx);
        parse(&call).map_err(|e| e.message.to_string())?;
        used_function(self.guide.name);
        let Into {
            sheet,
            at,
            before,
            after,
        } = &self.into;
        if *sheet != view.sheet {
            view.set_sheet(*sheet, cx);
        }
        view.sel.select_rect(Rect::cell(*at));
        view.scroll_to(*at);
        let formula = format!("{before}{call}{after}");
        if before == "=" && after.is_empty() {
            let done = view.book.enter(*sheet, *at, &formula);
            done.map_err(|e| short_message(&e))?;
            view.message = None;
            view.after_book_change(cx);
            return Ok(());
        }
        // The rest of the formula is still being typed.
        view.start_edit(Mode::Edit, Some(&formula), false);
        if let Some(e) = &mut view.edit {
            e.line.move_to(before.len() + call.len());
        }
        Ok(())
    }
}

impl SheetView {
    /// Opens the search for a function, or the arguments of one named here.
    /// In a formula it takes the place of the caret; on a cell with a
    /// function its arguments open for changing.
    pub fn insert_function(&mut self, name: Option<&str>, cx: &mut Context<Self>) {
        let at = self.sel.active;
        let mut into = Into {
            sheet: self.sheet,
            at,
            before: "=".into(),
            after: String::new(),
        };
        let mut old = None;
        match self.edit.take() {
            Some(e) if e.target == Target::Cell(at) && e.line.text.starts_with('=') => {
                let (text, sel) = (&e.line.text, e.line.sel.clone());
                into.before = text[..sel.start.max(1)].to_owned();
                into.after = text[sel.end.max(1)..].to_owned();
            }
            Some(e) if matches!(e.target, Target::Cell(_)) => {}
            edit => {
                self.edit = edit;
                if !self.finish_edit(cx) {
                    return;
                }
                let cell = self.book.cell(self.sheet, at);
                let formula = cell.and_then(|c| c.formula.as_deref());
                if name.is_none()
                    && let Some(Expr::Call { name, args }) = formula.and_then(|f| parse(f).ok())
                {
                    old = function_guide(&name).map(|g| (g, args));
                }
            }
        }
        let named = name.and_then(function_guide);
        match (named, old) {
            (Some(g), _) => self.ask_arguments(into, g, &[], cx),
            (None, Some((g, args))) if args.len() <= BOXES => {
                let args: Vec<String> = args.iter().map(Expr::to_formula).collect();
                self.ask_arguments(into, g, &args, cx);
            }
            _ => self.search_function(into, cx),
        }
    }

    fn search_function(&mut self, into: Into, cx: &mut Context<Self>) {
        let hint = "Such as: add numbers, join text, औसत";
        let controls = vec![self.new_field("", hint, cx), choice(&kinds(), 0)];
        let found = search_functions("");
        self.open_form(Search { into, found }, controls, cx);
    }

    fn ask_arguments(
        &mut self,
        into: Into,
        guide: &'static FunctionGuide,
        args: &[String],
        cx: &mut Context<Self>,
    ) {
        let more = match guide.repeats {
            0 => 0,
            n if args.is_empty() => usize::from(guide.arguments.len() < 2) * n,
            n => n,
        };
        let boxes = guide.arguments.len().max(args.len() + more).min(BOXES);
        let controls: Vec<Control> = (0..boxes)
            .filter_map(|i| {
                let (_, a) = guide.argument(i)?;
                let text = args.get(i).map_or("", String::as_str);
                Some(self.new_field(text, a.help, cx))
            })
            .collect();
        let mut dialog = Arguments {
            into,
            guide,
            result: String::new(),
        };
        dialog.look(self, &controls, cx);
        self.open_form(dialog, controls, cx);
    }

    /// The function being typed and the help for the argument at the caret:
    /// `ROUND(number, num_digits)` and `num_digits: How many decimals`.
    pub fn typing_help(&self) -> Option<(String, String)> {
        let e = self.edit.as_ref()?;
        if !matches!(e.target, Target::Cell(_)) || !e.line.text.starts_with('=') {
            return None;
        }
        let (name, i) = argument_at(&e.line.text, e.line.cursor())?;
        let guide = function_guide(name)?;
        let help = match guide.argument(i) {
            Some((name, a)) => format!("{name}: {}", a.help),
            None if guide.arguments.is_empty() => guide.help.to_owned(),
            None => format!("{} takes no more arguments", guide.name),
        };
        Some((guide.signature(), help))
    }

    /// That help, below the cell.
    pub(crate) fn render_typing_help(&self) -> Option<impl IntoElement + use<>> {
        let (signature, help) = self.typing_help().filter(|_| self.form.is_none())?;
        let cell = self.layout.as_ref()?.cell_bounds(self.sel.active)?;
        let body = div()
            .max_w(px(420.))
            .px_2()
            .py_1()
            .rounded_sm()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .shadow_md()
            .text_size(px(12.))
            .child(div().text_color(rgb(theme::MUTED)).child(signature))
            .child(help);
        let at = cell.bottom_left() + point(px(0.), px(5.));
        let body = anchored().position(at).snap_to_window().child(body);
        Some(deferred(body).with_priority(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_ends_with_the_last_argument_given() {
        let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| (*s).into()).collect() };
        assert_eq!(call("ROUND", &args(&["A1", " 2 "])), "ROUND(A1,2)");
        assert_eq!(call("IF", &args(&["A1>1", "", "3"])), "IF(A1>1,,3)");
        assert_eq!(call("SUM", &args(&["A1:A3", "", ""])), "SUM(A1:A3)");
        assert_eq!(call("TODAY", &[]), "TODAY()");
    }

    #[test]
    fn a_formula_is_tried_without_entering_it() {
        let mut b = Book::new();
        let at = |row, col| CellRef { row, col };
        b.enter(0, at(0, 0), "4").unwrap();
        b.enter(0, at(1, 0), "5").unwrap();
        let try_it = |f| b.try_formula(0, at(0, 3), f);
        assert_eq!(try_it("SUM(A1:A2)").as_deref(), Ok("9"));
        assert_eq!(try_it("1/0").as_deref(), Ok("#DIV/0!"));
        assert_eq!(try_it("SEQUENCE(3,2)").as_deref(), Ok("1 … in 3 × 2 cells"));
        assert!(try_it("SUM(A1").is_err());
        assert!(b.cell(0, at(0, 3)).is_none());
    }

    #[test]
    fn every_kind_has_its_shelf() {
        let shelves = function_shelves();
        assert_eq!(shelves.len(), FunctionKind::ALL.len());
        assert!(shelves.iter().all(|s| s.functions.len() > 5));
        let logical = &shelves[1];
        assert_eq!(logical.name, "Logical");
        assert!(logical.functions.iter().any(|f| f.0 == "IF"));
    }
}
