//! What the Layout tab does: paper, margins, columns, breaks, line numbers,
//! hyphenation and the space around paragraphs.

use std::sync::Arc;

use ed_editor::rich::{Divide, DocEditor, SetupScope};
use ed_model::doc::{
    Column, Columns, Hyphenation, LineNumbers, LineRestart, PageSetup, ParaProp, SectionStart,
};
use ed_ui::actions::{
    ColumnKind, LayoutCommand, LayoutDialog, LayoutState, LineCount, ParaSpace, SectionBreak,
};
use gpui::{Context, Window};

use super::{AppShaper, DocumentView, layout_dialogs};

/// Between columns, unless the user says something else.
pub(super) const GAP: i32 = 708;

/// Where words can be divided, by the rules of the language they are in.
pub(super) fn divider() -> Divide {
    use ed_spell::{Language, hyphenate};
    Arc::new(|word| {
        let nepali = word.chars().any(|c| ('\u{900}'..='\u{97f}').contains(&c));
        let language = match nepali {
            true => Language::Nepali,
            false => Language::EnglishUs,
        };
        hyphenate(word, language, Default::default())
    })
}

pub(super) fn scope(whole: bool) -> SetupScope {
    match whole {
        true => SetupScope::WholeDocument,
        false => SetupScope::ThisSection,
    }
}

fn columns(kind: ColumnKind, page: &PageSetup) -> Columns {
    let uneven = |narrow_first| {
        let room = (page.text_width() - GAP).max(3);
        let (narrow, wide) = (room / 3, room - room / 3);
        let widths = match narrow_first {
            true => [narrow, wide],
            false => [wide, narrow],
        };
        Columns::custom(&widths.map(|width| Column { width, gap: GAP }))
            .unwrap_or_else(|| Columns::equal(2, GAP))
    };
    match kind {
        ColumnKind::One => Columns::equal(1, GAP),
        ColumnKind::Two => Columns::equal(2, GAP),
        ColumnKind::Three => Columns::equal(3, GAP),
        ColumnKind::Left => uneven(true),
        ColumnKind::Right => uneven(false),
    }
}

/// Which entry of the list the columns are; `None` for others.
fn kind(page: &PageSetup) -> Option<ColumnKind> {
    let c = &page.columns;
    match (c.own(), c.count) {
        (_, 1) => Some(ColumnKind::One),
        (None, 2) => Some(ColumnKind::Two),
        (None, 3) => Some(ColumnKind::Three),
        (Some([a, b]), _) if near(a.width * 2, b.width) => Some(ColumnKind::Left),
        (Some([a, b]), _) if near(a.width, b.width * 2) => Some(ColumnKind::Right),
        _ => None,
    }
}

fn near(a: i32, b: i32) -> bool {
    (a - b).abs() < 40
}

pub(super) fn state(e: &DocEditor<AppShaper>, page: &PageSetup) -> LayoutState {
    let look = e.paragraph_look();
    let lines = page.line_numbers;
    LayoutState {
        sections: e.has_sections(),
        columns: kind(page),
        lines: lines.map(|l| match l.restart {
            LineRestart::Page => LineCount::EveryPage,
            LineRestart::Section => LineCount::EverySection,
            LineRestart::Never => LineCount::GoesOn,
        }),
        own_lines: lines.is_some_and(|l| l.start != 1 || l.every != 1 || l.distance.is_some()),
        lines_left_out: look.no_line_numbers == Some(true),
        hyphens: e.hyphenation().auto,
        space: ParaSpace {
            left: look.left,
            right: look.right,
            before: look.before,
            after: look.after,
        },
    }
}

fn space(e: &mut DocEditor<AppShaper>, space: ParaSpace) {
    let mut props = Vec::new();
    let mut add = |value: Option<i32>, prop: fn(Option<i32>) -> ParaProp| {
        props.extend(value.map(|v| prop(Some(v))));
    };
    add(space.left, ParaProp::IndentLeft);
    add(space.right, ParaProp::IndentRight);
    add(space.before, ParaProp::SpaceBefore);
    add(space.after, ParaProp::SpaceAfter);
    e.set_paragraph(props);
}

impl DocumentView {
    pub(super) fn layout_command(
        &mut self,
        command: LayoutCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use LayoutCommand as L;
        if let L::Dialog(which) = command {
            return self.layout_dialog(which, window, cx);
        }
        self.word_edit(window, cx, |e| match command {
            L::Paper { size, whole } => {
                e.set_paper(scope(whole), size.0, size.1);
            }
            L::Landscape { on, whole } => {
                e.set_landscape(scope(whole), on);
            }
            L::Margins { sides, whole } => {
                e.set_margins(scope(whole), sides);
            }
            L::Columns { kind, whole } => {
                let new = columns(kind, &e.page_here());
                e.set_columns(scope(whole), new);
            }
            L::Section(start) => {
                e.insert_section_break(match start {
                    SectionBreak::NextPage => SectionStart::NextPage,
                    SectionBreak::Continuous => SectionStart::Continuous,
                    SectionBreak::EvenPage => SectionStart::EvenPage,
                    SectionBreak::OddPage => SectionStart::OddPage,
                });
            }
            L::ColumnBreak => e.column_break(),
            L::WrapBreak => e.wrap_break(),
            L::LineNumbers { count, whole } => {
                let numbers = count.map(|count| LineNumbers {
                    restart: match count {
                        LineCount::EveryPage => LineRestart::Page,
                        LineCount::EverySection => LineRestart::Section,
                        LineCount::GoesOn => LineRestart::Never,
                    },
                    ..LineNumbers::default()
                });
                e.set_line_numbers(scope(whole), numbers);
            }
            L::LeaveOutLineNumbers(out) => e.leave_out_line_numbers(out),
            L::Hyphenate(auto) => {
                let old = e.hyphenation();
                e.set_hyphenation(Hyphenation { auto, ..old });
            }
            L::SoftHyphen => e.soft_hyphen(),
            L::Space(new) => space(e, new),
            // Done above.
            L::Dialog(_) => {}
        });
    }

    fn layout_dialog(&mut self, which: LayoutDialog, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        let Some(e) = self.word() else { return };
        let dialog = match which {
            LayoutDialog::Page(page) => layout_dialogs::page(e, page),
            LayoutDialog::Columns => layout_dialogs::columns(e),
            LayoutDialog::LineNumbers => layout_dialogs::line_numbers(e),
            LayoutDialog::Hyphenation => layout_dialogs::hyphenation(e),
            LayoutDialog::Paragraph => layout_dialogs::paragraph(e),
        };
        dialog.open(view, window, cx);
    }

    /// Makes an edit to be looked at only, instead of the one shown before.
    pub(super) fn try_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut DocEditor<AppShaper>),
    ) {
        self.trying = true;
        self.word_edit(window, cx, f);
        self.trying = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_uneven_columns_are_known_again() {
        let page = PageSetup::a4();
        for k in [
            ColumnKind::One,
            ColumnKind::Two,
            ColumnKind::Three,
            ColumnKind::Left,
            ColumnKind::Right,
        ] {
            let page = PageSetup {
                columns: columns(k, &page),
                ..page
            };
            assert_eq!(kind(&page), Some(k));
        }
        // 9026 twips of text: a third of what the gap leaves.
        let left = columns(ColumnKind::Left, &page);
        let widths: Vec<_> = left.own().unwrap().iter().map(|c| c.width).collect();
        assert_eq!(widths, [2772, 5546]);
    }

    #[test]
    fn words_of_both_languages_are_divided() {
        let divide = divider();
        assert_eq!(divide("hyphenation"), [2, 6]);
        assert!(!divide("विश्वविद्यालय").is_empty());
        for at in divide("विश्वविद्यालय") {
            assert!("विश्वविद्यालय".is_char_boundary(at));
        }
    }
}
