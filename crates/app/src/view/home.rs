//! The commands of the Home tab that only Word has.

use ed_editor::rich::{BorderPen, CellBorders, LetterCase, ParaLines, SortBy, UnderlineLook};
use ed_model::doc::Color;
use ed_ui::actions::{FormatCommand, HomeCommand, HomeState, TextCase, TextLines, TextUnderline};
use gpui::{Context, KeyBinding, Window, actions, prelude::*};

use super::{AppShaper, CONTEXT, DocEditor, DocumentView, highlight_of, normalize_newlines};

actions!(
    document,
    [
        Superscript,
        Subscript,
        ClearLetters,
        ClearParagraphs,
        ShowSymbols,
        LargerText,
        SmallerText,
    ]
);

pub(super) fn key_bindings() -> Vec<KeyBinding> {
    let c = Some(CONTEXT);
    vec![
        KeyBinding::new("ctrl-=", Subscript, c),
        KeyBinding::new("ctrl-shift-=", Superscript, c),
        KeyBinding::new("ctrl-+", Superscript, c),
        KeyBinding::new("ctrl-space", ClearLetters, c),
        KeyBinding::new("ctrl-q", ClearParagraphs, c),
        KeyBinding::new("ctrl-shift-8", ShowSymbols, c),
        KeyBinding::new("ctrl-*", ShowSymbols, c),
        KeyBinding::new("ctrl-shift-.", LargerText, c),
        KeyBinding::new("ctrl->", LargerText, c),
        KeyBinding::new("ctrl-shift-,", SmallerText, c),
        KeyBinding::new("ctrl-<", SmallerText, c),
    ]
}

pub(super) fn state(e: &DocEditor<AppShaper>) -> HomeState {
    let letters = e.char_state();
    let (lines, shading) = e.para_frame_shared();
    HomeState {
        raised: letters.raised,
        highlight: letters.highlight,
        symbols: e.symbols_shown(),
        can_sort: e.can_sort(),
        lines,
        shading,
    }
}

/// In a table the button is for the cells, as in Word.
fn put_lines(e: &mut DocEditor<AppShaper>, lines: TextLines) {
    use TextLines as T;
    if e.table_state().is_some() {
        let cells = match lines {
            T::Bottom => CellBorders::Bottom,
            T::Top => CellBorders::Top,
            T::Left => CellBorders::Left,
            T::Right => CellBorders::Right,
            T::None => CellBorders::None,
            T::All => CellBorders::All,
            T::Outside => CellBorders::Outside,
            T::Inside => CellBorders::Inside,
        };
        e.set_cell_borders(cells, BorderPen::default());
        return;
    }
    e.toggle_para_lines(match lines {
        T::Bottom => ParaLines::Bottom,
        T::Top => ParaLines::Top,
        T::Left => ParaLines::Left,
        T::Right => ParaLines::Right,
        T::None => ParaLines::None,
        T::All => ParaLines::All,
        T::Outside => ParaLines::Outside,
        T::Inside => ParaLines::Between,
    });
}

impl DocumentView {
    pub(super) fn home_command(
        &mut self,
        command: HomeCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use HomeCommand as H;
        let text = match command {
            H::PasteText => match ed_ui::clipboard::read(cx).and_then(|c| c.text()) {
                Some(text) => normalize_newlines(&text),
                None => return,
            },
            _ => String::new(),
        };
        if command == H::Symbols {
            if let Some(e) = self.word_mut() {
                e.show_symbols(!e.symbols_shown());
            }
            return cx.notify();
        }
        self.word_edit(window, cx, |e| match command {
            H::Font(name) => e.set_font(name),
            H::Size(half) => e.set_size(f32::from(half) / 2.0),
            H::Color(color) => e.set_color(color),
            H::Highlight(color) => e.set_highlight(color.map(highlight_of)),
            H::LineSpacing(percent) => e.set_line_spacing(f32::from(percent) / 100.0),
            H::ParaSpacing(before, after) => e.set_spacing(before.into(), after.into()),
            H::Case(case) => e.change_case(match case {
                TextCase::Sentence => LetterCase::Sentence,
                TextCase::Lower => LetterCase::Lower,
                TextCase::Upper => LetterCase::Upper,
                TextCase::Words => LetterCase::Words,
                TextCase::Swap => LetterCase::Swap,
            }),
            H::Underline(kind) => e.set_underline(kind.map(|k| match k {
                TextUnderline::Single => UnderlineLook::Plain,
                TextUnderline::Double => UnderlineLook::Double,
                TextUnderline::Thick => UnderlineLook::Thick,
                TextUnderline::Dotted => UnderlineLook::Dotted,
                TextUnderline::Dashed => UnderlineLook::Dashed,
                TextUnderline::Wave => UnderlineLook::Wave,
                TextUnderline::Words => UnderlineLook::Words,
            })),
            H::Raise(up) => e.toggle_raised(up),
            H::Clear => e.clear_format(),
            H::Lines(lines) => put_lines(e, lines),
            H::Shading(color) => match e.table_state() {
                Some(_) => {
                    e.set_cell_fill(color);
                }
                None => e.set_para_shading(color.map(Color::Rgb)),
            },
            H::Sort { numbers, falling } => {
                let by = if numbers {
                    SortBy::Number
                } else {
                    SortBy::Text
                };
                e.sort(by, falling);
            }
            H::PasteText => e.insert_text(&text, "Paste"),
            H::SelectAll => e.select_all(),
            // Done above.
            H::Symbols => {}
        });
    }

    pub(super) fn on_home_keys(div: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        use HomeCommand as H;
        div.on_action(cx.listener(|v, _: &Superscript, w, cx| {
            v.home_command(H::Raise(true), w, cx);
        }))
        .on_action(cx.listener(|v, _: &Subscript, w, cx| {
            v.home_command(H::Raise(false), w, cx);
        }))
        .on_action(cx.listener(|v, _: &ShowSymbols, w, cx| {
            v.home_command(H::Symbols, w, cx);
        }))
        .on_action(cx.listener(|v, _: &ClearLetters, w, cx| {
            v.word_edit(w, cx, |e| e.clear_letters());
        }))
        .on_action(cx.listener(|v, _: &ClearParagraphs, w, cx| {
            v.word_edit(w, cx, |e| e.clear_paragraphs());
        }))
        .on_action(cx.listener(|v, _: &LargerText, w, cx| {
            v.format(FormatCommand::Grow(true), w, cx);
        }))
        .on_action(cx.listener(|v, _: &SmallerText, w, cx| {
            v.format(FormatCommand::Grow(false), w, cx);
        }))
    }
}
