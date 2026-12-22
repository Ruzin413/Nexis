//! What is asked about spelling: the rules, the corrections while typing,
//! the dictionary, and the language of the text.

use ed_editor::rich::UNCHECKED;
use ed_spell::{AutoCorrect, Language, ProblemKind, Rule};
use ed_ui::dialog::{Dialog, Form, Input, Row};
use gpui::{App, Context, SharedString, Window};

use super::DocumentView;
use super::spell_words::{Proofing, Speller};

const ENGLISH: [Language; 2] = [Language::EnglishUs, Language::EnglishUk];

const KINDS: [&str; 7] = [
    "kind0", "kind1", "kind2", "kind3", "kind4", "kind5", "kind6",
];
const RULES: [&str; 13] = [
    "rule0", "rule1", "rule2", "rule3", "rule4", "rule5", "rule6", "rule7", "rule8", "rule9",
    "rule10", "rule11", "rule12",
];

fn chosen(cx: &App) -> Proofing {
    let speller = cx.try_global::<Speller>();
    speller.map(|s| s.chosen().clone()).unwrap_or_default()
}

fn pair_names(p: &Proofing) -> Vec<String> {
    let own = p.pairs.iter();
    own.map(|(a, b)| format!("{a}  \u{2192}  {b}")).collect()
}

/// Lists the words or pairs again after one came or went.
fn relist(form: &mut Form, cx: &mut Context<Form>) {
    let p = chosen(cx);
    form.set_options("pairs", pair_names(&p), None, cx);
    form.set_options("words", p.words.iter().cloned(), None, cx);
}

fn check_rows(p: &Proofing) -> Vec<Row> {
    let english = ENGLISH.iter().position(|l| *l == p.english);
    let mut rows = vec![
        Row::wide(Input::check(
            "lines",
            "Mark mistakes on the page while I type",
            p.lines,
        )),
        Row::new(
            "English",
            Input::pick("english", ENGLISH.map(Language::name), english),
        ),
        Row::note(
            "Used for new documents and for text that does not say which English it is. \
             Nepali is found by its letters.",
        ),
        Row::heading("Look for"),
    ];
    let kinds = KINDS.iter().zip(ProblemKind::ALL);
    rows.extend(kinds.map(|(id, k)| Row::wide(Input::check(id, k.name(), !p.off.contains(&k)))));
    rows.push(Row::wide(Input::check(
        "strict",
        "Nepali only as taught at school (हरू, not हरु)",
        p.strict_nepali,
    )));
    rows
}

fn typing_rows(p: &Proofing) -> Vec<Row> {
    let mut rows = vec![Row::wide(Input::check(
        "corrects",
        "Correct while I type",
        p.corrects,
    ))];
    let rules = RULES.iter().zip(Rule::ALL);
    rows.extend(rules.map(|(id, r)| {
        let input = Input::check(id, r.name(), !p.rules_off.contains(&r));
        Row::wide(input.enabled(|f| f.is_on("corrects")))
    }));
    rows.push(Row::note(
        "Ctrl+Z right after a correction gives back what you typed.",
    ));
    rows
}

fn pair_rows(p: &Proofing) -> Vec<Row> {
    let add = Input::button("add-pair", "Add", |form, _, cx| {
        let typed = form.text("typed").trim().to_string();
        let with = form.text("with").trim().to_string();
        let error = if typed.is_empty() || with.is_empty() {
            Some("Write both what you type and what it becomes.")
        } else if typed.contains(char::is_whitespace) {
            Some("What you type can only be one word.")
        } else {
            None
        };
        form.set_error(error.map(SharedString::from), cx);
        if error.is_none() {
            Speller::change(cx, |p| {
                p.pairs.insert(typed, with);
            });
            form.set_text("typed", "", cx);
            form.set_text("with", "", cx);
            relist(form, cx);
        }
    });
    let remove = Input::button("remove-pair", "Remove", |form, _, cx| {
        if let Some(i) = form.chosen("pairs") {
            Speller::change(cx, |p| {
                let name = p.pairs.keys().nth(i).cloned();
                name.map(|n| p.pairs.remove(&n));
            });
            relist(form, cx);
        }
    });
    let built_in = AutoCorrect::built_in_pairs().count();
    vec![
        Row::new("When I type", Input::text("typed", "").hint("asap")),
        Row::of(
            "Write",
            [
                Input::text("with", "")
                    .hint("as soon as possible")
                    .width(220.),
                add,
            ],
        ),
        Row::heading("Your own"),
        Row::wide(Input::list("pairs", pair_names(p), None, 180.)),
        Row::wide(remove.enabled(|f| f.chosen("pairs").is_some())),
        Row::note(format!(
            "Nexis also knows {built_in} common slips, such as teh for the."
        )),
    ]
}

fn word_rows(p: &Proofing) -> Vec<Row> {
    let add = Input::button("add-word", "Add", |form, _, cx| {
        let word = form.text("word").trim().to_string();
        if !word.is_empty() {
            Speller::change(cx, |p| {
                p.words.insert(word);
            });
            form.set_text("word", "", cx);
            relist(form, cx);
        }
    });
    let remove = Input::button("remove-word", "Remove", |form, _, cx| {
        if let Some(i) = form.chosen("words") {
            Speller::change(cx, |p| {
                let word = p.words.iter().nth(i).cloned();
                word.map(|w| p.words.remove(&w));
            });
            relist(form, cx);
        }
    });
    vec![
        Row::of("Word", [Input::text("word", "").width(220.), add]),
        Row::wide(Input::list("words", p.words.iter().cloned(), None, 260.)),
        Row::wide(remove.enabled(|f| f.chosen("words").is_some())),
        Row::note("These words are right in every document."),
    ]
}

/// Takes over a check mark or choice at once.
fn take_over(form: &mut Form, id: &str, cx: &mut Context<Form>) {
    let on = form.is_on(id);
    let kind = KINDS.iter().position(|k| *k == id);
    let rule = RULES.iter().position(|r| *r == id);
    let english = form.chosen("english").and_then(|i| ENGLISH.get(i)).copied();
    Speller::change(cx, |p| match id {
        "lines" => p.lines = on,
        "corrects" => p.corrects = on,
        "strict" => p.strict_nepali = on,
        "english" => p.english = english.unwrap_or(p.english),
        _ => {
            if let Some(kind) = kind.map(|i| ProblemKind::ALL[i]) {
                p.off.retain(|k| *k != kind);
                p.off.extend((!on).then_some(kind));
            }
            if let Some(rule) = rule.map(|i| Rule::ALL[i]) {
                p.rules_off.retain(|r| *r != rule);
                p.rules_off.extend((!on).then_some(rule));
            }
        }
    });
}

/// Opens the page of all choices about spelling. Every one counts at once.
pub(crate) fn open_options(page: usize, window: &mut Window, cx: &mut App) {
    let p = chosen(cx);
    Dialog::new("Spelling and Corrections")
        .width(480.)
        .page("Checking", check_rows(&p))
        .page("While Typing", typing_rows(&p))
        .page("My Corrections", pair_rows(&p))
        .page("My Dictionary", word_rows(&p))
        .first_page(page)
        .on_change(|form, id, _, cx| take_over(form, id, cx))
        .only_close()
        .open(window, cx);
}

/// Languages text can be marked as, besides those with a dictionary here.
const OTHERS: [(&str, &str); 26] = [
    ("ar-SA", "Arabic"),
    ("bn-BD", "Bengali"),
    ("zh-CN", "Chinese (Simplified)"),
    ("zh-TW", "Chinese (Traditional)"),
    ("cs-CZ", "Czech"),
    ("da-DK", "Danish"),
    ("nl-NL", "Dutch"),
    ("fi-FI", "Finnish"),
    ("fr-FR", "French"),
    ("de-DE", "German"),
    ("el-GR", "Greek"),
    ("he-IL", "Hebrew"),
    ("hi-IN", "Hindi"),
    ("id-ID", "Indonesian"),
    ("it-IT", "Italian"),
    ("ja-JP", "Japanese"),
    ("ko-KR", "Korean"),
    ("mr-IN", "Marathi"),
    ("nb-NO", "Norwegian"),
    ("pl-PL", "Polish"),
    ("pt-BR", "Portuguese"),
    ("ru-RU", "Russian"),
    ("sa-IN", "Sanskrit"),
    ("es-ES", "Spanish"),
    ("sv-SE", "Swedish"),
    ("tr-TR", "Turkish"),
];

/// All languages by tag and name, those that are checked first.
pub(crate) fn languages() -> Vec<(&'static str, String)> {
    let checked = Language::ALL.map(|l| (l.tag(), l.name().to_string()));
    let others = OTHERS.map(|(tag, name)| (tag, format!("{name} (not checked)")));
    let none = (UNCHECKED, "Do not check this text".to_string());
    let all = checked.into_iter().chain([none]).chain(others);
    all.collect()
}

impl DocumentView {
    pub(super) fn ask_proofing(
        &mut self,
        page: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        open_options(page, window, cx);
    }

    pub(super) fn ask_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let all = languages();
        let here = e.language_here();
        let base = |t: &str| t.split('-').next().unwrap_or_default().to_lowercase();
        let place = here.and_then(|h| {
            let same = all.iter().position(|l| l.0.eq_ignore_ascii_case(&h));
            same.or_else(|| all.iter().position(|l| base(l.0) == base(&h)))
        });
        let note = match e.has_selection() {
            true => "For the selected text.",
            false => "For what you type next at the caret. Select text first to mark that.",
        };
        let names: Vec<String> = all.iter().map(|l| l.1.clone()).collect();
        let view = cx.entity();
        Dialog::new("Language")
            .rows([
                Row::note(note),
                Row::wide(Input::list("language", names, place, 260.)),
            ])
            .on_ok(move |form, window, cx| {
                let tag = form.chosen("language").and_then(|i| all.get(i));
                let Some((tag, _)) = tag else {
                    return Err("Choose a language.".into());
                };
                view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| e.set_language(tag));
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
    fn every_check_and_rule_has_a_box() {
        assert_eq!(KINDS.len(), ProblemKind::ALL.len());
        assert_eq!(RULES.len(), Rule::ALL.len());
        let tags: std::collections::HashSet<_> = languages().iter().map(|l| l.0).collect();
        assert_eq!(tags.len(), Language::ALL.len() + 1 + OTHERS.len());
    }
}
