//! What the Word ribbon and the keys for it do: tables, review, notes, page
//! setup, the format painter and zoom.

use std::time::{Duration, Instant};

use ed_editor::rich::{
    BULLETS, BorderPen, Brush, CellBorders, DocEditor, ListChoice, MULTILEVELS, NUMBERINGS,
    SetupScope, TableDesign, TablePart, VAlign,
};
use ed_model::doc::{COLOR_SETS, FONT_SETS, HeaderKind, NoteKind, PageField, SectionStart};
use ed_ui::actions::{CellLines, CellVAlign, SectionBreak, WordList, WordTable, WordTableState};
use ed_ui::{WordCommand, WordState};
use gpui::{Context, KeyBinding, Window, actions, prelude::*};

use super::bar::BarKind;
use super::styles::ThemeSet;
use super::{AppShaper, CONTEXT, Doc, DocumentView};

actions!(
    document,
    [
        Find,
        Replace,
        FindNext,
        FindPrevious,
        EditLink,
        ToggleTracking,
        NewComment,
        Footnote,
        Endnote,
        UpdateFields,
        CopyFormat,
        PasteFormat,
        CellTab,
        BulletList,
        NormalStyle,
        Heading1,
        Heading2,
        Heading3,
        StylePane,
        Promote,
        Demote,
        IndentMore,
        IndentLess,
    ]
);

pub fn key_bindings() -> Vec<KeyBinding> {
    let c = Some(CONTEXT);
    vec![
        KeyBinding::new("ctrl-f", Find, c),
        KeyBinding::new("ctrl-h", Replace, c),
        KeyBinding::new("f3", FindNext, c),
        KeyBinding::new("shift-f3", FindPrevious, c),
        KeyBinding::new("ctrl-k", EditLink, c),
        KeyBinding::new("ctrl-shift-e", ToggleTracking, c),
        KeyBinding::new("ctrl-alt-m", NewComment, c),
        KeyBinding::new("ctrl-alt-f", Footnote, c),
        KeyBinding::new("ctrl-alt-d", Endnote, c),
        KeyBinding::new("f9", UpdateFields, c),
        KeyBinding::new("ctrl-shift-c", CopyFormat, c),
        KeyBinding::new("ctrl-shift-v", PasteFormat, c),
        KeyBinding::new("ctrl-tab", CellTab, c),
        KeyBinding::new("ctrl-shift-l", BulletList, c),
        KeyBinding::new("ctrl-shift-n", NormalStyle, c),
        KeyBinding::new("ctrl-alt-1", Heading1, c),
        KeyBinding::new("ctrl-alt-2", Heading2, c),
        KeyBinding::new("ctrl-alt-3", Heading3, c),
        KeyBinding::new("ctrl-alt-shift-s", StylePane, c),
        KeyBinding::new("alt-shift-left", Promote, c),
        KeyBinding::new("alt-shift-right", Demote, c),
        KeyBinding::new("ctrl-m", IndentMore, c),
        KeyBinding::new("ctrl-shift-m", IndentLess, c),
    ]
}

pub(super) const MIN_ZOOM: f32 = 0.2;
pub(super) const MAX_ZOOM: f32 = 5.0;

/// A second click on the painter this soon keeps it.
const TWICE: Duration = Duration::from_millis(500);

/// The format painter holding a format.
pub(super) struct Painting {
    brush: Brush,
    since: Instant,
    /// Stays until it is put down, not for one selection only.
    keeps: bool,
}

fn scope(whole: bool) -> SetupScope {
    match whole {
        true => SetupScope::WholeDocument,
        false => SetupScope::ThisSection,
    }
}

fn table(e: &mut DocEditor<AppShaper>, command: WordTable) {
    use WordTable as T;
    match command {
        T::RowAbove => e.insert_rows(false),
        T::RowBelow => e.insert_rows(true),
        T::ColumnLeft => e.insert_columns(false),
        T::ColumnRight => e.insert_columns(true),
        T::DeleteRows => e.delete_rows(),
        T::DeleteColumns => e.delete_columns(),
        T::DeleteTable => e.delete_table(),
        T::Merge => e.merge_cells(),
        T::Split { columns, rows } => e.split_cell(columns, rows),
        T::Fill(color) => e.set_cell_fill(color),
        T::VAlign(a) => e.set_cell_align(match a {
            CellVAlign::Top => VAlign::Top,
            CellVAlign::Middle => VAlign::Middle,
            CellVAlign::Bottom => VAlign::Bottom,
        }),
        T::Lines(lines) => {
            let lines = match lines {
                CellLines::None => CellBorders::None,
                CellLines::All => CellBorders::All,
                CellLines::Outside => CellBorders::Outside,
                CellLines::Inside => CellBorders::Inside,
                CellLines::Top => CellBorders::Top,
                CellLines::Bottom => CellBorders::Bottom,
                CellLines::Left => CellBorders::Left,
                CellLines::Right => CellBorders::Right,
            };
            e.set_cell_borders(lines, BorderPen::default())
        }
        T::EvenColumns => e.even_columns(),
        T::Design(i) => TableDesign::ALL
            .get(i)
            .is_some_and(|d| e.set_table_design(*d)),
        T::Part(i) => TablePart::ALL
            .get(i)
            .is_some_and(|p| e.toggle_table_part(*p)),
        T::RepeatHeader => e.toggle_repeated_rows(),
    };
}

fn place(mut names: impl Iterator<Item = &'static str>, name: &str) -> Option<usize> {
    names.position(|n| n == name)
}

fn list(e: &mut DocEditor<AppShaper>, command: WordList) {
    let choice = match command {
        WordList::Bullet(i) => BULLETS.get(i).map(|b| ListChoice::Bullet(b)),
        WordList::Number(i) => NUMBERINGS
            .get(i)
            .map(|(c, end)| ListChoice::Number(*c, end)),
        WordList::Levels(i) => MULTILEVELS.get(i).map(|p| ListChoice::Levels(*p)),
        WordList::Remove => return e.remove_list(),
        WordList::Restart => {
            e.restart_list(1);
            return;
        }
        WordList::Continue => {
            e.continue_list();
            return;
        }
        WordList::Headings { devanagari } => return e.number_headings(devanagari),
        // Asked for in the bar.
        WordList::StartAt => None,
    };
    if let Some(choice) = choice {
        e.set_list(choice);
    }
}

impl DocumentView {
    /// Carries out a command only the Word ribbon has.
    pub fn word_command(
        &mut self,
        command: WordCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use WordCommand as C;
        match command {
            C::Find => return self.open_bar(BarKind::Find, window, cx),
            C::Replace => return self.open_bar(BarKind::Replace, window, cx),
            C::Link => return self.open_bar(BarKind::Link, window, cx),
            C::WordCount => return self.open_bar(BarKind::Count, window, cx),
            C::List(WordList::StartAt) => return self.open_bar(BarKind::StartAt, window, cx),
            C::Style(i) => return self.use_style(i, window, cx),
            C::NewStyle => return self.open_bar(BarKind::NewStyle, window, cx),
            C::StylePane => {
                self.styles.pane = !self.styles.pane;
                return cx.notify();
            }
            C::TryColors(i) => return self.try_theme(Some(ThemeSet::Colors(i)), cx),
            C::TryFonts(i) => return self.try_theme(Some(ThemeSet::Fonts(i)), cx),
            C::EndTry => return self.try_theme(None, cx),
            C::NewComment => return self.draft_comment(window, cx),
            C::NextComment | C::PreviousComment => {
                let found = self
                    .word_mut()
                    .and_then(|e| e.next_comment(command == C::NextComment));
                return self.choose_comment(found, window, cx);
            }
            C::FormatPainter => return self.take_brush(cx),
            C::Zoom(percent) => return self.set_zoom(f32::from(percent) / 100.0, None, cx),
            _ => {}
        }
        self.word_edit(window, cx, |e| match command {
            C::Header => e.open_header(HeaderKind::Header),
            C::Footer => e.open_header(HeaderKind::Footer),
            C::CloseHeader => e.close_header(),
            C::PageNumber => e.insert_page_field(PageField::Page),
            C::PageCount => e.insert_page_field(PageField::PageCount),
            C::PageBreak => e.page_break(),
            C::InsertTable { rows, columns } => {
                e.insert_table(rows, columns);
            }
            C::Table(command) => table(e, command),
            C::List(command) => list(e, command),
            C::UpdateStyle => {
                e.update_style();
            }
            C::ThemeColors(_) | C::ThemeFonts(_) => {
                let set = match command {
                    C::ThemeColors(i) => ThemeSet::Colors(i),
                    C::ThemeFonts(i) => ThemeSet::Fonts(i),
                    _ => return,
                };
                if let Some(theme) = set.of(e.theme()) {
                    e.set_theme(theme);
                }
            }
            C::ToggleTracking => e.set_tracking(!e.is_tracking()),
            C::Accept | C::Reject => {
                e.settle_here(command == C::Accept);
            }
            C::AcceptAll => e.settle_all(true),
            C::RejectAll => e.settle_all(false),
            C::NextChange => {
                e.next_change(true);
            }
            C::PreviousChange => {
                e.next_change(false);
            }
            C::DeleteComment => {
                if let Some(id) = e.comment_here() {
                    e.delete_comment(id);
                }
            }
            C::Footnote => {
                e.add_note(NoteKind::Footnote);
            }
            C::Endnote => {
                e.add_note(NoteKind::Endnote);
            }
            C::Contents => {
                e.insert_contents("Contents");
            }
            C::UpdateFields => e.update_fields(),
            C::Paper { size, whole } => {
                e.set_paper(scope(whole), size.0, size.1);
            }
            C::Landscape { on, whole } => {
                e.set_landscape(scope(whole), on);
            }
            C::Margins { sides, whole } => {
                e.set_margins(scope(whole), sides);
            }
            C::Section(start) => {
                e.insert_section_break(match start {
                    SectionBreak::NextPage => SectionStart::NextPage,
                    SectionBreak::Continuous => SectionStart::Continuous,
                    SectionBreak::EvenPage => SectionStart::EvenPage,
                    SectionBreak::OddPage => SectionStart::OddPage,
                });
            }
            // Done above.
            C::Find
            | C::Replace
            | C::Link
            | C::WordCount
            | C::Style(_)
            | C::NewStyle
            | C::StylePane
            | C::TryColors(_)
            | C::TryFonts(_)
            | C::EndTry
            | C::NewComment
            | C::NextComment
            | C::PreviousComment
            | C::FormatPainter
            | C::Zoom(_) => {}
        });
    }

    /// What the Word ribbon shows.
    pub fn word_state(&self) -> WordState {
        let Doc::Word(e) = &self.doc else {
            return WordState::default();
        };
        let page = e.page_here();
        let turned = page.width > page.height;
        WordState {
            table: e.table_state().map(|t| WordTableState {
                several: t.several,
                parts: TablePart::ALL.map(|p| t.parts.contains(&p)),
                design: t
                    .design
                    .and_then(|d| TableDesign::ALL.iter().position(|x| *x == d)),
                repeats: t.repeats,
            }),
            can_insert_table: e.can_insert_table(),
            tracking: e.is_tracking(),
            can_comment: e.can_comment(),
            in_comment: e.comment_here().is_some(),
            can_note: e.can_add_note(),
            painting: self.painting.is_some(),
            paper: match turned {
                true => (page.height, page.width),
                false => (page.width, page.height),
            },
            landscape: turned,
            margins: [page.top, page.bottom, page.left, page.right],
            zoom: (self.zoom * 100.0).round() as u16,
            list: Some(e.list_state()).filter(|l| l.on).map(|l| l.numbered),
            numbered_headings: e.headings_numbered(),
            style: self.style_here(),
            style_pane: self.styles.pane,
            colors: place(COLOR_SETS.iter().map(|s| s.0), &e.theme().color_name),
            fonts: place(FONT_SETS.iter().map(|s| s.0), &e.theme().font_name),
        }
    }

    // ---- Format painter ----

    fn take_brush(&mut self, cx: &mut Context<Self>) {
        let old = self.painting.take();
        self.painting = match old {
            Some(p) if !p.keeps && p.since.elapsed() < TWICE => Some(Painting { keeps: true, ..p }),
            Some(_) => None,
            None => self.word().map(|e| Painting {
                brush: e.pick_format(),
                since: Instant::now(),
                keeps: false,
            }),
        };
        cx.notify();
    }

    /// Puts the format on what the mouse has just selected.
    pub(super) fn paint_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.painting.take() else {
            return;
        };
        self.word_edit(window, cx, |e| e.put_format(&p.brush));
        self.painting = Some(p).filter(|p| p.keeps);
    }

    fn copy_format(&mut self, _: &CopyFormat, _: &mut Window, _: &mut Context<Self>) {
        self.copied_format = self.word().map(|e| e.pick_format());
    }

    fn paste_format(&mut self, _: &PasteFormat, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(brush) = self.copied_format.clone() {
            self.word_edit(w, cx, |e| e.put_format(&brush));
        }
    }

    // ---- Zoom ----

    /// Shows the page at `zoom` times its size; the text at `y` below the
    /// top of the view, or else its top, stays where it is.
    pub(super) fn set_zoom(&mut self, zoom: f32, y: Option<f32>, cx: &mut Context<Self>) {
        let new = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let (old, height) = (self.zoom, self.viewport.1);
        if let Doc::Word(e) = &mut self.doc
            && new != old
        {
            let y = y.unwrap_or(0.0);
            self.zoom = new;
            e.set_viewport(height / new);
            e.scroll_by(y / old - y / new);
            cx.notify();
        }
    }

    // ---- Keys ----

    fn cell_tab(&mut self, _: &CellTab, w: &mut Window, cx: &mut Context<Self>) {
        self.word_edit(w, cx, |e| e.type_text("\t"));
    }

    /// Esc puts the painter down, leaves a header or a note, and closes the
    /// bar, one after the other; elsewhere it is for others to use.
    pub(super) fn escape(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let inside =
            |e: &DocEditor<AppShaper>| e.header_open().is_some() || e.note_open().is_some();
        if self.painting.take().is_some() {
            cx.notify();
        } else if self.word().is_some_and(inside) {
            self.word_edit(w, cx, |e| {
                // From a note back to its number in the text.
                if !e.go_to_reference() {
                    e.close_header();
                }
            });
        } else if self.bar.is_some() {
            self.close_bar(w, cx);
        } else {
            cx.propagate();
        }
    }

    pub(super) fn on_commands(div: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        macro_rules! commands {
            ($($action:ident)*) => {
                div $(.on_action(cx.listener(|v, _: &$action, w, cx| {
                    v.word_command(WordCommand::$action, w, cx)
                })))*
            };
        }
        commands!(Find Replace StylePane ToggleTracking NewComment Footnote Endnote UpdateFields)
            .on_action(cx.listener(|v, _: &EditLink, w, cx| {
                v.word_command(WordCommand::Link, w, cx);
            }))
            .on_action(cx.listener(|v, _: &FindNext, w, cx| v.find_again(true, w, cx)))
            .on_action(cx.listener(|v, _: &FindPrevious, w, cx| v.find_again(false, w, cx)))
            .on_action(cx.listener(Self::copy_format))
            .on_action(cx.listener(Self::paste_format))
            .on_action(cx.listener(Self::cell_tab))
            .on_action(cx.listener(|v, _: &NormalStyle, w, cx| v.style_named("Normal", w, cx)))
            .on_action(cx.listener(|v, _: &Heading1, w, cx| v.style_named("Heading 1", w, cx)))
            .on_action(cx.listener(|v, _: &Heading2, w, cx| v.style_named("Heading 2", w, cx)))
            .on_action(cx.listener(|v, _: &Heading3, w, cx| v.style_named("Heading 3", w, cx)))
            .on_action(cx.listener(|v, _: &BulletList, w, cx| {
                v.word_edit(w, cx, |e| e.toggle_bullets());
            }))
            .on_action(cx.listener(|v, _: &Promote, w, cx| {
                v.word_edit(w, cx, |e| e.promote(true));
            }))
            .on_action(cx.listener(|v, _: &IndentMore, w, cx| {
                v.word_edit(w, cx, |e| e.indent(true));
            }))
            .on_action(cx.listener(|v, _: &IndentLess, w, cx| {
                v.word_edit(w, cx, |e| e.indent(false));
            }))
            .on_action(cx.listener(|v, _: &Demote, w, cx| {
                v.word_edit(w, cx, |e| e.promote(false));
            }))
    }
}

#[cfg(test)]
mod tests {
    use ed_ui::actions;

    use super::*;

    /// The ribbon names what the editor offers by its place.
    #[test]
    fn the_lists_of_the_ribbon_are_those_of_the_editor() {
        assert_eq!(actions::BULLETS.map(|b| b.0), BULLETS);
        let shaper = AppShaper(Box::new(ed_text::TextShaper::bundled().unwrap()));
        let mut e = DocEditor::new(shaper, Default::default());
        let label = |e: &DocEditor<AppShaper>| {
            let id = e.doc().body()[0];
            e.doc().list_label(id).unwrap()
        };
        for (i, name) in actions::NUMBERINGS.iter().enumerate() {
            list(&mut e, WordList::Number(i));
            assert_eq!(name.split("  ").next().unwrap(), label(&e));
        }
        for (i, name) in actions::MULTILEVELS.iter().enumerate() {
            list(&mut e, WordList::Levels(i));
            for (level, name) in (0..).zip(name.split("   ")) {
                e.set_level(level);
                assert_eq!(name, label(&e));
            }
            e.set_level(0);
        }
    }
}
