//! The Home tab: letters, the box of a text, and paragraphs.

use ed_editor::rich::LetterCase;
use ed_model::doc::{Align, CharProp, Emu, Highlight};
use ed_model::slides::{OPAQUE, Spacing, TextAnchor};
use ed_slides::home::ParaNumbers;
use ed_slides::select_format::{Inside, ShapeChange};
use ed_ui::actions::{SlideAnchor, SlideHomeCommand as H, SlideHomeState, SlideTextTurn, TextCase};
use ed_ui::dialog::{Dialog, Form, Input, Row};
use gpui::{Context, KeyBinding, Window, actions};

use crate::view::doc_color;

use super::{CONTEXT, EMU_PER_POINT, Grow, Shrink, SlidesView};

actions!(
    slides_home,
    [Subscript, Superscript, ClearLetters, ListShapes]
);

pub(super) fn key_bindings() -> Vec<KeyBinding> {
    let c = Some(CONTEXT);
    vec![
        KeyBinding::new("ctrl-=", Subscript, c),
        KeyBinding::new("ctrl-shift-=", Superscript, c),
        KeyBinding::new("ctrl-+", Superscript, c),
        KeyBinding::new("ctrl-space", ClearLetters, c),
        KeyBinding::new("alt-f10", ListShapes, c),
        KeyBinding::new("ctrl->", Grow, c),
        KeyBinding::new("ctrl-<", Shrink, c),
    ]
}

const HIGHLIGHTS: [Highlight; 16] = [
    Highlight::Yellow,
    Highlight::Green,
    Highlight::Cyan,
    Highlight::Magenta,
    Highlight::Blue,
    Highlight::Red,
    Highlight::DarkBlue,
    Highlight::DarkCyan,
    Highlight::DarkGreen,
    Highlight::DarkMagenta,
    Highlight::DarkRed,
    Highlight::DarkYellow,
    Highlight::DarkGray,
    Highlight::LightGray,
    Highlight::Black,
    Highlight::White,
];

const ALIGNS: [(&str, Align); 5] = [
    ("Left", Align::Left),
    ("Centered", Align::Center),
    ("Right", Align::Right),
    ("Justified", Align::Justify),
    ("Distributed", Align::Distribute),
];
const LINES: [&str; 5] = ["Single", "1.5 lines", "Double", "Multiple", "Exactly"];
const MULTIPLE: usize = 3;
const EXACTLY: usize = 4;
/// Points. The most PowerPoint takes.
const MOST: f64 = 1584.0;

fn emu(points: f64) -> Emu {
    (points * f64::from(EMU_PER_POINT)).round() as Emu
}

fn points(v: Emu) -> f64 {
    v as f64 / f64::from(EMU_PER_POINT)
}

fn letter_case(c: TextCase) -> LetterCase {
    match c {
        TextCase::Sentence => LetterCase::Sentence,
        TextCase::Lower => LetterCase::Lower,
        TextCase::Upper => LetterCase::Upper,
        TextCase::Words => LetterCase::Words,
        TextCase::Swap => LetterCase::Swap,
    }
}

/// What the dialog shows for the space between lines.
fn shown_lines(v: Spacing) -> (usize, f64, f64) {
    match v {
        Spacing::Percent(100_000) => (0, 1.0, 12.0),
        Spacing::Percent(150_000) => (1, 1.5, 12.0),
        Spacing::Percent(200_000) => (2, 2.0, 12.0),
        Spacing::Percent(p) => (MULTIPLE, f64::from(p) / 100_000.0, 12.0),
        Spacing::Points(p) => (EXACTLY, 1.0, f64::from(p) / 100.0),
    }
}

fn read_lines(form: &Form) -> Option<Spacing> {
    let percent = |v: f64| Spacing::Percent((v * 100_000.0).round() as i32);
    Some(match form.chosen("lines")? {
        0 => percent(1.0),
        1 => percent(1.5),
        2 => percent(2.0),
        MULTIPLE => percent(form.number("times")?),
        _ => Spacing::Points((form.number("height")? * 100.0).round() as i32),
    })
}

/// Space before and after paragraphs; that in parts of a line is shown in
/// points of a line of 12.
fn shown_space(v: Spacing) -> f64 {
    match v {
        Spacing::Points(p) => f64::from(p) / 100.0,
        Spacing::Percent(p) => f64::from(p) / 100_000.0 * 12.0,
    }
}

/// Before the text, the kind of first line, and how far it is moved.
fn shown_indents(margin: Emu, indent: Emu) -> (Emu, usize, Emu) {
    match indent {
        0 => (margin, 0, 0),
        1.. => (margin, 1, indent),
        _ => (margin, 2, -indent),
    }
}

/// The numbers in the dialog. What the screen rounds is no change.
fn asked(form: &Form, old: &ParaNumbers) -> Option<ParaNumbers> {
    let mut new = old.clone();
    if let Some((_, a)) = form.chosen("align").and_then(|i| ALIGNS.get(i)) {
        new.align = a.clone();
    }
    let near = |a: f64, b: f64| (a - b).abs() < 0.06;
    let left = form.number("left")?;
    if !near(left, points(old.margin_left)) {
        new.margin_left = emu(left);
    }
    let by = form.number("by").unwrap_or(0.0);
    let indent = match form.chosen("first") {
        Some(1) => by,
        Some(2) => -by,
        _ => 0.0,
    };
    if !near(indent, points(old.indent)) {
        new.indent = emu(indent);
    }
    let space = |id, old: Spacing| {
        let v = form.number(id)?;
        let new = Spacing::Points((v * 100.0).round() as i32);
        Some(if near(v, shown_space(old)) { old } else { new })
    };
    new.before = space("before", old.before)?;
    new.after = space("after", old.after)?;
    new.lines = read_lines(form)?;
    Some(new)
}

impl SlidesView {
    pub(super) fn home_state(&self) -> SlideHomeState {
        let s = self.editor.home_state();
        SlideHomeState {
            text: s.text,
            in_cells: self.editor.current_table().is_some(),
            raised: s.raised,
            highlight: s.highlight,
            letter_spacing: s.letter_spacing,
            anchor: s.text.then(|| match s.anchor {
                Some(TextAnchor::Middle) => SlideAnchor::Middle,
                Some(TextAnchor::Bottom) => SlideAnchor::Bottom,
                _ => SlideAnchor::Top,
            }),
            direction: match s.direction.as_str() {
                "" | "horz" => s.text.then_some(SlideTextTurn::Across),
                "vert" | "eaVert" => Some(SlideTextTurn::Down),
                "vert270" => Some(SlideTextTurn::Up),
                _ => None,
            },
            columns: s.columns,
            look: self.editor.shape_look(),
            can_style: self.editor.can_style(),
        }
    }

    pub(super) fn home_command(&mut self, command: H, window: &mut Window, cx: &mut Context<Self>) {
        let e = &mut self.editor;
        e.end_merge();
        let r = match command {
            H::Case(c) => e.change_case(letter_case(c)),
            H::Clear => e.clear_format(),
            H::Highlight(c) => {
                let known = |rgb: u32| HIGHLIGHTS.into_iter().find(|h| h.rgb() == Some(rgb));
                e.set_highlight(c.and_then(known))
            }
            H::Raise(up) => e.toggle_raised(up),
            H::LetterSpacing(v) => e.set_letter_spacing(v),
            H::Anchor(a) => e.set_text_anchor(match a {
                SlideAnchor::Top => TextAnchor::Top,
                SlideAnchor::Middle => TextAnchor::Middle,
                SlideAnchor::Bottom => TextAnchor::Bottom,
            }),
            H::Direction(d) => e.set_text_direction(match d {
                SlideTextTurn::Across => "horz",
                SlideTextTurn::Down => "vert",
                SlideTextTurn::Up => "vert270",
            }),
            H::Columns(n) => e.set_text_columns(n, None),
            H::SelectAll => {
                e.select_all_shapes();
                Ok(())
            }
            H::SelectionPane => return self.toggle_shapes_pane(window, cx),
            H::Fill(paint) => e.change_shape(
                "fill",
                &ShapeChange::Inside(match doc_color(paint) {
                    Some(c) => Inside::Plain(c, OPAQUE),
                    None => Inside::None,
                }),
            ),
            H::Outline(paint) => e.change_shape("outline", &ShapeChange::Line(doc_color(paint))),
            H::Color(paint) => {
                e.format_chars("Font color", vec![CharProp::Color(doc_color(paint))])
            }
            H::Album => return super::media_album::ask(cx.weak_entity(), window, cx),
            H::Reuse => return self.toggle_reuse_pane(window, cx),
            H::FormatPane => return self.toggle_format_pane(false, window, cx),
            H::SizePane => return self.toggle_format_pane(true, window, cx),
            H::Look(row, column) => e.set_shape_look(row, column),
            H::Step(front) => e.step_shapes(front),
            H::AskLetterSpacing => return self.ask_letter_spacing(window, cx),
            H::AskColumns => return self.ask_columns(window, cx),
            H::AskParagraph => return self.ask_paragraph(window, cx),
        };
        self.report(r, window, cx);
    }

    pub(super) fn subscript(&mut self, _: &Subscript, w: &mut Window, cx: &mut Context<Self>) {
        self.home_command(H::Raise(false), w, cx);
    }
    pub(super) fn superscript(&mut self, _: &Superscript, w: &mut Window, cx: &mut Context<Self>) {
        self.home_command(H::Raise(true), w, cx);
    }
    pub(super) fn list_shapes(&mut self, _: &ListShapes, w: &mut Window, cx: &mut Context<Self>) {
        self.toggle_shapes_pane(w, cx);
    }
    pub(super) fn clear_letters(
        &mut self,
        _: &ClearLetters,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.home_command(H::Clear, w, cx);
    }

    /// Shift+F3 while text is edited.
    pub(super) fn next_case(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let r = self.editor.next_case();
        self.report(r, window, cx);
    }

    fn ask_letter_spacing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = f64::from(self.editor.home_state().letter_spacing) / 100.0;
        let view = cx.entity();
        Dialog::new("Character Spacing")
            .rows([
                Row::new(
                    "Between letters",
                    Input::points("by", now).range(-MOST, MOST).step(0.1),
                ),
                Row::note("0 is as the font has it. Less than 0 moves letters together."),
            ])
            .on_ok(move |form, window, cx| {
                let Some(by) = form.number("by") else {
                    return Err("Give a number of points.".into());
                };
                view.update(cx, |v, cx| {
                    let r = v.editor.set_letter_spacing((by * 100.0).round() as i32);
                    v.report(r, window, cx);
                });
                Ok(())
            })
            .open(window, cx);
    }

    fn ask_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.editor.home_state();
        let view = cx.entity();
        Dialog::new("Columns")
            .rows([
                Row::new(
                    "Number",
                    Input::number("count", f64::from(now.columns.max(1)))
                        .range(1.0, 16.0)
                        .step(1.0),
                ),
                Row::new(
                    "Space between",
                    Input::length("gap", points(now.column_gap)).range(0.0, MOST),
                ),
            ])
            .on_ok(move |form, window, cx| {
                let (Some(count), Some(gap)) = (form.number("count"), form.number("gap")) else {
                    return Err("Give a number of columns and the space between them.".into());
                };
                view.update(cx, |v, cx| {
                    let r = v
                        .editor
                        .set_text_columns(count.round() as u32, Some(emu(gap)));
                    v.report(r, window, cx);
                });
                Ok(())
            })
            .open(window, cx);
    }

    fn ask_paragraph(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(old) = self.editor.para_numbers() else {
            return;
        };
        let (left, first, by) = shown_indents(old.margin_left, old.indent);
        let (lines, times, height) = shown_lines(old.lines);
        let align = ALIGNS.iter().position(|a| a.1 == old.align);
        let space = |id, v| Input::points(id, shown_space(v)).range(0.0, MOST);
        let view = cx.entity();
        Dialog::new("Paragraph")
            .rows([
                Row::new("Text", Input::pick("align", ALIGNS.map(|a| a.0), align)),
                Row::heading("Indent"),
                Row::new(
                    "Before text",
                    Input::length("left", points(left)).range(0.0, 4032.0),
                ),
                Row::of(
                    "First line",
                    [
                        Input::pick("first", ["As the others", "Moved in", "Hanging out"], first)
                            .width(130.),
                        Input::length("by", points(by))
                            .range(0.0, 4032.0)
                            .enabled(|f| matches!(f.chosen("first"), Some(1 | 2))),
                    ],
                ),
                Row::heading("Spacing"),
                Row::new("Before", space("before", old.before)),
                Row::new("After", space("after", old.after)),
                Row::of(
                    "Lines",
                    [
                        Input::pick("lines", LINES, lines).width(130.),
                        Input::number("times", times)
                            .range(0.1, 9.99)
                            .step(0.05)
                            .enabled(|f| f.chosen("lines") == Some(MULTIPLE)),
                    ],
                ),
                Row::new(
                    "Height of a line",
                    Input::points("height", height).range(0.1, MOST),
                )
                .when(|f| f.chosen("lines") == Some(EXACTLY)),
            ])
            .on_change(|form, changed, _, cx| {
                // A usual amount, so that choosing the kind is enough.
                if changed == "first" && form.number("by").unwrap_or(0.0) == 0.0 {
                    form.set_number("by", Some(36.0), cx);
                }
            })
            .on_ok(move |form, window, cx| {
                let Some(new) = asked(form, &old) else {
                    return Err("Some numbers are missing.".into());
                };
                view.update(cx, |v, cx| {
                    let r = v.editor.set_para_numbers(&old, &new);
                    v.report(r, window, cx);
                });
                Ok(())
            })
            .open(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_shown_as_in_powerpoint() {
        assert_eq!(shown_indents(457_200, -228_600), (457_200, 2, 228_600));
        assert_eq!(shown_indents(0, 0), (0, 0, 0));
        assert_eq!(shown_lines(Spacing::Percent(90_000)), (MULTIPLE, 0.9, 12.0));
        assert_eq!(shown_lines(Spacing::Points(2400)), (EXACTLY, 1.0, 24.0));
        assert_eq!(shown_space(Spacing::Points(1000)), 10.0);
    }
}
