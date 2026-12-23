//! The Word ribbon: its tabs and what they share. Every tab is in a file of
//! its own.

use std::rc::Rc;

use gpui::{Context, Div, SharedString, Stateful};

use super::ribbon::Act;
use super::{Click, Shell, ShellEvent};
use crate::actions::{EquationCommand, MailColumns, TextView, WordCatalog, WordCommand, WordState};

const HOME_TAB: usize = 1;
const INSERT_TAB: usize = 2;
const DESIGN_TAB: usize = 3;
const LAYOUT_TAB: usize = 4;
const REFS_TAB: usize = 5;
const REVIEW_TAB: usize = 6;
const VIEW_TAB: usize = 7;
/// Only while the caret is in a table.
const TABLE_TAB: usize = 8;
/// Only while a picture or shape is selected.
const OBJECT_TAB: usize = 9;
/// Only while a header or footer is edited.
const HEADER_TAB: usize = 10;
pub(super) const MAIL_TAB: usize = 11;
/// Only while the caret is in an equation.
const EQUATION_TAB: usize = 14;
/// Only while the document is shown as an outline.
const OUTLINE_TAB: usize = 13;

/// The tabs that are always there, in the order shown.
const TABS: [(usize, &str); 9] = [
    (0, "File"),
    (HOME_TAB, "Home"),
    (INSERT_TAB, "Insert"),
    (DESIGN_TAB, "Design"),
    (LAYOUT_TAB, "Layout"),
    (REFS_TAB, "References"),
    (MAIL_TAB, "Mailings"),
    (REVIEW_TAB, "Review"),
    (VIEW_TAB, "View"),
];

/// What the Word ribbon shows.
#[derive(Default)]
pub(super) struct Ribbon {
    pub state: WordState,
    /// Rows and columns under the mouse in the Table list.
    pub table: (usize, usize),
    /// Page setup is for the whole document, not the caret's section.
    pub whole: bool,
    pub catalog: Rc<WordCatalog>,
    pub mail_columns: MailColumns,
    /// The tab shown before the header was opened.
    pub before_header: usize,
    /// The tab shown before an equation was begun.
    pub before_equation: usize,
    /// The style whose look the pages show while the mouse is on its card.
    pub style_tried: Option<usize>,
}

impl Ribbon {
    /// Percent.
    pub fn zoom(&self) -> u16 {
        self.state.zoom
    }
}

/// The lists that are drawn by their owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WordMenu {
    /// The grid that inserts a table.
    NewTable,
}

/// A label, its command, whether it is chosen, and a colour beside it.
pub(super) type Entry = (SharedString, WordCommand, bool, Option<Option<u32>>);

pub(super) fn plain(label: impl Into<SharedString>, command: WordCommand) -> Entry {
    (label.into(), command, false, None)
}

/// Shows on the page what `command` would do, until [`end_try`].
pub(super) fn try_out(command: WordCommand) -> Act {
    Act::Event(ShellEvent::TryWord(Some(command)))
}

pub(super) fn end_try() -> Act {
    Act::Event(ShellEvent::TryWord(None))
}

pub(super) fn equation(command: EquationCommand) -> Act {
    WordCommand::Equation(command).into()
}

impl Shell {
    /// The groups of a tab, for [`super::ribbon`]. `None`: not yet, the tab
    /// is still drawn in the old way.
    pub(super) fn word_groups(
        &self,
        tab: usize,
        _cx: &mut Context<Self>,
    ) -> Option<Vec<super::ribbon::Group>> {
        match tab {
            HOME_TAB => Some(self.word_home_groups()),
            INSERT_TAB => Some(self.word_insert_groups()),
            DESIGN_TAB => Some(self.word_design_groups()),
            LAYOUT_TAB => Some(self.word_layout_groups()),
            TABLE_TAB => Some(self.word_table_groups()),
            OBJECT_TAB => Some(self.word_object_groups()),
            EQUATION_TAB => {
                let state = self.word_ribbon.state.equation.unwrap_or_default();
                Some(super::equation::groups(state, equation))
            }
            HEADER_TAB => Some(self.word_header_groups()),
            REFS_TAB => Some(self.word_refs_groups()),
            MAIL_TAB => Some(self.word_mail_groups()),
            REVIEW_TAB => Some(self.word_review_groups()),
            VIEW_TAB => Some(self.word_view_groups()),
            OUTLINE_TAB => Some(super::word_outline::groups(&self.word_ribbon.state)),
            _ => None,
        }
    }

    /// What is chosen in the Word document, for its ribbon.
    pub fn set_word_state(&mut self, state: WordState, cx: &mut Context<Self>) {
        if self.word_ribbon.state != state {
            let before = std::mem::replace(&mut self.word_ribbon.state, state);
            match (before.header, state.header) {
                (None, Some(_)) => {
                    self.word_ribbon.before_header = self.tab;
                    self.tab = HEADER_TAB;
                }
                (Some(_), None) if self.tab == HEADER_TAB => {
                    self.tab = self.word_ribbon.before_header;
                }
                _ => {}
            }
            match (before.equation, self.word_ribbon.state.equation) {
                // A new one: here is what goes into it.
                (None, Some(e)) if e.empty => {
                    self.word_ribbon.before_equation = self.tab;
                    self.tab = EQUATION_TAB;
                }
                (Some(_), None) if self.tab == EQUATION_TAB => {
                    self.tab = self.word_ribbon.before_equation;
                }
                _ => {}
            }
            let outline = |s: &WordState| s.view == TextView::Outline;
            match (outline(&before), outline(&self.word_ribbon.state)) {
                (false, true) => self.tab = OUTLINE_TAB,
                (true, false) if self.tab == OUTLINE_TAB => self.tab = VIEW_TAB,
                _ => {}
            }
            // The tab went with what it was for.
            if !self.word_tabs().iter().any(|t| t.0 == self.tab) {
                self.tab = HOME_TAB;
                self.menu = None;
            }
            cx.notify();
        }
    }

    pub(super) fn word_tabs(&self) -> Vec<(usize, &'static str)> {
        let table = self.word_ribbon.state.table.map(|_| (TABLE_TAB, "Table"));
        let object = self.word_object_tab().map(|name| (OBJECT_TAB, name));
        let header = self.word_ribbon.state.header;
        let header = header.map(|_| (HEADER_TAB, "Header & Footer"));
        let there = TABS.into_iter().chain(table).chain(object);
        let outline = self.word_ribbon.state.view == TextView::Outline;
        let outline = outline.then_some((OUTLINE_TAB, "Outline"));
        let equation = self.word_ribbon.state.equation;
        let equation = equation.map(|_| (EQUATION_TAB, "Equation"));
        there.chain(header).chain(equation).chain(outline).collect()
    }

    pub(super) fn word(&self, command: WordCommand, cx: &mut Context<Self>) -> Click {
        Box::new(cx.listener(move |this, _, _, cx| {
            this.menu = None;
            cx.emit(ShellEvent::Word(command));
            cx.notify();
        }))
    }

    /// The entries of a list that its owner draws.
    pub(super) fn word_entries(
        &self,
        menu: WordMenu,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        match menu {
            WordMenu::NewTable => self.word_table_sizes(cx),
        }
    }

    /// The styles, themes and fonts that the document offers.
    pub fn set_word_catalog(&mut self, catalog: Rc<WordCatalog>, cx: &mut Context<Self>) {
        if !Rc::ptr_eq(&self.word_ribbon.catalog, &catalog) {
            self.word_ribbon.catalog = catalog;
            cx.notify();
        }
    }
}
