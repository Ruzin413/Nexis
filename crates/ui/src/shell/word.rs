//! The Word ribbon: its tabs and what they share. Every tab is in a file of
//! its own.

use std::rc::Rc;

use gpui::{Context, Div, SharedString, Stateful, div, prelude::*, px};

use super::ribbon::Act;
use super::word_design::DesignMenu;
use super::word_table::TableMenu;
use super::{Click, Menu, Shell, ShellEvent, big, button, column, enable, icon};
use crate::actions::{WordCatalog, WordCommand, WordState};
use crate::theme::{self, rgb};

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

/// The tabs that are always there, in the order shown.
const TABS: [(usize, &str); 8] = [
    (0, "File"),
    (HOME_TAB, "Home"),
    (INSERT_TAB, "Insert"),
    (DESIGN_TAB, "Design"),
    (LAYOUT_TAB, "Layout"),
    (REFS_TAB, "References"),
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
    /// The pages are shown with a theme that the mouse is over.
    pub trying: bool,
    /// The tab shown before the header was opened.
    pub before_header: usize,
    /// The style whose look the pages show while the mouse is on its card.
    pub style_tried: Option<usize>,
}

impl Ribbon {
    /// Percent.
    pub fn zoom(&self) -> u16 {
        self.state.zoom
    }
}

/// The lists of the ribbon. Every tab has an enum of its own for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WordMenu {
    /// The grid that inserts a table.
    NewTable,
    Design(DesignMenu),
    Table(TableMenu),
}

/// A label, its command, whether it is chosen, and a colour beside it.
pub(super) type Entry = (SharedString, WordCommand, bool, Option<Option<u32>>);

pub(super) fn plain(label: impl Into<SharedString>, command: WordCommand) -> Entry {
    (label.into(), command, false, None)
}

/// A button for one line of the ribbon, which has room for three below each
/// other.
pub(super) fn row(id: &'static str, name: &str, click: Option<Click>) -> Stateful<Div> {
    button(id, click)
        .flex()
        .items_center()
        .gap_1p5()
        .px_1p5()
        .h(px(22.))
        .child(icon(name, 14., theme::TEXT))
}

/// Shows on the page what `command` would do, until [`end_try`].
pub(super) fn try_out(command: WordCommand) -> Act {
    Act::Event(ShellEvent::TryWord(Some(command)))
}

pub(super) fn end_try() -> Act {
    Act::Event(ShellEvent::TryWord(None))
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
            LAYOUT_TAB => Some(self.word_layout_groups()),
            OBJECT_TAB => Some(self.word_object_groups()),
            HEADER_TAB => Some(self.word_header_groups()),
            REFS_TAB => Some(self.word_refs_groups()),
            REVIEW_TAB => Some(self.word_review_groups()),
            VIEW_TAB => Some(self.word_view_groups()),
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
        there.chain(header).collect()
    }

    pub(super) fn word(&self, command: WordCommand, cx: &mut Context<Self>) -> Click {
        Box::new(cx.listener(move |this, _, _, cx| {
            this.menu = None;
            cx.emit(ShellEvent::Word(command));
            cx.notify();
        }))
    }

    /// The entries of a list. A tab may draw a list itself, or give its
    /// entries as [`Entry`].
    pub(super) fn word_entries(
        &self,
        menu: WordMenu,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let items = match menu {
            WordMenu::NewTable => return self.word_table_sizes(cx),
            WordMenu::Design(menu) => return self.word_theme_entries(menu, cx),
            WordMenu::Table(menu) => self.table_menu_items(menu),
        };
        // Lists where something is chosen have a tick for it.
        let ticks = items.iter().any(|e| e.2) || menu == WordMenu::Table(TableMenu::Parts);
        let entry = |(i, (label, command, on, swatch)): (usize, Entry)| {
            enable(
                div()
                    .id(("word-entry", i))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .when(ticks, |d| {
                        let tick = on.then(|| icon("check", 12., theme::TEXT));
                        d.child(div().flex_none().size(px(12.)).children(tick))
                    })
                    .children(swatch.map(|c| {
                        div()
                            .flex_none()
                            .size(px(14.))
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .bg(rgb(c.unwrap_or(theme::SURFACE)))
                    }))
                    .child(label),
                Some(self.word(command, cx)),
                rgb(theme::HOVER),
            )
        };
        items.into_iter().enumerate().map(entry).collect()
    }

    /// The styles, themes and fonts that the document offers.
    pub fn set_word_catalog(&mut self, catalog: Rc<WordCatalog>, cx: &mut Context<Self>) {
        if !Rc::ptr_eq(&self.word_ribbon.catalog, &catalog) {
            self.word_ribbon.catalog = catalog;
            cx.notify();
        }
    }

    /// A labelled button for a command, shown pressed when `on`.
    pub(super) fn word_button(
        &self,
        id: &'static str,
        name: &str,
        label: &'static str,
        (can, on): (bool, bool),
        command: WordCommand,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        row(id, name, can.then(|| self.word(command, cx)))
            .child(label)
            .when(on, |d| d.bg(rgb(theme::PRESSED)))
    }

    /// A labelled button that opens a list.
    pub(super) fn word_menu(
        &self,
        id: &'static str,
        name: &str,
        label: impl Into<SharedString>,
        menu: WordMenu,
        cx: &mut Context<Self>,
    ) -> Div {
        let menu = Menu::Word(menu);
        let button = row(id, name, Some(self.toggle_menu(menu, cx)));
        column()
            .child(
                button
                    .child(label.into())
                    .child(icon("chevron-down", 12., theme::MUTED)),
            )
            .children(self.menu_list(menu, cx))
    }

    /// A big button for a command.
    pub(super) fn word_big(
        &self,
        id: &'static str,
        name: &str,
        label: &'static str,
        can: bool,
        command: WordCommand,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        big(id, name, label, can.then(|| self.word(command, cx)))
    }

    /// The ribbon of the tabs after Home.
    pub(super) fn word_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        match self.tab {
            DESIGN_TAB => self.word_design_tab(bar, cx),
            _ => self.word_table_ribbon(bar, cx),
        }
    }
}
