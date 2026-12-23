//! Spelling beside the sheet: goes from mistake to mistake through the cells
//! and notes of the workbook while one can go on working in it.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use ed_editor::rich::ProofText;
use ed_grid::nav::cell_name;
use ed_grid::{Rect, SheetView, TextPlace};
use ed_model::doc::BlockId;
use ed_model::sheet::CellRef;
use ed_spell::{Checker, ProblemKind, Rule, RunLanguage};
use ed_ui::controls::{field, muted, small_button};
use ed_ui::pane::{self, Pane};
use ed_ui::prompt::{Prompt, Submitted};
use ed_ui::theme::{self, rgb};
use gpui::{
    App, Context, Div, Entity, EntityId, FocusHandle, Focusable, FontWeight, Global,
    HighlightStyle, KeyDownEvent, MouseButton, SharedString, StyledText, Subscription, WeakEntity,
    Window, div, prelude::*, px,
};

use crate::view::spell::{Found, Once, check};
use crate::view::spell_dialogs::open_options;
use crate::view::spell_words::Speller;

const ID: &str = "sheet-spelling";
/// After the workbook was changed, so long passes before it is read again.
const PAUSE: Duration = Duration::from_millis(400);
/// So many new texts are checked at once; more in the background.
const FEW: usize = 8;
/// Texts handed to the background at a time.
const PART: usize = 1000;
/// So many different texts are remembered.
const MOST: usize = 500_000;

/// A mistake: the place of the text, all that is wrong in it, and which of
/// these it is. Cells with the same text share the list.
type Mistake = (TextPlace, Arc<Vec<Found>>, usize);

pub(super) struct SpellPane {
    sheet: Entity<SheetView>,
    focus: FocusHandle,
    /// The version of the app's checker this one was made of.
    version: u64,
    checker: Option<Checker>,
    /// Goes up when other words than before are wrong.
    round: u64,
    /// By text: the same words are right or wrong wherever they are.
    known: HashMap<String, Arc<Vec<Found>>>,
    /// A sheet and the cells of it to read; all of the workbook if not.
    only: Option<(usize, Vec<Rect>)>,
    /// The version of the workbook and the round it was read at.
    made: Option<(u64, u64)>,
    all: Vec<Mistake>,
    now: Option<usize>,
    /// The mistake that is shown.
    shown: Option<(TextPlace, Found)>,
    /// Where to look for the next.
    from: (TextPlace, usize),
    suggestions: Vec<String>,
    chosen: usize,
    own: Entity<Prompt>,
    waiting: bool,
    /// Select what is found next. Not while somebody works in the cells.
    jump: bool,
    /// Texts not read yet.
    left: usize,
    _subscriptions: [Subscription; 2],
}

/// The open pane of each spreadsheet.
#[derive(Default)]
struct Open(HashMap<EntityId, WeakEntity<SpellPane>>);

impl Global for Open {}

fn open_pane(sheet: &Entity<SheetView>, cx: &App) -> Option<Entity<SpellPane>> {
    let open = cx.try_global::<Open>()?;
    open.0.get(&sheet.entity_id())?.upgrade()
}

/// F7: opens the pane, or goes to the next mistake.
pub(super) fn open(sheet: &Entity<SheetView>, window: &mut Window, cx: &mut App) {
    if let Some(open) = open_pane(sheet, cx) {
        let ranges = sheet.read(cx).ranges_to_check();
        pane::focus(ID, window, cx);
        return open.update(cx, |p, cx| match ranges.is_empty() {
            true => p.step(true, window, cx),
            false => p.start(window, cx),
        });
    }
    let view = cx.new(|cx| SpellPane::new(sheet.clone(), window, cx));
    let open = cx.default_global::<Open>();
    open.0.retain(|_, p| p.upgrade().is_some());
    open.0.insert(sheet.entity_id(), view.downgrade());
    let own = sheet.downgrade();
    let pane = Pane::new(ID, "Spelling", "spell-check", view.clone(), cx);
    let pane = pane.on_close(move |_, cx| {
        // The button in the ribbon is no longer pressed.
        let _ = own.update(cx, |_, cx| cx.notify());
    });
    pane::show(pane, window, cx);
    pane::focus(ID, window, cx);
    view.update(cx, |p, cx| p.start(window, cx));
    sheet.update(cx, |_, cx| cx.notify());
}

/// Whether the button in the ribbon is pressed in.
pub(super) fn is_open(sheet: EntityId, cx: &App) -> bool {
    let open = cx.try_global::<Open>();
    open.is_some_and(|o| o.0.get(&sheet).is_some_and(|p| p.upgrade().is_some()))
}

/// Corrects what is typed into a cell, as set for all of the app. Quotation
/// marks, dashes and fractions stay as typed: they may be data.
pub(super) fn corrector() -> ed_grid::Corrector {
    Rc::new(|before, typed, cx| {
        let speller = cx.try_global::<Speller>()?;
        let c = speller.correction(before, typed, RunLanguage::Auto)?;
        fits_cells(c.rule).then_some((c.range, c.text))
    })
}

fn fits_cells(rule: Rule) -> bool {
    !matches!(
        rule,
        Rule::ParagraphStart | Rule::Quotes | Rule::Dashes | Rule::Fractions | Rule::Ordinals
    )
}

/// What is wrong in the text of a cell. It is no sentence, so only its words
/// count.
fn look(checker: &Checker, text: &str) -> Vec<Found> {
    let mut proof = ProofText::default();
    proof.push_as(text, 0, &Default::default());
    let mut found = check(checker, &Once::new(), BlockId(0), &proof);
    found.retain(|f| f.is_word() || f.problem.kind == ProblemKind::RepeatedWord);
    found
}

fn read(checker: &Checker, new: Vec<String>) -> Vec<(String, Arc<Vec<Found>>)> {
    let each = new.into_iter().map(|text| {
        let found = look(checker, &text);
        (text, Arc::new(found))
    });
    each.collect()
}

impl SpellPane {
    fn new(sheet: Entity<SheetView>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let own = cx.new(|cx| Prompt::new("Or write it yourself", cx).keeps_enter());
        let sent = cx.subscribe_in(&own, window, |p, _, s: &Submitted, w, cx| {
            p.change(&s.0.clone(), w, cx);
        });
        let watch = cx.observe(&sheet, |_, _, cx| cx.notify());
        SpellPane {
            sheet,
            focus: cx.focus_handle(),
            version: 0,
            checker: None,
            round: 0,
            known: HashMap::new(),
            only: None,
            made: None,
            all: Vec::new(),
            now: None,
            shown: None,
            from: (place(0, CellRef::default()), 0),
            suggestions: Vec::new(),
            chosen: 0,
            own,
            waiting: false,
            jump: true,
            left: 0,
            _subscriptions: [sent, watch],
        }
    }

    /// Reads from the active cell on, or only the cells selected.
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.sheet.read(cx);
        let ranges = view.ranges_to_check();
        let sheet = view.sheet_index();
        let first = ranges.iter().map(Rect::top_left).min();
        let at = first.unwrap_or(view.selection().active);
        self.only = (!ranges.is_empty()).then_some((sheet, ranges));
        self.from = (place(sheet, at), 0);
        self.made = None;
        self.jump = true;
        self.refresh(true, window, cx);
    }

    /// Takes over what was changed in the rules or the dictionary.
    fn follow_speller(&mut self, cx: &mut Context<Self>) {
        let Some(s) = cx.try_global::<Speller>() else {
            return;
        };
        if s.version() == self.version && self.checker.is_some() {
            return;
        }
        let mut checker = s.checker().clone();
        self.version = s.version();
        checker.add_words(self.sheet.read(cx).ignored_words());
        self.checker = Some(checker);
        self.check_again();
    }

    fn check_again(&mut self) {
        self.round += 1;
        self.known.clear();
    }

    /// Reads what changed, after a pause unless `now`.
    fn refresh(&mut self, now: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_speller(cx);
        let state = (self.sheet.read(cx).book().version(), self.round);
        if self.left > 0 || self.made == Some(state) {
            return;
        }
        if !now {
            if !std::mem::replace(&mut self.waiting, true) {
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(PAUSE).await;
                    let _ = this.update_in(cx, |p, w, cx| {
                        p.waiting = false;
                        p.refresh(true, w, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            return;
        }
        self.made = Some(state);
        let mut new = self.gather(cx);
        if let Some(checker) = &self.checker
            && !new.is_empty()
            && new.len() <= FEW
        {
            self.known.extend(read(checker, new));
            new = self.gather(cx);
        }
        match new.is_empty() {
            true => self.find_place(window, cx),
            false => self.read(new, window, cx),
        }
    }

    /// Checks many texts, in the background and some at a time.
    fn read(&mut self, new: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(checker) = self.checker.clone() else {
            return;
        };
        if self.known.len() + new.len() > MOST {
            self.known.clear();
            self.made = None;
        }
        self.left = new.len();
        // The list is another one now; what is shown must not be mixed up.
        self.now = None;
        let round = self.round;
        cx.spawn_in(window, async move |this, cx| {
            let mut new = new.into_iter();
            loop {
                let part: Vec<String> = new.by_ref().take(PART).collect();
                if part.is_empty() {
                    break;
                }
                let (count, checker) = (part.len(), checker.clone());
                let look = async move { read(&checker, part) };
                let found = cx.background_executor().spawn(look).await;
                let go_on = this.update(cx, |p, cx| {
                    p.left = p.left.saturating_sub(count).max(1);
                    cx.notify();
                    // By other rules by now: read again below.
                    p.round == round && {
                        p.known.extend(found);
                        true
                    }
                });
                match go_on {
                    Ok(true) => {}
                    Ok(false) => break,
                    Err(_) => return,
                }
            }
            let _ = this.update_in(cx, |p, w, cx| {
                p.left = 0;
                if p.gather(cx).is_empty() {
                    p.find_place(w, cx);
                } else {
                    // Something was changed meanwhile.
                    p.made = None;
                }
                p.refresh(false, w, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Lists what is wrong in reading order. Returns the texts that were not
    /// checked yet, each once.
    fn gather(&mut self, cx: &App) -> Vec<String> {
        let view = self.sheet.read(cx);
        let book = view.book();
        let whole: (Vec<usize>, &[Rect]) = match &self.only {
            Some((sheet, ranges)) => (vec![*sheet], ranges),
            None => {
                let shown = |i: &usize| book.tab(*i).is_shown();
                ((0..book.sheet_count()).filter(shown).collect(), &[])
            }
        };
        let drawn: Vec<_> = match self.only {
            Some(_) => Vec::new(),
            None => whole.0.iter().flat_map(|s| view.object_texts(*s)).collect(),
        };
        let mut all: Vec<Mistake> = Vec::new();
        let mut new: HashSet<&str> = HashSet::new();
        let texts = whole.0.iter().flat_map(|s| book.texts(*s, whole.1));
        let drawn = drawn.iter().map(|(at, text)| (*at, &**text));
        for (at, text) in texts.chain(drawn) {
            match self.known.get(text) {
                Some(found) => all.extend(
                    (0..found.len())
                        .filter(|i| !view.is_ignored_at(at, &found[*i].word))
                        .map(|i| (at, found.clone(), i)),
                ),
                None if text.chars().any(char::is_alphabetic) => {
                    new.insert(text);
                }
                None => {}
            }
        }
        // Objects come after the cells of their sheet, and ranges were
        // selected in any order.
        all.sort_by_key(|(at, _, i)| (*at, *i));
        let new = new.into_iter().map(str::to_owned).collect();
        self.all = all;
        new
    }

    /// Goes to the first mistake from the place on, round the end.
    fn find_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let jump = std::mem::take(&mut self.jump);
        let before = |(at, found, i): &Mistake| (*at, found[*i].range.start) < self.from;
        let next = self.all.partition_point(before);
        self.now = match self.all.is_empty() {
            true => None,
            false => Some(next % self.all.len()),
        };
        if jump || self.current() != self.shown {
            self.show(jump, window, cx);
        }
        cx.notify();
    }

    fn current(&self) -> Option<(TextPlace, Found)> {
        let (at, found, i) = self.all.get(self.now?)?;
        Some((*at, found[*i].clone()))
    }

    /// Gets the suggestions for the mistake, and selects its cell.
    fn show(&mut self, select: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.chosen = 0;
        self.own.update(cx, |p, cx| p.set_text("", cx));
        self.shown = self.current();
        let Some((at, f)) = self.shown.clone() else {
            self.suggestions.clear();
            return;
        };
        self.from = (at, f.range.start);
        self.suggestions = match (&self.checker, f.is_word()) {
            (Some(c), true) if f.problem.suggestions.is_empty() => {
                c.suggest(&f.word, f.problem.language)
            }
            _ => f.problem.suggestions.clone(),
        };
        if select {
            self.sheet.update(cx, |v, cx| v.go_to_text(at, cx));
        }
        cx.notify();
    }

    /// To the next mistake or the one before.
    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.all.len();
        let Some(now) = self.now.filter(|_| n > 0) else {
            return self.start(window, cx);
        };
        self.now = Some(match forward {
            true => (now + 1) % n,
            false => (now + n - 1) % n,
        });
        self.show(true, window, cx);
    }

    /// Goes on behind the current mistake, which was dealt with. `len`: what
    /// is in its place.
    fn go_on(&mut self, len: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.from.1 += len;
        self.jump = true;
        self.made = None;
        self.refresh(true, window, cx);
        cx.notify();
    }

    fn change(&mut self, with: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((at, f)) = self.current() else {
            return;
        };
        self.put(&[(at, f.range)], with, window, cx);
    }

    fn change_all(&mut self, with: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, now)) = self.current() else {
            return;
        };
        let each = self.all.iter().map(|(at, found, i)| (*at, &found[*i]));
        let same = each.filter(|(_, f)| f.is_word() && f.word == now.word);
        let words: Vec<_> = same.map(|(at, f)| (at, f.range.clone())).collect();
        self.put(&words, with, window, cx);
    }

    fn put(
        &mut self,
        words: &[(TextPlace, Range<usize>)],
        with: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let done = self
            .sheet
            .update(cx, |v, cx| v.correct_texts(words, with, cx));
        if done {
            self.go_on(with.len(), window, cx);
        }
    }

    fn ignore_all(&mut self, word: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.sheet.update(cx, |v, _| v.ignore_word(word));
        if let Some(checker) = &mut self.checker {
            checker.add_words([word]);
        }
        // Texts without it are as right or wrong as before.
        self.known.retain(|text, _| !text.contains(word));
        self.round += 1;
        self.go_on(word.len(), window, cx);
    }

    fn chosen_word(&self, cx: &App) -> Option<String> {
        let own = self.own.read(cx).text().trim().to_string();
        match own.is_empty() {
            true => self.suggestions.get(self.chosen).cloned(),
            false => Some(own),
        }
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // What is typed into the box is for the box.
        if !self.focus.is_focused(window) {
            return;
        }
        let n = self.suggestions.len();
        match ev.keystroke.key.as_str() {
            "down" if n > 0 => self.chosen = (self.chosen + 1) % n,
            "up" if n > 0 => self.chosen = (self.chosen + n - 1) % n,
            "enter" => {
                if let Some(word) = self.chosen_word(cx) {
                    self.change(&word, window, cx);
                }
            }
            "f7" => self.step(!ev.keystroke.modifiers.shift, window, cx),
            "escape" => {
                let focus = self.sheet.focus_handle(cx);
                window.focus(&focus, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn render_text(&self, f: &Found) -> Div {
        let text = format!("{}{}{}", f.before, f.word, f.after);
        let range = f.before.len()..f.before.len() + f.word.len();
        let mark = HighlightStyle {
            color: Some(
                rgb(if f.is_word() {
                    theme::BAD
                } else {
                    theme::FOCUS
                })
                .into(),
            ),
            font_weight: Some(FontWeight::BOLD),
            background_color: Some(rgb(theme::SELECTED).into()),
            ..HighlightStyle::default()
        };
        div()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .child(StyledText::new(text).with_highlights([(range, mark)]))
    }

    fn render_found(&self, f: &Found, cx: &mut Context<Self>) -> Div {
        let rows = self.suggestions.iter().enumerate().map(|(i, s)| {
            let with = s.clone();
            div()
                .id(("suggestion", i))
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .hover(|d| d.bg(rgb(theme::HOVER)))
                .when(i == self.chosen, |d| d.bg(rgb(theme::SELECTED)))
                .child(SharedString::from(f.label(s)))
                .on_click(cx.listener(move |p, _, w, cx| p.change(&with, w, cx)))
        });
        let rows: Vec<_> = rows.collect();
        let none = rows.is_empty().then(|| muted("No suggestions").px_2());
        let each = self.all.iter().map(|(_, found, i)| &found[*i]);
        let same = each.filter(|o| o.is_word() && o.word == f.word).count();
        let change =
            small_button("change", "Change", false).on_click(cx.listener(|p, _, w, cx| {
                if let Some(word) = p.chosen_word(cx) {
                    p.change(&word, w, cx);
                }
            }));
        let change_all = (same > 1).then(|| {
            let name = format!("Change All {same}");
            small_button("change-all", name, false).on_click(cx.listener(|p, _, w, cx| {
                if let Some(word) = p.chosen_word(cx) {
                    p.change_all(&word, w, cx);
                }
            }))
        });
        let ignore =
            small_button("ignore", "Ignore", false).on_click(cx.listener(|p, _, w, cx| {
                if let Some((at, f)) = p.current() {
                    p.sheet.update(cx, |v, _| v.ignore_word_at(at, &f.word));
                    p.go_on(f.word.len(), w, cx);
                }
            }));
        let for_word = f.is_word().then(|| {
            let (word, add) = (f.word.clone(), f.word.clone());
            [
                small_button("ignore-all", "Ignore All", false)
                    .on_click(cx.listener(move |p, _, w, cx| p.ignore_all(&word, w, cx))),
                small_button("add-word", "Add to Dictionary", false).on_click(cx.listener(
                    move |p, _, w, cx| {
                        Speller::change(cx, |s| {
                            s.words.insert(add.clone());
                        });
                        p.go_on(add.len(), w, cx);
                    },
                )),
            ]
        });
        let line = || div().flex().flex_wrap().gap_1();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(f.problem.message.to_string()),
            )
            .child(self.render_text(f))
            .child(div().flex().flex_col().children(rows).children(none))
            .child(field(self.own.clone()).flex_none())
            .child(line().child(change).children(change_all))
            .child(
                line()
                    .child(ignore)
                    .children(for_word.into_iter().flatten()),
            )
    }

    fn head(&self, at: Option<TextPlace>, cx: &App) -> String {
        if self.left > 0 {
            return format!("Reading, {} texts to go...", self.left);
        }
        let (Some(now), Some(at)) = (self.now, at) else {
            return String::new();
        };
        let book = self.sheet.read(cx).book();
        let sheet = book.sheet(at.sheet).map_or("", |s| &s.name);
        let note = match at {
            TextPlace { note: true, .. } => ", note",
            TextPlace {
                object: Some(_), ..
            } => ", object",
            _ => "",
        };
        let all = self.all.len();
        format!("{} of {all}: {sheet}, {}{note}", now + 1, cell_name(at.at))
    }
}

fn place(sheet: usize, at: CellRef) -> TextPlace {
    TextPlace {
        sheet,
        at,
        ..TextPlace::default()
    }
}

impl Focusable for SpellPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SpellPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh(false, window, cx);
        let current = self.current();
        let head = self.head(current.as_ref().map(|c| c.0), cx);
        let head = div()
            .flex()
            .items_center()
            .gap_1()
            .child(muted(head).flex_1().min_w_0())
            .when(self.all.len() > 1, |d| {
                d.child(
                    small_button("previous", "Previous", false)
                        .on_click(cx.listener(|p, _, w, cx| p.step(false, w, cx))),
                )
                .child(
                    small_button("next", "Next", false)
                        .on_click(cx.listener(|p, _, w, cx| p.step(true, w, cx))),
                )
            });
        let only = self.only.is_some();
        let body = match &current {
            Some((_, f)) => Some(self.render_found(f, cx)),
            None if self.left > 0 => None,
            None if only => Some(muted("Nothing is wrong in the selected cells.")),
            None => Some(muted("Nothing is wrong with the spelling.")),
        };
        let whole = only.then(|| {
            small_button("whole", "Read the whole workbook", false).on_click(cx.listener(
                |p, _, w, cx| {
                    p.only = None;
                    p.made = None;
                    p.jump = true;
                    p.refresh(true, w, cx);
                },
            ))
        });
        let options = small_button("spell-options", "Options...", false)
            .on_click(cx.listener(|_, _, w, cx| open_options(0, w, cx)));
        div()
            .id(ID)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .flex()
            .flex_col()
            .gap_3()
            .size_full()
            .p_2()
            .overflow_y_scroll()
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(head)
            .children(body)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .children(whole)
                    .child(options),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_count_in_a_cell() {
        let checker = Checker::new(Default::default());
        let wrong = |t: &str| -> Vec<String> {
            let found = look(&checker, t).into_iter();
            found.map(|f| f.word).collect()
        };
        assert_eq!(wrong("teh price"), ["teh"]);
        // No capital, two spaces, no full stop: as cells are.
        assert_eq!(wrong("price  per box ,net"), [""; 0]);
        assert_eq!(wrong("the the price").len(), 1);
        assert_eq!(wrong("नेपाल सरकार"), [""; 0]);
    }
}
