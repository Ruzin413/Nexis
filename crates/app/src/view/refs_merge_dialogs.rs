//! What the Mailings tab asks: address, greeting, rules, which column is
//! what, whom to look for, what is wrong, and for whom the letters are.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use ed_model::doc::{
    ADDRESS_PARTS, ADDRESS_SHAPES, GREETINGS, MailMerge, MergeKind, MergeRow, MergeRule, MergeStep,
    MergeTest, Pos, Recipients, RuleKind,
};
use ed_model::doc_ops::MergeProblem;
use ed_ui::dialog::{Dialog, Form, Input, Row};
use ed_ui::names::Named;
use ed_ui::theme::{self, rgb};
use gpui::{Context, IntoElement, SharedString, Window, div, prelude::*, px};

use super::DocumentView;
use super::bar::grouped;
use super::refs_merge::say;
use super::refs_merge_finish::{FinishMail, MailTo};

/// In the order of the drop-down.
pub(super) const TESTS: [(MergeTest, &str); 10] = [
    (MergeTest::Is, "is"),
    (MergeTest::IsNot, "is not"),
    (MergeTest::Contains, "contains"),
    (MergeTest::Lacks, "does not contain"),
    (MergeTest::Filled, "is filled in"),
    (MergeTest::Empty, "is empty"),
    (MergeTest::Less, "is less than"),
    (MergeTest::AtMost, "is at most"),
    (MergeTest::More, "is more than"),
    (MergeTest::AtLeast, "is at least"),
];

/// The words before a name in a greeting, and what it says without one.
const OPENINGS: [(&str, &str); 6] = [
    ("Dear", "Dear Sir or Madam"),
    ("To", "To whom it may concern"),
    ("Hello", "Hello"),
    ("आदरणीय", "आदरणीय महोदय"),
    ("श्री", "महोदय"),
    ("(none)", "Dear Sir or Madam"),
];
const CLOSINGS: [&str; 4] = [",", ":", "!", "(none)"];

/// Lines the check lists; more would not fit.
const LISTED: usize = 200;

/// The address with one of [`ADDRESS_SHAPES`]. Nothing in it is empty:
/// a line without words is left out.
pub(super) fn address_code(shape: usize, company: bool, postal: bool, country: bool) -> String {
    let name = ADDRESS_SHAPES.get(shape).map_or("", |s| s.pattern);
    let mut out = name.to_string();
    if !out.is_empty() && (company || postal) {
        out.push('\n');
    }
    // The end of a line belongs to the part before it, as Word writes it:
    // outside the brackets Word makes a space of it.
    if company {
        out.push_str(if postal {
            "<<_COMPANY_\n>>"
        } else {
            "<<_COMPANY_>>"
        });
    }
    if postal {
        out.push_str("<<_STREET1_\n>><<_STREET2_\n>><<_CITY_>><<, _STATE_>><< _POSTAL_>>");
    }
    if postal && country {
        out.push_str("<<\n_COUNTRY_>>");
    }
    let c = i32::from(country);
    format!("ADDRESSBLOCK \\f \"{out}\" \\l 1033 \\c {c}")
}

fn greeting_code(opening: &str, name: usize, closing: &str, without: &str) -> String {
    let none = |s: &str| s == "(none)";
    let clean = |s: &str| s.replace(['"', '\\', '<', '>'], "");
    let mut out = String::new();
    let shape = GREETINGS.get(name).map_or("", |s| s.pattern);
    let space = if shape.is_empty() { "" } else { " " };
    if !none(opening) {
        out.push_str(&format!("<<_BEFORE_ {}{space}>>", clean(opening.trim())));
    }
    out.push_str(shape);
    if !none(closing) {
        out.push_str(&format!("<<_AFTER_ {closing}>>"));
    }
    let without = clean(without);
    format!("GREETINGLINE \\f \"{out}\" \\l 1033 \\e \"{without}\"")
}

/// What a code says for one person.
struct Sample {
    merge: Arc<MailMerge>,
    data: Arc<Recipients>,
    chosen: Rc<Vec<usize>>,
    at: Cell<usize>,
}

impl Sample {
    fn new(view: &DocumentView) -> Option<Rc<Self>> {
        let merge = view.word()?.mail_merge()?.clone();
        Some(Rc::new(Sample {
            at: Cell::new(merge.at),
            data: view.people()?.clone(),
            chosen: view.chosen_people(),
            merge,
        }))
    }

    fn says(&self, code: &str) -> String {
        let row = MergeRow {
            merge: &self.merge,
            data: &self.data,
            row: self.chosen.get(self.at.get()).copied(),
            record: self.at.get() + 1,
            sequence: 1,
        };
        match row.step(code) {
            Some(MergeStep::Text(text)) => text,
            _ => String::new(),
        }
    }

    /// The box with the words, and arrows to other people.
    fn draw(
        self: &Rc<Self>,
        code: String,
        lines: usize,
        cx: &mut Context<Form>,
    ) -> impl IntoElement + use<> {
        let text = self.says(&code);
        let count = self.chosen.len();
        let go = |id: &'static str, label: &'static str, name: &'static str, to: Option<usize>| {
            let sample = self.clone();
            div()
                .id(id)
                .named(name)
                .px_2()
                .rounded_sm()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .map(|d| match to {
                    Some(to) => d
                        .cursor_pointer()
                        .hover(|d| d.bg(rgb(theme::HOVER)))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            sample.at.set(to);
                            cx.notify();
                        })),
                    None => d.opacity(0.4),
                })
                .child(label)
        };
        let at = self.at.get();
        let back = go(
            "sample-back",
            "\u{2039}",
            "Previous Sample",
            at.checked_sub(1),
        );
        let next = Some(at + 1).filter(|n| *n < count);
        let on = go("sample-next", "\u{203A}", "Next Sample", next);
        let shown: Vec<_> = match text.is_empty() {
            true => vec![
                div()
                    .text_color(rgb(theme::MUTED))
                    .child("Nothing for this person"),
            ],
            false => text
                .split('\n')
                .map(|l| div().truncate().child(l.to_string()))
                .collect(),
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_color(rgb(theme::MUTED))
                    .child(div().flex_1().child(match count {
                        0 => "Nobody is chosen".to_string(),
                        n => format!("Person {} of {}", grouped(at + 1), grouped(n)),
                    }))
                    .child(back)
                    .child(on),
            )
            .child(
                div()
                    .min_h(px(lines as f32 * 20. + 14.))
                    .p_1p5()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .bg(rgb(theme::SURFACE))
                    .children(shown),
            )
    }
}

fn address_of(form: &Form) -> String {
    let shape = match form.is_on("name") {
        true => form.chosen("shape").unwrap_or(0),
        false => ADDRESS_SHAPES.len() - 1,
    };
    let (company, postal) = (form.is_on("company"), form.is_on("postal"));
    address_code(shape, company, postal, form.is_on("country"))
}

fn greeting_of(form: &Form) -> String {
    let opening = form.chosen("opening").and_then(|i| OPENINGS.get(i));
    let closing = form.chosen("closing").and_then(|i| CLOSINGS.get(i));
    greeting_code(
        opening.map_or("Dear", |o| o.0),
        form.chosen("shape").unwrap_or(0),
        closing.unwrap_or(&","),
        form.text("without").trim(),
    )
}

impl DocumentView {
    pub(super) fn ask_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sample) = Sample::new(self) else {
            return;
        };
        let view = cx.entity();
        let matching = view.clone();
        // The last shape is no name: there is a check mark for that.
        let shapes = ADDRESS_SHAPES.iter().map(|s| s.example);
        let shapes: Vec<&str> = shapes.take(ADDRESS_SHAPES.len() - 1).collect();
        Dialog::new("Address Block")
            .width(460.)
            .rows([
                Row::wide(Input::check("name", "Name, such as", true)),
                Row::wide(Input::pick("shape", shapes, 0).enabled(|f| f.is_on("name"))),
                Row::wide(Input::check("company", "Company", true)),
                Row::wide(Input::check("postal", "Street, city and postal code", true)),
                Row::wide(Input::check("country", "Country", true).enabled(|f| f.is_on("postal"))),
                Row::wide(Input::own(move |form, _, cx| {
                    sample.draw(address_of(form), 5, cx)
                })),
            ])
            .button("Match Fields...", move |_, window, cx| {
                let view = matching.clone();
                window.defer(cx, move |window, cx| {
                    view.update(cx, |v, cx| v.ask_match(window, cx));
                });
            })
            .confirm("Insert")
            .on_ok(move |form, window, cx| {
                if !(form.is_on("name") || form.is_on("company") || form.is_on("postal")) {
                    return Err("Choose what the address has.".into());
                }
                let code = address_of(form);
                view.update(cx, |v, cx| {
                    v.put_merge_field("Address block", &code, window, cx);
                });
                Ok(())
            })
            .open(window, cx);
    }

    pub(super) fn ask_greeting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sample) = Sample::new(self) else {
            return;
        };
        let view = cx.entity();
        let opening = if self.shows_devanagari() { 3 } else { 0 };
        let without = |i: usize| match OPENINGS.get(i) {
            Some((_, w)) => format!("{w},"),
            None => String::new(),
        };
        let shape = self.usual_greeting();
        Dialog::new("Greeting Line")
            .width(460.)
            .rows([
                Row::of(
                    "Greeting",
                    [
                        Input::pick("opening", OPENINGS.map(|o| o.0), opening).width(104.),
                        Input::pick("shape", GREETINGS.each_ref().map(|g| g.example), shape)
                            .width(120.),
                        Input::pick("closing", CLOSINGS, 0).width(80.),
                    ],
                ),
                Row::new("Without a name", Input::text("without", without(opening))),
                Row::wide(Input::own(move |form, _, cx| {
                    sample.draw(greeting_of(form), 1, cx)
                })),
            ])
            .on_change(move |form, id, _, cx| {
                if id == "opening" {
                    let text = without(form.chosen("opening").unwrap_or(0));
                    form.set_text("without", &text, cx);
                }
            })
            .confirm("Insert")
            .on_ok(move |form, window, cx| {
                let code = greeting_of(form);
                view.update(cx, |v, cx| {
                    v.put_merge_field("Greeting line", &code, window, cx);
                });
                Ok(())
            })
            .open(window, cx);
    }

    /// Asks for a rule. The one at the caret is changed.
    pub(super) fn ask_rule(&mut self, kind: RuleKind, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sample) = Sample::new(self) else {
            return;
        };
        let here = self.word().and_then(|e| e.merge_rule_here());
        let here = here.filter(|r| r.kind == kind);
        let changes = here.is_some();
        let rule = here.unwrap_or_default();
        let names = Arc::new(sample.data.columns().to_vec());
        let column = sample.data.column(&rule.column).unwrap_or(0);
        let test = TESTS.iter().position(|t| t.0 == rule.test).unwrap_or(0);
        let read = {
            let names = names.clone();
            move |form: &Form| MergeRule {
                kind,
                column: form
                    .chosen("column")
                    .and_then(|i| names.get(i).cloned())
                    .unwrap_or_default(),
                test: form
                    .chosen("test")
                    .and_then(|i| TESTS.get(i))
                    .map_or(MergeTest::Is, |t| t.0),
                value: form.text("value").trim().to_string(),
                yes: form.text("yes").to_string(),
                no: form.text("no").to_string(),
            }
        };
        let title = match kind {
            RuleKind::If => "If ... Then ... Else",
            RuleKind::NextIf => "Next Record If",
            RuleKind::SkipIf => "Skip Record If",
        };
        let what = match kind {
            RuleKind::If => "Then write",
            RuleKind::NextIf => "What follows is then for the next person, on the same page.",
            RuleKind::SkipIf => "This person then gets no letter.",
        };
        let takes = |f: &Form| {
            let t = f.chosen("test").and_then(|i| TESTS.get(i));
            t.is_some_and(|t| t.0.takes_value())
        };
        let mut rows = vec![
            Row::new("If", Input::pick("column", names.iter().cloned(), column)),
            Row::of(
                "",
                [
                    Input::pick("test", TESTS.map(|t| t.1), test).width(150.),
                    Input::text("value", rule.value).enabled(takes),
                ],
            ),
        ];
        if kind == RuleKind::If {
            let read = read.clone();
            rows.extend([
                Row::new(what, Input::text("yes", rule.yes).lines(2)),
                Row::new("Else write", Input::text("no", rule.no).lines(2)),
                Row::wide(Input::own(move |form, _, cx| {
                    sample.draw(read(form).code(), 1, cx)
                })),
            ]);
        } else {
            rows.push(Row::note(what));
        }
        let view = cx.entity();
        Dialog::new(title)
            .width(480.)
            .rows(rows)
            .confirm(if changes { "Change" } else { "Insert" })
            .on_ok(move |form, window, cx| {
                let rule = read(form);
                if rule.test.takes_value() && rule.value.is_empty() {
                    let why = "Write what to compare with, or choose \u{201C}is empty\u{201D}.";
                    return Err(why.into());
                }
                if kind == RuleKind::If && rule.yes.is_empty() && rule.no.is_empty() {
                    return Err("Write what the letter says then.".into());
                }
                let code = rule.code();
                view.update(cx, |v, cx| match changes {
                    true => {
                        let data = v.people().cloned().unwrap_or_default();
                        v.word_edit(window, cx, |e| {
                            e.change_merge_field("Rule", &code, &data);
                        });
                    }
                    false => v.put_merge_field("Rule", &code, window, cx),
                });
                Ok(())
            })
            .open(window, cx);
    }

    /// Which column has which part of an address.
    pub(super) fn ask_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        const IDS: [&str; ADDRESS_PARTS.len()] = [
            "p0", "p1", "p2", "p3", "p4", "p5", "p6", "p7", "p8", "p9", "p10", "p11", "p12", "p13",
            "p14", "p15", "p16", "p17", "p18", "p19", "p20", "p21", "p22", "p23", "p24", "p25",
            "p26", "p27", "p28", "p29",
        ];
        let merge = self.word().and_then(|e| e.mail_merge()).cloned();
        let Some((merge, data)) = merge.zip(self.people().cloned()) else {
            return;
        };
        let mut options: Vec<SharedString> = vec!["(none)".into()];
        options.extend(data.columns().iter().map(|c| c.clone().into()));
        let row = |i: usize| {
            let at = merge.part_column(&data, i).map_or(0, |c| c + 1);
            Row::new(
                ADDRESS_PARTS[i].name,
                Input::pick(IDS[i], options.clone(), at).width(240.),
            )
        };
        // What nearly every address has, then the rest.
        let shown = |i: &usize| (1..=5).contains(i) || (7..=14).contains(i);
        let first: Vec<Row> = (0..ADDRESS_PARTS.len()).filter(shown).map(row).collect();
        let rest = (0..ADDRESS_PARTS.len()).filter(|i| !shown(i));
        let rest: Vec<Row> = rest.map(row).collect();
        let view = cx.entity();
        Dialog::new("Match Fields")
            .width(480.)
            .page("Address", first)
            .page("More", rest)
            .on_ok(move |form, window, cx| {
                let chosen: Vec<Option<usize>> = IDS.iter().map(|id| form.chosen(id)).collect();
                let data = data.clone();
                view.update(cx, |v, cx| {
                    v.set_mail("Match fields", window, cx, |m| {
                        for (i, at) in chosen.into_iter().enumerate() {
                            let at = at.unwrap_or(0).checked_sub(1);
                            if m.part_column(&data, i) == at {
                                continue;
                            }
                            // What the names say again needs no word.
                            m.parts.remove(&i);
                            if m.part_column(&data, i) != at {
                                let name = at.and_then(|c| data.columns().get(c).cloned());
                                m.parts.insert(i, name.unwrap_or_default());
                            }
                        }
                        m.columns = data.columns().to_vec();
                    });
                });
                Ok(())
            })
            .open(window, cx);
    }

    /// Goes to the next person with some words anywhere in the list.
    pub(super) fn ask_person(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        let found = Rc::new(Cell::new(None));
        let shown = found.clone();
        Dialog::new("Find Recipient")
            .rows([
                Row::new(
                    "Find",
                    Input::text("words", self.mail.looked_for.clone()).hint("A name, a city..."),
                ),
                Row::wide(Input::own(move |_, _, _| {
                    div()
                        .min_h(px(20.))
                        .text_color(rgb(theme::MUTED))
                        .children(shown.get().map(|at: usize| {
                            format!("Person {}. Press again for the next one.", grouped(at + 1))
                        }))
                })),
            ])
            .beside_the_page()
            .confirm("Find Next")
            .on_ok(move |form, window, cx| {
                let words = form.text("words").trim().to_string();
                if words.is_empty() {
                    return Err("Write a word to look for.".into());
                }
                found.set(view.update(cx, |v, cx| v.find_person(&words, window, cx)));
                // An error keeps the dialog open; without words it is none.
                Err(match found.get() {
                    Some(_) => "".into(),
                    None => "Nobody has these words.".into(),
                })
            })
            .open(window, cx);
    }

    fn find_person(
        &mut self,
        words: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        self.mail.looked_for = words.to_string();
        let data = self.people()?.clone();
        let rows = self.chosen_people();
        let m = self.word()?.mail_merge()?;
        // The person shown is the last to be looked at.
        let from = if m.preview { m.at + 1 } else { 0 };
        let looked = words.to_lowercase();
        let has = |r: usize| {
            let mut cells = data.row(r).iter();
            cells.any(|c| c.to_lowercase().contains(&looked))
        };
        let n = rows.len();
        let at = (0..n).map(|i| (from + i) % n).find(|i| has(rows[*i]))?;
        self.show_person(at, window, cx);
        Some(at)
    }

    /// What is missing or empty, with a click to go there.
    pub(super) fn show_merge_problems(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.people().cloned().unwrap_or_default();
        let Some(e) = self.word() else { return };
        let problems = e.merge_problems(&data);
        let kind = e.mail_merge().map_or(MergeKind::Letters, |m| m.kind);
        let people = self.chosen_people().len();
        if problems.is_empty() {
            let text = match people {
                0 => "Nobody is chosen: there would be no letter. Press Edit Recipient List."
                    .to_string(),
                1 => "All is well: one person, and every field has something.".to_string(),
                n => format!(
                    "All is well: {} people, and every field has something for each of them.",
                    grouped(n)
                ),
            };
            return say("Check for Errors", text, window, cx);
        }
        let texts: Vec<SharedString> = problems
            .iter()
            .take(LISTED)
            .map(|p| problem_text(p, people, kind).into())
            .collect();
        let view = cx.entity();
        let (go, matching) = (view.clone(), view);
        let has_part = problems.iter().any(|p| {
            matches!(
                p,
                MergeProblem::NoPart { .. } | MergeProblem::NoColumn { .. }
            )
        });
        let mut dialog = Dialog::new("Check for Errors").width(560.).rows([
            Row::wide(Input::list("problems", texts, 0, 200.)),
            Row::note("Choose one and press Go There."),
        ]);
        if has_part {
            dialog = dialog.button("Match Fields...", move |form, window, cx| {
                form.close(window, cx);
                let view = matching.clone();
                window.defer(cx, move |window, cx| {
                    view.update(cx, |v, cx| v.ask_match(window, cx));
                });
            });
        }
        dialog
            .confirm("Go There")
            .on_ok(move |form, window, cx| {
                let p = form.chosen("problems").and_then(|i| problems.get(i));
                let Some(p) = p else { return Ok(()) };
                let (at, person): (Option<Pos>, Option<usize>) = match p {
                    MergeProblem::NoFields => (None, None),
                    MergeProblem::NoColumn { at, .. }
                    | MergeProblem::Unclear { at, .. }
                    | MergeProblem::NoPart { at, .. } => (Some(*at), None),
                    MergeProblem::Empty { at, first, .. } => (Some(*at), Some(*first)),
                };
                go.update(cx, |v, cx| {
                    if let Some(person) = person {
                        v.show_person(person, window, cx);
                    }
                    if let Some((e, at)) = v.word_mut().zip(at) {
                        e.go_to_merge_field(at);
                        v.selection_changed(window, cx);
                    }
                });
                Ok(())
            })
            .open(window, cx);
    }

    /// Several sheets have something: which one has the people?
    pub(super) fn ask_sheet(
        &mut self,
        path: std::path::PathBuf,
        sheets: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity();
        Dialog::new("Select Recipients")
            .rows([
                Row::note("Which sheet has the people?"),
                Row::wide(Input::list("sheet", sheets.clone(), 0, 150.)),
            ])
            .confirm("Use")
            .on_ok(move |form, window, cx| {
                let sheet = form.chosen("sheet").and_then(|i| sheets.get(i).cloned());
                let sheet = sheet.ok_or("Choose a sheet.")?;
                view.update(cx, |v, cx| v.use_list(path.clone(), sheet, window, cx));
                Ok(())
            })
            .open(window, cx);
    }

    /// For whom: everybody, the one shown, or some.
    pub(super) fn ask_finish(&mut self, print: bool, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.chosen_people().len();
        if n == 0 {
            let text = "Nobody is chosen. Press Edit Recipient List and choose who gets this text.";
            return say("Finish & Merge", text, window, cx);
        }
        let Some(m) = self.word().and_then(|e| e.mail_merge()) else {
            return;
        };
        let at = m.at.min(n - 1);
        let kind = m.kind;
        let data = self.people().cloned().unwrap_or_default();
        let wrong = self.word().map_or(0, |e| {
            let all = e.merge_problems(&data);
            all.iter()
                .filter(|p| !matches!(p, MergeProblem::Empty { .. }))
                .count()
        });
        let warning = match wrong {
            0 => "Every field has a column. The text itself stays as it is.".to_string(),
            1 => "Something is not right yet: see Check for Errors.".to_string(),
            n => format!("{n} things are not right yet: see Check for Errors."),
        };
        let view = cx.entity();
        let some = |f: &Form| f.chosen("who") == Some(2);
        Dialog::new(match print {
            true => "Print for Everybody",
            false => "One Document with Everybody",
        })
        .rows([
            Row::new(
                "For",
                Input::choice(
                    "who",
                    [
                        format!("All {}", grouped(n)),
                        format!("Person {}", grouped(at + 1)),
                        "Some".to_string(),
                    ],
                    0,
                ),
            ),
            Row::of(
                "From, to",
                [
                    Input::number("from", 1.0).range(1.0, n as f64).width(80.),
                    Input::number("to", n as f64)
                        .range(1.0, n as f64)
                        .width(80.),
                ],
            )
            .when(some),
            Row::note(warning),
            Row::note(match kind {
                MergeKind::Email => "Nexis sends no e-mail: copy each text into your mail program.",
                _ if print => "You see all pages before anything is printed.",
                _ => {
                    "The new document takes the place of this one in the window. You are \
                     asked to save this one first."
                }
            }),
        ])
        .confirm(if print { "Show the Pages" } else { "Make" })
        .on_ok(move |form, window, cx| {
            let number = |id: &str| form.number(id).map(|n| n as usize);
            let (from, to) = match form.chosen("who") {
                Some(1) => (at, at + 1),
                Some(2) => {
                    let (a, b) = number("from")
                        .zip(number("to"))
                        .ok_or("Write two numbers.")?;
                    if a > b {
                        return Err("The first number must be the smaller one.".into());
                    }
                    (a - 1, b)
                }
                _ => (0, n),
            };
            view.update(cx, |v, cx| {
                // An open header or a text just being written is done first.
                v.close_bar(window, cx);
                cx.emit(FinishMail {
                    to: if print {
                        MailTo::Printer
                    } else {
                        MailTo::Document
                    },
                    who: from..to,
                });
            });
            Ok(())
        })
        .open(window, cx);
    }
}

fn problem_text(p: &MergeProblem, people: usize, kind: MergeKind) -> String {
    let some = |n: usize| match n {
        n if n == people => "everybody".to_string(),
        1 => "one person".to_string(),
        n => format!("{} people", grouped(n)),
    };
    match p {
        MergeProblem::NoFields if kind == MergeKind::Labels => {
            "The labels have no fields yet. Put an Address Block into the first one, then press \
             Update Labels."
                .into()
        }
        MergeProblem::NoFields => {
            "The text has no fields yet: everybody would get the same. Press Address Block or \
             Insert Merge Field."
                .into()
        }
        MergeProblem::NoColumn { name, .. } => {
            format!("\u{201C}{name}\u{201D}: the list has no such column.")
        }
        MergeProblem::Unclear { code, .. } => {
            let code = ed_editor::rich::readable_code(code);
            format!("This field cannot be worked out: {code}")
        }
        MergeProblem::Empty { column, people, .. } => {
            format!("\u{201C}{column}\u{201D} is empty for {}.", some(*people))
        }
        MergeProblem::NoPart { part, .. } => {
            let name = ADDRESS_PARTS.get(*part).map_or("", |p| p.name);
            format!("Address or greeting: no column is known for \u{201C}{name}\u{201D}.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn says(code: &str, columns: &[&str], row: &[&str]) -> String {
        let own = |r: &[&str]| r.iter().map(|c| c.to_string()).collect::<Vec<_>>();
        let data = Recipients::new(own(columns), vec![own(row)]);
        let merge = MailMerge::default();
        let row = MergeRow {
            merge: &merge,
            data: &data,
            row: Some(0),
            record: 1,
            sequence: 1,
        };
        match row.step(code) {
            Some(MergeStep::Text(t)) => t,
            other => panic!("{other:?}"),
        }
    }

    const COLUMNS: [&str; 6] = [
        "Title",
        "First Name",
        "Last Name",
        "City",
        "Company",
        "Country",
    ];

    #[test]
    fn an_address_has_only_lines_with_words() {
        let person = ["Ms.", "आशा", "Rai", "Pokhara", "", "Nepal"];
        let all = address_code(0, true, true, true);
        assert_eq!(says(&all, &COLUMNS, &person), "Ms. आशा Rai\nPokhara\nNepal");
        let less = address_code(4, true, true, false);
        assert_eq!(says(&less, &COLUMNS, &person), "Pokhara");
        // As Word 16 writes it into the file.
        assert_eq!(
            all,
            "ADDRESSBLOCK \\f \"<<_TITLE0_ >><<_FIRST0_>><< _LAST0_>><< _SUFFIX0_>>\n\
             <<_COMPANY_\n>><<_STREET1_\n>><<_STREET2_\n>><<_CITY_>><<, _STATE_>><< _POSTAL_>>\
             <<\n_COUNTRY_>>\" \\l 1033 \\c 1"
        );
        assert_eq!(
            says(&address_code(2, false, false, true), &COLUMNS, &person),
            "आशा Rai"
        );
    }

    #[test]
    fn a_greeting_has_other_words_where_the_name_is_missing() {
        let code = greeting_code("Dear", 0, ",", "Dear Sir or Madam,");
        let person = ["Ms.", "आशा", "Rai", "", "", ""];
        assert_eq!(says(&code, &COLUMNS, &person), "Dear Ms. Rai,");
        assert_eq!(
            says(&code, &COLUMNS, &["", "", "", "", "", ""]),
            "Dear Sir or Madam,"
        );
        let plain = greeting_code("(none)", 1, "(none)", "x");
        assert_eq!(says(&plain, &COLUMNS, &person), "आशा");
    }

    #[test]
    fn problems_say_what_to_do() {
        let at = Pos::new(ed_model::doc::Doc::new().new_block_id(), 0);
        let empty = MergeProblem::Empty {
            column: "City".into(),
            people: 1200,
            first: 0,
            at,
        };
        let text = problem_text(&empty, 5000, MergeKind::Letters);
        assert_eq!(text, "\u{201C}City\u{201D} is empty for 1,200 people.");
        let text = problem_text(&empty, 1200, MergeKind::Letters);
        assert_eq!(text, "\u{201C}City\u{201D} is empty for everybody.");
        let part = MergeProblem::NoPart { part: 2, at };
        assert!(problem_text(&part, 1, MergeKind::Letters).contains("First Name"));
    }
}
