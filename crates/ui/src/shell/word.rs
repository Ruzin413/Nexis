//! The ribbon tabs only Word has: Insert, Layout, Review, View, and Table
//! while the caret is in one.

use std::rc::Rc;

use gpui::{Context, Div, FontWeight, SharedString, Stateful, div, prelude::*, px};

use super::{
    Click, HIGHLIGHTS, Menu, SHAPE_COLORS, Shell, ShellEvent, big, button, column, enable, group,
    icon,
};
use crate::actions::{
    BULLETS, CellLines, CellVAlign, MULTILEVELS, NUMBERINGS, SectionBreak, TABLE_DESIGNS,
    TABLE_PARTS, WordCatalog, WordCommand, WordList, WordState, WordStyle, WordTable,
};
use crate::theme::{self, rgb};

const INSERT_TAB: usize = 2;
const LAYOUT_TAB: usize = 3;
const REVIEW_TAB: usize = 4;
const VIEW_TAB: usize = 5;
/// After every tab the other ribbons have.
const TABLE_TAB: usize = 7;

const TABLE_ROWS: usize = 8;
const TABLE_COLUMNS: usize = 10;

/// Name, width and height in twips.
const PAPERS: [(&str, (i32, i32)); 6] = [
    ("A4", (11906, 16838)),
    ("Letter", (12240, 15840)),
    ("Legal", (12240, 20160)),
    ("A3", (16838, 23811)),
    ("A5", (8391, 11906)),
    ("B5", (9979, 14175)),
];
/// Name and the top, bottom, left and right margins in twips.
const MARGINS: [(&str, [i32; 4]); 4] = [
    ("Normal: 2.54 cm", [1440, 1440, 1440, 1440]),
    ("Narrow: 1.27 cm", [720, 720, 720, 720]),
    ("Moderate: 2.54 and 1.91 cm", [1440, 1440, 1080, 1080]),
    ("Wide: 2.54 and 5.08 cm", [1440, 1440, 2880, 2880]),
];
const ZOOMS: [u16; 8] = [50, 75, 90, 100, 125, 150, 200, 300];
const LINES: [(CellLines, &str); 8] = [
    (CellLines::All, "All lines"),
    (CellLines::Outside, "Outside lines"),
    (CellLines::Inside, "Inside lines"),
    (CellLines::Top, "Top line"),
    (CellLines::Bottom, "Bottom line"),
    (CellLines::Left, "Left line"),
    (CellLines::Right, "Right line"),
    (CellLines::None, "No lines"),
];

/// What the Word ribbon shows.
#[derive(Default)]
pub(super) struct Ribbon {
    state: WordState,
    /// Rows and columns under the mouse in the Table list.
    table: (usize, usize),
    /// Page setup is for the whole document, not the caret's section.
    whole: bool,
    catalog: Rc<WordCatalog>,
    /// The pages are shown with a theme that the mouse is over.
    trying: bool,
}

impl Ribbon {
    /// Percent.
    pub fn zoom(&self) -> u16 {
        self.state.zoom
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WordMenu {
    Table,
    Paper,
    Orientation,
    Margins,
    Breaks,
    Accept,
    Reject,
    Zoom,
    Insert,
    Delete,
    Split,
    Fill,
    Lines,
    Design,
    Parts,
    Bullets,
    Numbers,
    Levels,
    Styles,
    Colors,
    Fonts,
}

/// A label, its command, whether it is chosen, and a colour beside it.
type Entry = (SharedString, WordCommand, bool, Option<Option<u32>>);

fn plain(label: impl Into<SharedString>, command: WordCommand) -> Entry {
    (label.into(), command, false, None)
}

/// Sides may differ a little after they were read from a file.
fn near(a: i32, b: i32) -> bool {
    (a - b).abs() < 20
}

/// A button for one line of the ribbon, which has room for three below each
/// other.
fn row(id: &'static str, name: &str, click: Option<Click>) -> Stateful<Div> {
    button(id, click)
        .flex()
        .items_center()
        .gap_1p5()
        .px_1p5()
        .h(px(22.))
        .child(icon(name, 14., theme::TEXT))
}

/// The name of a style in its look, no larger than `most`.
fn looking_like(s: &WordStyle, most: f32) -> Div {
    div()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .font_family(s.font.clone())
        .text_size(px((s.size * 1.1).clamp(11., most)))
        .text_color(rgb(s.color.unwrap_or(theme::TEXT)))
        .when(s.bold, |d| d.font_weight(FontWeight::BOLD))
        .when(s.italic, |d| d.italic())
        .when(s.underline, |d| d.underline())
        .child(s.name.clone())
}

impl Shell {
    /// What is chosen in the Word document, for its ribbon.
    pub fn set_word_state(&mut self, state: WordState, cx: &mut Context<Self>) {
        if self.word_ribbon.state != state {
            self.word_ribbon.state = state;
            if state.table.is_none() && self.tab == TABLE_TAB {
                self.tab = 1;
                self.menu = None;
            }
            cx.notify();
        }
    }

    /// The Table tab, while the caret is in a table.
    pub(super) fn word_table_tab(&self) -> Option<(usize, &'static str)> {
        self.word_ribbon.state.table.map(|_| (TABLE_TAB, "Table"))
    }

    fn word(&self, command: WordCommand, cx: &mut Context<Self>) -> Click {
        Box::new(cx.listener(move |this, _, _, cx| {
            this.menu = None;
            cx.emit(ShellEvent::Word(command));
            cx.notify();
        }))
    }

    fn word_menu_items(&self, menu: WordMenu) -> Vec<Entry> {
        use WordCommand as C;
        use WordTable as T;
        let s = self.word_ribbon.state;
        let table = s.table.unwrap_or_default();
        let whole = self.word_ribbon.whole;
        let colors = || SHAPE_COLORS.iter().chain(HIGHLIGHTS[1..].iter());
        match menu {
            // Drawn as a grid of its own.
            WordMenu::Table => Vec::new(),
            WordMenu::Paper => PAPERS
                .iter()
                .map(|(name, size)| {
                    let on = near(size.0, s.paper.0) && near(size.1, s.paper.1);
                    let cm = |t: i32| t as f32 * 2.54 / 1440.0;
                    let label = format!("{name}: {:.1} \u{d7} {:.1} cm", cm(size.0), cm(size.1));
                    (label.into(), C::Paper { size: *size, whole }, on, None)
                })
                .collect(),
            WordMenu::Orientation => [("Portrait", false), ("Landscape", true)]
                .into_iter()
                .map(|(name, on)| {
                    let command = C::Landscape { on, whole };
                    (name.into(), command, s.landscape == on, None)
                })
                .collect(),
            WordMenu::Margins => MARGINS
                .iter()
                .map(|(name, sides)| {
                    let on = sides.iter().zip(&s.margins).all(|(a, b)| near(*a, *b));
                    let sides = *sides;
                    ((*name).into(), C::Margins { sides, whole }, on, None)
                })
                .collect(),
            WordMenu::Breaks => vec![
                plain("Page break (Ctrl+Enter)", C::PageBreak),
                plain(
                    "Section on the next page",
                    C::Section(SectionBreak::NextPage),
                ),
                plain(
                    "Section on the same page",
                    C::Section(SectionBreak::Continuous),
                ),
                plain(
                    "Section on an even page",
                    C::Section(SectionBreak::EvenPage),
                ),
                plain("Section on an odd page", C::Section(SectionBreak::OddPage)),
            ],
            WordMenu::Accept => vec![
                plain("Accept and go to the next", C::Accept),
                plain("Accept all changes", C::AcceptAll),
            ],
            WordMenu::Reject => vec![
                plain("Reject and go to the next", C::Reject),
                plain("Reject all changes", C::RejectAll),
            ],
            WordMenu::Zoom => ZOOMS
                .iter()
                .map(|z| (format!("{z}%").into(), C::Zoom(*z), s.zoom == *z, None))
                .collect(),
            WordMenu::Insert => vec![
                plain("Row above", C::Table(T::RowAbove)),
                plain("Row below", C::Table(T::RowBelow)),
                plain("Column to the left", C::Table(T::ColumnLeft)),
                plain("Column to the right", C::Table(T::ColumnRight)),
            ],
            WordMenu::Delete => vec![
                plain("Delete rows", C::Table(T::DeleteRows)),
                plain("Delete columns", C::Table(T::DeleteColumns)),
                plain("Delete table", C::Table(T::DeleteTable)),
            ],
            WordMenu::Split => [(1, 1), (2, 1), (3, 1), (4, 1), (1, 2), (2, 2), (1, 3)]
                .into_iter()
                .map(|(columns, rows)| {
                    let label = match (columns, rows) {
                        (1, 1) => "Undo a merge".to_string(),
                        (c, 1) => format!("{c} columns"),
                        (1, r) => format!("{r} rows"),
                        (c, r) => format!("{c} columns, {r} rows"),
                    };
                    plain(label, C::Table(T::Split { columns, rows }))
                })
                .collect(),
            WordMenu::Fill => colors()
                .map(|(c, name)| {
                    let command = C::Table(T::Fill(*c));
                    ((*name).into(), command, false, Some(*c))
                })
                .collect(),
            WordMenu::Lines => LINES
                .iter()
                .map(|(l, name)| plain(*name, C::Table(T::Lines(*l))))
                .collect(),
            WordMenu::Design => TABLE_DESIGNS
                .iter()
                .enumerate()
                .map(|(i, (name, head, _))| {
                    let on = table.design == Some(i);
                    (
                        (*name).into(),
                        C::Table(T::Design(i)),
                        on,
                        Some(Some(*head)),
                    )
                })
                .collect(),
            WordMenu::Parts => TABLE_PARTS
                .iter()
                .enumerate()
                .map(|(i, name)| ((*name).into(), C::Table(T::Part(i)), table.parts[i], None))
                .chain([(
                    "Header row on every page".into(),
                    C::Table(T::RepeatHeader),
                    table.repeats,
                    None,
                )])
                .collect(),
            WordMenu::Bullets | WordMenu::Numbers | WordMenu::Levels => self.list_items(menu),
            // Drawn with their looks.
            WordMenu::Styles | WordMenu::Colors | WordMenu::Fonts => Vec::new(),
        }
    }

    fn list_items(&self, menu: WordMenu) -> Vec<Entry> {
        let list = |label: &str, l: WordList| plain(label.to_string(), WordCommand::List(l));
        let s = self.word_ribbon.state;
        let mut out: Vec<Entry> = match menu {
            WordMenu::Bullets => (0..)
                .zip(&BULLETS)
                .map(|(i, (b, name))| list(&format!("{b}   {name}"), WordList::Bullet(i)))
                .collect(),
            WordMenu::Numbers => (0..)
                .zip(&NUMBERINGS)
                .map(|(i, name)| list(name, WordList::Number(i)))
                .collect(),
            _ => (0..)
                .zip(&MULTILEVELS)
                .map(|(i, name)| list(name, WordList::Levels(i)))
                .collect(),
        };
        if menu == WordMenu::Levels {
            match s.numbered_headings {
                true => out.push(list(
                    "Headings without numbers",
                    WordList::Headings { devanagari: false },
                )),
                false => out.extend([
                    list(
                        "Number the headings: 1   1.1   1.1.1",
                        WordList::Headings { devanagari: false },
                    ),
                    list(
                        "Number the headings: १   १.१   १.१.१",
                        WordList::Headings { devanagari: true },
                    ),
                ]),
            }
        }
        if menu == WordMenu::Numbers && s.list == Some(true) {
            out.extend([
                list("Start again at 1", WordList::Restart),
                list("Go on from the list before", WordList::Continue),
                list("Start at...", WordList::StartAt),
            ]);
        }
        if s.list.is_some() {
            out.push(list("No list", WordList::Remove));
        }
        out
    }

    /// The arrow beside a list button, which opens its list.
    pub(super) fn word_list_menu(
        &self,
        id: &'static str,
        menu: WordMenu,
        cx: &mut Context<Self>,
    ) -> Div {
        let menu = Menu::Word(menu);
        let arrow = button(id, Some(self.toggle_menu(menu, cx)))
            .flex()
            .items_center()
            .justify_center()
            .w(px(14.))
            .h(px(26.))
            .child(icon("chevron-down", 12., theme::MUTED));
        column().child(arrow).children(self.menu_list(menu, cx))
    }

    pub(super) fn word_entries(
        &self,
        menu: WordMenu,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        match menu {
            WordMenu::Table => return self.word_table_sizes(cx),
            WordMenu::Styles => return self.word_style_entries(cx),
            WordMenu::Colors | WordMenu::Fonts => return self.word_theme_entries(menu, cx),
            _ => {}
        }
        // Lists where something is chosen have a tick for it.
        let items = self.word_menu_items(menu);
        let ticks = items.iter().any(|e| e.2) || menu == WordMenu::Parts;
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

    /// Puts the document's own theme back once the list of others is
    /// closed.
    pub(super) fn word_end_try(&mut self, cx: &mut Context<Self>) {
        let open = matches!(
            self.menu,
            Some(Menu::Word(WordMenu::Colors | WordMenu::Fonts))
        );
        if self.word_ribbon.trying && !open {
            self.word_ribbon.trying = false;
            cx.emit(ShellEvent::Word(WordCommand::EndTry));
        }
    }

    /// The first styles as cards, the rest in a list.
    pub(super) fn word_styles_group(&self, cx: &mut Context<Self>) -> Div {
        let catalog = self.word_ribbon.catalog.clone();
        let here = self.word_ribbon.state.style;
        let offered = catalog.styles.iter().enumerate().filter(|s| s.1.in_gallery);
        let mut shown: Vec<(usize, &WordStyle)> = offered.take(4).collect();
        // The one in use is always among them.
        if let Some(i) = here
            && let Some(s) = catalog.styles.get(i)
            && !shown.iter().any(|s| s.0 == i)
        {
            shown.pop();
            shown.push((i, s));
        }
        let cards = shown.into_iter().map(|(i, s)| {
            let color = if here == Some(i) {
                theme::WORD
            } else {
                theme::BORDER
            };
            let card = enable(
                div()
                    .id(("word-style-card", i))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(88.))
                    .h(px(50.))
                    .px_1()
                    .overflow_hidden()
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(color))
                    .bg(rgb(theme::SURFACE)),
                Some(self.word(WordCommand::Style(i), cx)),
                rgb(theme::HOVER),
            );
            card.child(looking_like(s, 18.))
        });
        let more = Menu::Word(WordMenu::Styles);
        group(
            "Styles",
            div().flex().gap_1().children(cards).child(
                column()
                    .child(
                        button("more-styles", Some(self.toggle_menu(more, cx)))
                            .flex()
                            .items_center()
                            .h(px(50.))
                            .px_0p5()
                            .child(icon("chevron-down", 14., theme::TEXT)),
                    )
                    .children(self.menu_list(more, cx)),
            ),
        )
    }

    /// Every style of the ribbon, and what can be done with styles.
    fn word_style_entries(&self, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let here = self.word_ribbon.state.style;
        let entry = |id: usize, on: bool, command: WordCommand, cx: &mut Context<Self>| {
            enable(
                div()
                    .id(("word-style", id))
                    .flex()
                    .items_center()
                    .min_w(px(200.))
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .when(on, |d| d.bg(rgb(theme::PRESSED))),
                Some(self.word(command, cx)),
                rgb(theme::HOVER),
            )
        };
        let styles = self.word_ribbon.catalog.styles.iter().enumerate();
        let mut out: Vec<Stateful<Div>> = styles
            .filter(|s| s.1.in_gallery)
            .map(|(i, s)| {
                entry(i, here == Some(i), WordCommand::Style(i), cx).child(looking_like(s, 22.))
            })
            .collect();
        let pane = match self.word_ribbon.state.style_pane {
            true => "Hide the styles pane",
            false => "All styles in a pane",
        };
        let more = [
            (
                "Update the style to match the paragraph",
                WordCommand::UpdateStyle,
            ),
            ("New style from the paragraph...", WordCommand::NewStyle),
            (pane, WordCommand::StylePane),
        ];
        for (i, (label, command)) in more.into_iter().enumerate() {
            let first = i == 0;
            let item = entry(100_000 + i, false, command, cx).child(label);
            out.push(item.when(first, |d| d.border_t_1().border_color(rgb(theme::BORDER))));
        }
        out
    }

    /// Sets of colours or fonts; the pages show the one under the mouse.
    fn word_theme_entries(&self, menu: WordMenu, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let catalog = self.word_ribbon.catalog.clone();
        let state = self.word_ribbon.state;
        let entry = |i: usize, on: bool, cx: &mut Context<Self>| {
            let (set, try_) = match menu {
                WordMenu::Colors => (WordCommand::ThemeColors(i), WordCommand::TryColors(i)),
                _ => (WordCommand::ThemeFonts(i), WordCommand::TryFonts(i)),
            };
            enable(
                div()
                    .id(("word-theme", i))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .when(on, |d| d.bg(rgb(theme::PRESSED))),
                Some(self.word(set, cx)),
                rgb(theme::HOVER),
            )
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                // Leaving comes after entering the next one, too.
                if *over {
                    this.word_ribbon.trying = true;
                    cx.emit(ShellEvent::Word(try_));
                }
            }))
        };
        if menu == WordMenu::Colors {
            let sets = catalog.colors.iter().enumerate();
            return sets
                .map(|(i, (name, colors))| {
                    // Dark and light text, then the accents.
                    let shown = colors[2..10].iter();
                    let swatches = shown.map(|c| div().size(px(14.)).bg(rgb(*c)));
                    entry(i, state.colors == Some(i), cx)
                        .child(div().flex().flex_none().children(swatches))
                        .child(name.clone())
                })
                .collect();
        }
        let sets = catalog.fonts.iter().enumerate();
        sets.map(|(i, (name, headings, text))| {
            entry(i, state.fonts == Some(i), cx).child(
                column()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(theme::MUTED))
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_family(headings.clone())
                            .child(headings.clone()),
                    )
                    .child(div().font_family(text.clone()).child(text.clone())),
            )
        })
        .collect()
    }

    /// The Table list: the size is where the mouse is.
    fn word_table_sizes(&self, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let (rows, columns) = self.word_ribbon.table;
        let label = match rows {
            0 => "Insert table".to_string(),
            _ => format!("{columns} \u{d7} {rows} table"),
        };
        let mut cell = |r: usize, c: usize| {
            let on = r < rows && c < columns;
            let insert = WordCommand::InsertTable {
                rows: r + 1,
                columns: c + 1,
            };
            div()
                .id(("word-table-cell", r * TABLE_COLUMNS + c))
                .size(px(16.))
                .border_1()
                .border_color(rgb(if on { theme::WORD } else { theme::BORDER }))
                .when(on, |d| d.bg(rgb(theme::PRESSED)))
                .cursor_pointer()
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if this.word_ribbon.table != (r + 1, c + 1) {
                        this.word_ribbon.table = (r + 1, c + 1);
                        cx.notify();
                    }
                }))
                .on_click(self.word(insert, cx))
        };
        let mut out = vec![div().id("word-table-size").px_1().child(label)];
        for r in 0..TABLE_ROWS {
            let cells: Vec<_> = (0..TABLE_COLUMNS).map(|c| cell(r, c)).collect();
            let row = div().id(("word-table-row", r)).flex().gap_0p5();
            out.push(row.children(cells));
        }
        out
    }

    /// A labelled button for a command, shown pressed when `on`.
    fn word_button(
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
    fn word_menu(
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
    fn word_big(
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

    /// Find and the format painter, on the Home tab.
    pub(super) fn word_editing_group(&self, cx: &mut Context<Self>) -> Div {
        use WordCommand as C;
        let on = self.word_ribbon.state.painting;
        let button = |id, name: &str, label, on, command, cx: &mut Context<Self>| {
            self.word_button(id, name, label, (true, on), command, cx)
        };
        group(
            "Editing",
            column()
                .child(button("find", "search", "Find", false, C::Find, cx))
                .child(button("replace", "type", "Replace", false, C::Replace, cx))
                .child(button(
                    "word-painter",
                    "paintbrush",
                    "Format Painter",
                    on,
                    C::FormatPainter,
                    cx,
                )),
        )
    }

    /// The ribbon of the tabs after Home.
    pub(super) fn word_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        match self.tab {
            INSERT_TAB => self.word_insert_tab(bar, cx),
            LAYOUT_TAB => self.word_layout_tab(bar, cx),
            REVIEW_TAB => self.word_review_tab(bar, cx),
            VIEW_TAB => self.word_view_tab(bar, cx),
            _ => self.word_table_ribbon(bar, cx),
        }
    }

    fn word_insert_tab(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        use WordCommand as C;
        let s = self.word_ribbon.state;
        let table = Menu::Word(WordMenu::Table);
        let open = s.can_insert_table.then(|| self.toggle_menu(table, cx));
        let tables = column()
            .child(big("word-table", "table", "Table", open))
            .children(self.menu_list(table, cx));
        let button = |id, name: &str, label, can, command, cx: &mut Context<Self>| {
            self.word_button(id, name, label, (can, false), command, cx)
        };
        let headers = div()
            .flex()
            .gap_1()
            .child(self.word_big("header", "align-top", "Header", true, C::Header, cx))
            .child(self.word_big("footer", "align-bottom", "Footer", true, C::Footer, cx))
            .child(
                column()
                    .child(button(
                        "page-number",
                        "list-ordered",
                        "Page Number",
                        true,
                        C::PageNumber,
                        cx,
                    ))
                    .child(button(
                        "page-count",
                        "copy",
                        "Number of Pages",
                        true,
                        C::PageCount,
                        cx,
                    ))
                    .child(button(
                        "close-header",
                        "check",
                        "Back to Text",
                        true,
                        C::CloseHeader,
                        cx,
                    )),
            );
        let notes = column()
            .child(button(
                "footnote",
                "superscript",
                "Footnote",
                s.can_note,
                C::Footnote,
                cx,
            ))
            .child(button(
                "endnote",
                "superscript",
                "Endnote",
                s.can_note,
                C::Endnote,
                cx,
            ));
        let contents = column()
            .child(button(
                "contents",
                "list",
                "Table of Contents",
                true,
                C::Contents,
                cx,
            ))
            .child(button(
                "update-fields",
                "redo-2",
                "Update (F9)",
                true,
                C::UpdateFields,
                cx,
            ));
        bar.child(group(
            "Pages",
            self.word_big(
                "page-break",
                "file-text",
                "Page Break",
                true,
                C::PageBreak,
                cx,
            ),
        ))
        .child(group("Tables", tables))
        .child(group(
            "Links",
            self.word_big("word-link", "external-link", "Link", true, C::Link, cx),
        ))
        .child(group(
            "Comments",
            self.word_big(
                "insert-comment",
                "message-square-plus",
                "Comment",
                s.can_comment,
                C::NewComment,
                cx,
            ),
        ))
        .child(group("Header & Footer", headers))
        .child(group("Notes", notes))
        .child(group("Contents", contents))
    }

    fn word_layout_tab(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        let whole = self.word_ribbon.whole;
        let scope = |id, label, to: bool, cx: &mut Context<Self>| {
            let click: Click = Box::new(cx.listener(move |this, _, _, cx| {
                this.word_ribbon.whole = to;
                cx.notify();
            }));
            let tick = if whole == to { "check" } else { "square" };
            row(id, tick, Some(click)).child(label)
        };
        let page = div()
            .flex()
            .gap_1()
            .child(
                column()
                    .child(self.word_menu("margins", "square", "Margins", WordMenu::Margins, cx))
                    .child(self.word_menu(
                        "orientation",
                        "rectangle-horizontal",
                        "Orientation",
                        WordMenu::Orientation,
                        cx,
                    )),
            )
            .child(
                column()
                    .child(self.word_menu("paper", "file-text", "Size", WordMenu::Paper, cx))
                    .child(self.word_menu("breaks", "minus", "Breaks", WordMenu::Breaks, cx)),
            );
        let apply = column()
            .child(scope("to-section", "This section", false, cx))
            .child(scope("to-document", "Whole document", true, cx));
        let looks = column()
            .child(self.word_menu(
                "theme-colors",
                "paint-bucket",
                "Colors",
                WordMenu::Colors,
                cx,
            ))
            .child(self.word_menu("theme-fonts", "type", "Fonts", WordMenu::Fonts, cx));
        bar.child(group("Theme", looks))
            .child(group("Page Setup", page))
            .child(group("Apply Page Setup To", apply))
    }

    fn word_review_tab(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        use WordCommand as C;
        let s = self.word_ribbon.state;
        let button = |id, name: &str, label, can, command, cx: &mut Context<Self>| {
            self.word_button(id, name, label, (can, false), command, cx)
        };
        let comments = div()
            .flex()
            .gap_1()
            .child(self.word_big(
                "new-comment",
                "message-square-plus",
                "New Comment",
                s.can_comment,
                C::NewComment,
                cx,
            ))
            .child(
                column()
                    .child(button(
                        "previous-comment",
                        "arrow-left",
                        "Previous",
                        true,
                        C::PreviousComment,
                        cx,
                    ))
                    .child(button(
                        "next-comment",
                        "arrow-right",
                        "Next",
                        true,
                        C::NextComment,
                        cx,
                    ))
                    .child(button(
                        "delete-comment",
                        "trash-2",
                        "Delete",
                        s.in_comment,
                        C::DeleteComment,
                        cx,
                    )),
            );
        let tracking = self
            .word_big(
                "track-changes",
                "pen-line",
                "Track Changes",
                true,
                C::ToggleTracking,
                cx,
            )
            .when(s.tracking, |d| d.bg(rgb(theme::PRESSED)));
        let changes = div()
            .flex()
            .gap_1()
            .child(
                column()
                    .child(self.word_menu("accept", "check", "Accept", WordMenu::Accept, cx))
                    .child(self.word_menu("reject", "x", "Reject", WordMenu::Reject, cx)),
            )
            .child(
                column()
                    .child(button(
                        "previous-change",
                        "arrow-left",
                        "Previous",
                        true,
                        C::PreviousChange,
                        cx,
                    ))
                    .child(button(
                        "next-change",
                        "arrow-right",
                        "Next",
                        true,
                        C::NextChange,
                        cx,
                    )),
            );
        let count = self.word_big("count", "file-text", "Word Count", true, C::WordCount, cx);
        bar.child(group("Proofing", count))
            .child(group("Comments", comments))
            .child(group("Tracking", tracking))
            .child(group("Changes", changes))
    }

    fn word_view_tab(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        use WordCommand as C;
        let zoom = self.word_ribbon.state.zoom;
        let step = |up: bool| match up {
            true => (zoom / 10 * 10 + 10).min(500),
            false => (zoom.div_ceil(10) * 10).saturating_sub(10).max(20),
        };
        let button = |id, name: &str, label, z: u16, cx: &mut Context<Self>| {
            self.word_button(id, name, label, (true, false), C::Zoom(z), cx)
        };
        let zooms = div()
            .flex()
            .gap_1()
            .child(
                column()
                    .child(button("zoom-in", "plus", "Zoom In", step(true), cx))
                    .child(button("zoom-out", "minus", "Zoom Out", step(false), cx)),
            )
            .child(
                column()
                    .child(self.word_menu(
                        "zoom-list",
                        "search",
                        format!("{zoom}%"),
                        WordMenu::Zoom,
                        cx,
                    ))
                    .child(button("zoom-100", "file-text", "Actual Size", 100, cx)),
            );
        bar.child(group("Zoom", zooms))
    }

    fn word_table_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        use WordCommand as C;
        use WordTable as T;
        let table = self.word_ribbon.state.table.unwrap_or_default();
        let button = |id, name: &str, label, can, command, cx: &mut Context<Self>| {
            self.word_button(id, name, label, (can, false), C::Table(command), cx)
        };
        let rows = column()
            .child(self.word_menu("table-insert", "plus", "Insert", WordMenu::Insert, cx))
            .child(self.word_menu("table-delete", "trash-2", "Delete", WordMenu::Delete, cx))
            .child(button(
                "even-columns",
                "columns-3",
                "Even Columns",
                true,
                T::EvenColumns,
                cx,
            ));
        let merge = column()
            .child(button(
                "merge-cells",
                "table-cells-merge",
                "Merge Cells",
                table.several,
                T::Merge,
                cx,
            ))
            .child(self.word_menu(
                "split-cell",
                "table-cells-split",
                "Split Cell",
                WordMenu::Split,
                cx,
            ));
        let align = column()
            .child(button(
                "cell-top",
                "align-top",
                "Top",
                true,
                T::VAlign(CellVAlign::Top),
                cx,
            ))
            .child(button(
                "cell-middle",
                "align-middle",
                "Middle",
                true,
                T::VAlign(CellVAlign::Middle),
                cx,
            ))
            .child(button(
                "cell-bottom",
                "align-bottom",
                "Bottom",
                true,
                T::VAlign(CellVAlign::Bottom),
                cx,
            ));
        let looks = column()
            .child(self.word_menu("cell-fill", "paint-bucket", "Shading", WordMenu::Fill, cx))
            .child(self.word_menu("cell-lines", "borders", "Borders", WordMenu::Lines, cx));
        let design = table.design.map_or("Design", |d| TABLE_DESIGNS[d].0);
        let design = column()
            .child(self.word_menu("design", "layout-template", design, WordMenu::Design, cx))
            .child(self.word_menu("parts", "list-checks", "Options", WordMenu::Parts, cx));
        bar.child(group("Table Design", design))
            .child(group("Rows & Columns", rows))
            .child(group("Merge", merge))
            .child(group("Alignment", align))
            .child(group("Cells", looks))
    }
}
