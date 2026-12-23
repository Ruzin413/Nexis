//! What the Word ribbon and the keys for it do: tables, review, notes, page
//! setup, the format painter and zoom.

use std::time::{Duration, Instant};

use ed_editor::rich::{
    BULLETS, BorderPen, Brush, CellBorders, DocEditor, ListChoice, MULTILEVELS, NUMBERINGS,
    TableDesign, TablePart, VAlign,
};
use ed_model::doc::{COLOR_SETS, FONT_SETS, HeaderKind, PageField};
use ed_ui::actions::{
    CellLines, CellVAlign, LayoutCommand, RefsCommand, ReviewCommand, WordList, WordTable,
    WordTableState,
};
use ed_ui::colors::Paint;
use ed_ui::{WordCommand, WordState};
use gpui::{Context, KeyBinding, Window, actions, prelude::*};

use super::bar::BarKind;
use super::{AppShaper, CONTEXT, Doc, DocumentView, headers, home, layout};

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
        EditBookmark,
        InsertDate,
        MarkCitation,
        MarkEntry,
        CheckSpelling,
        ReadAloud,
        SavePart,
        Thesaurus,
        OpenMenu,
        CopyFormat,
        PasteFormat,
        CellTab,
        BulletList,
        NormalStyle,
        Heading1,
        Heading2,
        Heading3,
        StylePane,
        ColumnBreak,
        SoftHyphen,
        Promote,
        Demote,
        IndentMore,
        IndentLess,
    ]
);

pub fn key_bindings() -> Vec<KeyBinding> {
    let c = Some(CONTEXT);
    let mut all = home::key_bindings();
    all.extend(super::equation::key_bindings());
    all.extend([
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
        KeyBinding::new("ctrl-shift-f5", EditBookmark, c),
        KeyBinding::new("alt-shift-d", InsertDate, c),
        KeyBinding::new("alt-shift-x", MarkEntry, c),
        KeyBinding::new("alt-shift-i", MarkCitation, c),
        KeyBinding::new("f7", CheckSpelling, c),
        KeyBinding::new("ctrl-alt-space", ReadAloud, c),
        KeyBinding::new("alt-f3", SavePart, c),
        KeyBinding::new("shift-f7", Thesaurus, c),
        KeyBinding::new("shift-f10", OpenMenu, c),
        KeyBinding::new("ctrl-shift-c", CopyFormat, c),
        KeyBinding::new("ctrl-alt-c", CopyFormat, c),
        KeyBinding::new("ctrl-alt-v", PasteFormat, c),
        KeyBinding::new("ctrl-tab", CellTab, c),
        KeyBinding::new("ctrl-shift-l", BulletList, c),
        KeyBinding::new("ctrl-shift-n", NormalStyle, c),
        KeyBinding::new("ctrl-alt-1", Heading1, c),
        KeyBinding::new("ctrl-alt-2", Heading2, c),
        KeyBinding::new("ctrl-alt-3", Heading3, c),
        KeyBinding::new("ctrl-alt-shift-s", StylePane, c),
        KeyBinding::new("ctrl-shift-enter", ColumnBreak, c),
        KeyBinding::new("ctrl--", SoftHyphen, c),
        KeyBinding::new("alt-shift-left", Promote, c),
        KeyBinding::new("alt-shift-right", Demote, c),
        KeyBinding::new("ctrl-m", IndentMore, c),
        KeyBinding::new("ctrl-shift-m", IndentLess, c),
    ]);
    all
}

/// A second click on the painter this soon keeps it.
const TWICE: Duration = Duration::from_millis(500);

/// The format painter holding a format.
pub(super) struct Painting {
    brush: Brush,
    since: Instant,
    /// Stays until it is put down, not for one selection only.
    keeps: bool,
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
    /// Carries out a command only the Word ribbon has. Those of a tab with
    /// an enum of its own are in the file of that name.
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
            C::List(WordList::StartAt) => return self.open_bar(BarKind::StartAt, window, cx),
            C::Style(i) => return self.use_style(i, window, cx),
            C::NewStyle => return self.open_bar(BarKind::NewStyle, window, cx),
            C::StylePane => {
                self.styles.pane = !self.styles.pane;
                return cx.notify();
            }
            C::FormatPainter => return self.take_brush(cx),
            C::Layout(command) => return self.layout_command(command, window, cx),
            C::View(command) => return self.view_command(command, window, cx),
            C::Home(command) => return self.home_command(command, window, cx),
            C::HeaderFooter(command) => {
                self.show_as(ed_ui::actions::TextView::Print, cx);
                return self.header_command(command, window, cx);
            }
            C::Review(command) => return self.review_command(command, window, cx),
            C::Refs(command) => return self.refs_command(command, window, cx),
            C::Mail(command) => return self.mail_command(command, window, cx),
            C::Design(command) => return self.design_command(command, window, cx),
            C::Object(command) => return self.object_command(command, window, cx),
            C::Equation(command) => return self.equation_command(command, window, cx),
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
            // Done above.
            C::Find
            | C::Replace
            | C::Link
            | C::FormatPainter
            | C::Style(_)
            | C::NewStyle
            | C::StylePane
            | C::Layout(_)
            | C::View(_)
            | C::HeaderFooter(_)
            | C::Home(_)
            | C::Review(_)
            | C::Refs(_)
            | C::Mail(_)
            | C::Object(_)
            | C::Equation(_)
            | C::Design(_) => {}
        });
    }

    /// What the Word ribbon shows.
    /// Shows what a command would do, instead of the one shown before.
    pub fn try_command(
        &mut self,
        command: Option<WordCommand>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            Some(command) => {
                self.trying = true;
                self.word_command(command, window, cx);
                self.trying = false;
            }
            None => {
                if self.word_mut().is_some_and(|e| e.end_trial()) {
                    cx.notify();
                }
            }
        }
    }

    /// Whether the document shows something that is only tried out. The
    /// ribbon and the open menu then stay as they are.
    pub fn is_trial(&self) -> bool {
        matches!(&self.doc, Doc::Word(e) if e.is_trial())
    }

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
            numbering: super::headers::numbering(e),
            tracking: e.is_tracking(),
            review: self.review_state(),
            mail: self.mail_state(),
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
            navigation: self.navigation.is_some(),
            ruler: self.ruler.shown,
            grid: e.grid_shown(),
            view: super::viewing::shown_as(e.page_view()),
            split: self.split.is_some(),
            outline_level: e.outline_level(),
            outline_folded: e.outline_folded(),
            whole_theme: e.theme().set(),
            effects: e.theme().effect_set(),
            colors: place(COLOR_SETS.iter().map(|s| s.0), &e.theme().color_name),
            fonts: place(FONT_SETS.iter().map(|s| s.0), &e.theme().font_name),
            style_set: e.style_set(),
            para_spacing: e.para_spacing(),
            theme: e.theme().colors,
            page_color: e.page_color().map_or(Paint::Clear, Paint::Rgb),
            watermark: e.watermark().is_some(),
            page_borders: !page.borders.is_empty(),
            object: self.object_state(),
            equation: super::equation::state(e),
            cover: e.has_cover(),
            can_drop_cap: e.can_drop_cap(),
            drop_cap: e.drop_cap().map(|c| c.in_margin),
            layout: layout::state(e, &page),
            header: headers::state(e),
            home: home::state(e),
            numbered: e.has_page_numbers(),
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

    // ---- Keys ----

    fn cell_tab(&mut self, _: &CellTab, w: &mut Window, cx: &mut Context<Self>) {
        self.word_edit(w, cx, |e| e.type_text("\t"));
    }

    /// Esc puts the painter down, leaves a header or a note, and closes the
    /// bar, one after the other; elsewhere it is for others to use.
    pub(super) fn escape(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.close_menu(w, cx) {
            return;
        }
        let inside =
            |e: &DocEditor<AppShaper>| e.header_open().is_some() || e.note_open().is_some();
        if self.escape_reading(w, cx) || self.object_escape(cx) {
            // It was for a picture or shape.
        } else if self.painting.take().is_some() {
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
        } else if self.reads() {
            self.show_as(ed_ui::actions::TextView::Print, cx);
        } else {
            cx.propagate();
        }
    }

    pub(super) fn on_commands(div: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        let div = super::equation::on_keys(div, cx);
        let div = div.on_action(cx.listener(|v, _: &OpenMenu, w, cx| v.menu_at_caret(w, cx)));
        macro_rules! commands {
            ($($action:ident => $command:expr,)*) => {
                div $(.on_action(cx.listener(|v, _: &$action, w, cx| {
                    v.word_command($command, w, cx)
                })))*
            };
        }
        use WordCommand as C;
        commands!(
            Find => C::Find,
            Replace => C::Replace,
            StylePane => C::StylePane,
            ColumnBreak => C::Layout(LayoutCommand::ColumnBreak),
            SoftHyphen => C::Layout(LayoutCommand::SoftHyphen),
            ToggleTracking => C::Review(ReviewCommand::ToggleTracking),
            NewComment => C::Review(ReviewCommand::NewComment),
            Footnote => C::Refs(RefsCommand::Footnote),
            Endnote => C::Refs(RefsCommand::Endnote),
            UpdateFields => C::Refs(RefsCommand::UpdateFields),
            EditBookmark => C::Refs(RefsCommand::Bookmark),
            InsertDate => C::Refs(RefsCommand::DateTime),
            MarkEntry => C::Refs(RefsCommand::MarkEntry),
            MarkCitation => C::Refs(RefsCommand::MarkCitation),
            CheckSpelling => C::Review(ReviewCommand::Spelling),
            ReadAloud => C::Review(ReviewCommand::ReadAloud),
            SavePart => C::Refs(RefsCommand::SavePart),
            Thesaurus => C::Review(ReviewCommand::Thesaurus),
        )
        .on_action(cx.listener(|v, _: &EditLink, w, cx| {
            v.word_command(WordCommand::Link, w, cx);
        }))
        .on_action(cx.listener(|v, _: &FindNext, w, cx| v.find_again(true, w, cx)))
        .on_action(cx.listener(|v, _: &FindPrevious, w, cx| {
            if v.is_finding() {
                v.find_again(false, w, cx);
            } else {
                // Its other use, as in Word.
                v.word_edit(w, cx, |e| e.next_case());
            }
        }))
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
