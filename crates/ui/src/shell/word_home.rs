//! What the Home tab has for Word: letters, lists, paragraphs, styles and
//! finding.

use gpui::{Context, FontWeight, div, prelude::*, px};

use super::ribbon::{Act, Button, Choices, Entry, Field, Group, Small};
use super::word::{end_try, try_out};
use super::{COLORS, HIGHLIGHTS, PARA_SPACINGS, SIZES, SPACINGS, Shell, ShellEvent};
use super::{enable, pickers, size_label};
use crate::actions::{
    BULLETS, Copy, Cut, FormatCommand as F, HomeCommand as H, LayoutCommand, LayoutDialog,
    MULTILEVELS, NUMBERINGS, ParaAlign, Paste, TextCase, TextLines, TextUnderline,
    WordCommand as C, WordList, WordStyle,
};
use crate::fonts;
use crate::readable::readable;
use crate::theme::{self, rgb};

const CASES: [(TextCase, &str); 5] = [
    (TextCase::Sentence, "Sentence case."),
    (TextCase::Lower, "lowercase"),
    (TextCase::Upper, "UPPERCASE"),
    (TextCase::Words, "Capitalize Each Word"),
    (TextCase::Swap, "tOGGLE cASE"),
];

const UNDERLINES: [(TextUnderline, &str); 7] = [
    (TextUnderline::Single, "Single"),
    (TextUnderline::Double, "Double"),
    (TextUnderline::Thick, "Thick"),
    (TextUnderline::Dotted, "Dotted"),
    (TextUnderline::Dashed, "Dashed"),
    (TextUnderline::Wave, "Wave"),
    (TextUnderline::Words, "Words only"),
];

const LINES: [(TextLines, &str); 8] = [
    (TextLines::Bottom, "Bottom line"),
    (TextLines::Top, "Top line"),
    (TextLines::Left, "Left line"),
    (TextLines::Right, "Right line"),
    (TextLines::None, "No lines"),
    (TextLines::All, "All lines"),
    (TextLines::Outside, "Outside lines"),
    (TextLines::Inside, "Lines between"),
];

const SORTS: [(&str, bool, bool); 4] = [
    ("A to Z", false, false),
    ("Z to A", false, true),
    ("Smallest number first", true, false),
    ("Largest number first", true, true),
];

/// Colors behind text: light ones, on which black can be read, then others.
const PAPERS: [(Option<u32>, &str); 12] = [
    (None, "None"),
    (Some(0xFFF2CC), "Light yellow"),
    (Some(0xFCE4D6), "Light orange"),
    (Some(0xE2EFDA), "Light green"),
    (Some(0xDDEBF7), "Light blue"),
    (Some(0xE4DFEC), "Light purple"),
    (Some(0xEDEDED), "Light gray"),
    (Some(0xBFBFBF), "Gray"),
    (Some(0xFFFF00), "Yellow"),
    (Some(0x4472C4), "Blue"),
    (Some(0xC00000), "Dark red"),
    (Some(0x000000), "Black"),
];

/// Width of a style's card, with the space beside it.
const CARD: f32 = 92.;

/// The name of a style in its look, no larger than `most`.
fn looking_like(s: &WordStyle, most: f32) -> fonts::Lettered {
    let text = div()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_size(px((s.size * 1.1).clamp(11., most)))
        // Also where the mouse is.
        .text_color(readable(s.color.unwrap_or(theme::TEXT), theme::HOVER))
        .when(s.bold, |d| d.font_weight(FontWeight::BOLD))
        .when(s.italic, |d| d.italic())
        .when(s.underline, |d| d.underline())
        .child(s.name.clone());
    fonts::lettered(s.font.clone(), text)
}

/// An entry that shows on the page what it would do.
fn choice(label: impl Into<gpui::SharedString>, command: C) -> Entry {
    Entry::new(label).tries(try_out(command)).does(command)
}

fn choices(entries: impl IntoIterator<Item = Entry>) -> Choices {
    Choices::new(entries).leave(end_try())
}

fn list(label: impl Into<gpui::SharedString>, l: WordList) -> Entry {
    choice(label, C::List(l))
}

fn bullet_kinds(shell: &Shell) -> Choices {
    let kinds = (0..).zip(&BULLETS);
    let kinds = kinds.map(|(i, (b, name))| list(format!("{b}   {name}"), WordList::Bullet(i)));
    choices(kinds.chain(no_list(shell)))
}

fn number_kinds(shell: &Shell) -> Choices {
    let kinds = (0..).zip(&NUMBERINGS);
    let mut out: Vec<Entry> = kinds
        .map(|(i, name)| list(*name, WordList::Number(i)))
        .collect();
    if shell.word_ribbon.state.list == Some(true) {
        out.extend([
            Entry::line(),
            list("Start again at 1", WordList::Restart),
            list("Go on from the list before", WordList::Continue),
            Entry::new("Start at…").does(C::List(WordList::StartAt)),
        ]);
    }
    out.extend(no_list(shell));
    choices(out)
}

fn level_kinds(shell: &Shell) -> Choices {
    let kinds = (0..).zip(&MULTILEVELS);
    let mut out: Vec<Entry> = kinds
        .map(|(i, name)| list(*name, WordList::Levels(i)))
        .collect();
    let headings = |label, devanagari| list(label, WordList::Headings { devanagari });
    out.push(Entry::line());
    match shell.word_ribbon.state.numbered_headings {
        true => out.push(headings("Headings without numbers", false)),
        false => out.extend([
            headings("Number the headings: 1   1.1   1.1.1", false),
            headings("Number the headings: १   १.१   १.१.१", true),
        ]),
    }
    out.extend(no_list(shell));
    choices(out)
}

fn no_list(shell: &Shell) -> Option<Entry> {
    let has = shell.word_ribbon.state.list.is_some();
    has.then(|| list("No list", WordList::Remove))
}

/// Every style of the ribbon, and what can be done with styles.
fn style_choices(shell: &Shell) -> Choices {
    let state = shell.word_ribbon.state;
    let styles = shell.word_ribbon.catalog.styles.iter().enumerate();
    let styles = styles.filter(|s| s.1.in_gallery).map(|(i, s)| {
        let style = s.clone();
        choice("", C::Style(i))
            .draw(move || looking_like(&style, 22.).into_any_element())
            .on(state.style == Some(i))
    });
    choices(
        styles.chain([
            Entry::line(),
            Entry::new("Update the style to match the paragraph").does(C::UpdateStyle),
            Entry::new("New style from the paragraph…").does(C::NewStyle),
            Entry::new("All styles in a pane")
                .keys("Ctrl+Alt+Shift+S")
                .on(state.style_pane)
                .does(C::StylePane),
        ]),
    )
    .width(290.)
}

fn line_kinds(shell: &Shell) -> Choices {
    let [top, left, bottom, right, between] = shell.word_ribbon.state.home.lines;
    let box_ = top && left && bottom && right;
    let on = |lines| match lines {
        TextLines::Bottom => bottom,
        TextLines::Top => top,
        TextLines::Left => left,
        TextLines::Right => right,
        TextLines::Inside => between,
        TextLines::Outside => box_ && !between,
        TextLines::All => box_ && between,
        TextLines::None => false,
    };
    let kinds = LINES.map(|(l, name)| choice(name, C::Home(H::Lines(l))).on(on(l)));
    let more = Entry::new("Borders and Shading…")
        .does(C::Layout(LayoutCommand::Dialog(LayoutDialog::Borders)));
    choices(kinds.into_iter().chain([Entry::line(), more]))
}

fn colors(
    all: &[(Option<u32>, &'static str)],
    now: Option<u32>,
    f: fn(Option<u32>) -> H,
) -> Choices {
    choices(all.iter().map(|(color, name)| {
        choice(*name, C::Home(f(*color)))
            .swatch(*color)
            .on(now == *color)
    }))
}

impl Shell {
    pub(super) fn word_home_groups(&self) -> Vec<Group> {
        vec![
            self.word_clipboard_group(),
            self.word_letters_group().last_to_fold(),
            self.word_paragraph_group(),
            self.word_styles_group(),
            word_editing_group(),
        ]
    }

    fn word_clipboard_group(&self) -> Group {
        let selection = self.pane().state.is_none_or(|s| s.has_selection);
        Group::new("clipboard", "Clipboard", "clipboard-paste")
            .item(
                Button::new("paste", "clipboard-paste", "Paste")
                    .big()
                    .letters("V")
                    .keys("Ctrl+V")
                    .help("Put in what you copied or cut last.")
                    .does(Act::send(Paste))
                    .drop(|_, _| {
                        Choices::new([
                            Entry::new("With its formats")
                                .keys("Ctrl+V")
                                .does(Act::send(Paste)),
                            Entry::new("Only the text").does(C::Home(H::PasteText)),
                        ])
                    }),
            )
            .item(
                Button::new("cut", "scissors", "Cut")
                    .letters("X")
                    .keys("Ctrl+X")
                    .help("Take the selection out, to paste it somewhere else.")
                    .enabled(selection)
                    .does(Act::send(Cut)),
            )
            .item(
                Button::new("copy", "copy", "Copy")
                    .letters("C")
                    .keys("Ctrl+C")
                    .help("Copy the selection, to paste it somewhere else.")
                    .enabled(selection)
                    .does(Act::send(Copy)),
            )
            .item(
                Button::new("word-painter", "paintbrush", "Format Painter")
                    .letters("FP")
                    .keys("Ctrl+Shift+C, then Ctrl+Shift+V")
                    .on(self.word_ribbon.state.painting)
                    .help("Give the text you select next the look of this. Click twice to go on until Esc.")
                    .does(C::FormatPainter),
            )
    }

    fn word_letters_group(&self) -> Group {
        let f = self.text_format();
        let home = self.word_ribbon.state.home;
        let font = f.font.clone().unwrap_or_default();
        let size = f.size.map(size_label).unwrap_or_default();
        let toggle = |id, icon, label, keys: &'static str, letters, on, act: Act| -> Small {
            Button::new(id, icon, label)
                .keys(keys)
                .letters(letters)
                .on(on)
                .does(act)
                .into()
        };
        Group::new("font-group", "Font", "type").rows([
            vec![
                Field::new("font", "Font", font, 130.)
                    .letters("FF")
                    .help("The font of the selected text.")
                    .opens(pickers::fonts(
                        |shell| {
                            let now = shell.text_format().font.clone();
                            (now.unwrap_or_default().into(), None)
                        },
                        |picked| {
                            let set = |name: &str| C::Home(H::Font(fonts::name(name)));
                            Some(match picked {
                                fonts::Picked::Try(name) => try_out(set(&name)),
                                fonts::Picked::Leave => end_try(),
                                fonts::Picked::Choose(name) => set(&name).into(),
                            })
                        },
                    ))
                    .into(),
                Field::new("size", "Font Size", size, 52.)
                    .letters("FS")
                    .help("How large the text is, in points.")
                    .drop(|shell, _| {
                        let now = shell.text_format().size;
                        choices(SIZES.map(|size| {
                            choice(size_label(size), C::Home(H::Size((size * 2.0) as u16))).on(now == Some(size))
                        }))
                    })
                    .into(),
                Button::new("grow", "font-grow", "Larger")
                    .letters("FG")
                    .keys("Ctrl+Shift+>")
                    .help("One size larger.")
                    .does(F::Grow(true))
                    .into(),
                Button::new("shrink", "font-shrink", "Smaller")
                    .letters("FK")
                    .keys("Ctrl+Shift+<")
                    .help("One size smaller.")
                    .does(F::Grow(false))
                    .into(),
                Button::new("case", "case-sensitive", "Change Case")
                    .letters("7")
                    .keys("Shift+F3")
                    .help("Small and capital letters of the selected text, or of the word at the caret.")
                    .drop(|_, _| {
                        choices(CASES.map(|(case, name)| choice(name, C::Home(H::Case(case)))))
                    })
                    .into(),
                Button::new("clear-format", "remove-formatting", "Clear All Formatting")
                    .letters("E")
                    .keys("Ctrl+Space for letters, Ctrl+Q for paragraphs")
                    .help("Leaves only the plain text. Links stay.")
                    .does(C::Home(H::Clear))
                    .into(),
            ],
            vec![
                toggle("bold", "bold", "Bold", "Ctrl+B", "1", f.bold, F::Bold.into()),
                toggle(
                    "italic",
                    "italic",
                    "Italic",
                    "Ctrl+I",
                    "2",
                    f.italic,
                    F::Italic.into(),
                ),
                Button::new("underline", "underline", "Underline")
                    .keys("Ctrl+U")
                    .letters("3")
                    .on(f.underline)
                    .help("A line under the text. The arrow has other lines.")
                    .does(F::Underline)
                    .drop(|_, _| {
                        let kinds = UNDERLINES
                            .map(|(kind, name)| choice(name, C::Home(H::Underline(Some(kind)))));
                        let none = choice("None", C::Home(H::Underline(None)));
                        choices(kinds.into_iter().chain([Entry::line(), none]))
                    })
                    .into(),
                toggle(
                    "strike",
                    "strikethrough",
                    "Strikethrough",
                    "",
                    "4",
                    f.strike,
                    F::Strike.into(),
                ),
                toggle(
                    "subscript",
                    "subscript",
                    "Subscript",
                    "Ctrl+=",
                    "5",
                    home.raised == Some(false),
                    C::Home(H::Raise(false)).into(),
                ),
                toggle(
                    "superscript",
                    "superscript",
                    "Superscript",
                    "Ctrl+Shift+=",
                    "6",
                    home.raised == Some(true),
                    C::Home(H::Raise(true)).into(),
                ),
                super::word_design_text::button().into(),
                Button::new("highlight", "highlighter", "Text Highlight Color")
                    .letters("I")
                    .help("Marks the text like a pen.")
                    .color(home.highlight)
                    .drop(|shell, _| {
                        let now = shell.word_ribbon.state.home.highlight;
                        colors(&HIGHLIGHTS, now, H::Highlight)
                    })
                    .into(),
                Button::new("color", "font-color", "Font Color")
                    .letters("FC")
                    .help("The color of the text.")
                    .color(f.color)
                    .drop(|shell, _| colors(&COLORS, shell.text_format().color, H::Color))
                    .into(),
            ],
        ])
    }

    fn word_paragraph_group(&self) -> Group {
        let f = self.text_format();
        let state = self.word_ribbon.state;
        let align = |id, icon, label, keys: &'static str, letters, a| -> Small {
            Button::new(id, icon, label)
                .keys(keys)
                .letters(letters)
                .on(f.align == a)
                .does(F::Align(a))
                .into()
        };
        Group::new("paragraph", "Paragraph", "align-left")
            .rows([
                vec![
                    Button::new("bullets", "list", "Bullets")
                        .letters("U")
                        .keys("Ctrl+Shift+L")
                        .on(f.bullets)
                        .help("A list with a sign before each paragraph.")
                        .does(F::Bullets)
                        .drop(|shell, _| bullet_kinds(shell))
                        .into(),
                    Button::new("numbers", "list-ordered", "Numbering")
                        .letters("N")
                        .on(f.numbers)
                        .help("A list with numbers that count by themselves.")
                        .does(F::Numbers)
                        .drop(|shell, _| number_kinds(shell))
                        .into(),
                    Button::new("levels", "list-tree", "Multilevel List")
                        .letters("M")
                        .help("Lists in lists, and numbers for the headings.")
                        .drop(|shell, _| level_kinds(shell))
                        .into(),
                    Button::new("outdent", "indent-less", "Decrease Indent")
                        .letters("AO")
                        .keys("Ctrl+Shift+M")
                        .help("Nearer to the margin; in a list one level up.")
                        .does(F::Indent(false))
                        .into(),
                    Button::new("indent", "indent-more", "Increase Indent")
                        .letters("AI")
                        .keys("Ctrl+M")
                        .help("Further from the margin; in a list one level down.")
                        .does(F::Indent(true))
                        .into(),
                    Button::new("sort", "arrow-down-a-z", "Sort")
                        .letters("SO")
                        .help("Puts the selected paragraphs in order. In a table: its rows, by the column with the caret.")
                        .enabled(state.home.can_sort)
                        .drop(|_, _| {
                            choices(SORTS.map(|(name, numbers, falling)| {
                                choice(name, C::Home(H::Sort { numbers, falling }))
                            }))
                        })
                        .into(),
                    Button::new("symbols", "pilcrow", "Show Marks")
                        .letters("8")
                        .keys("Ctrl+Shift+8")
                        .on(state.home.symbols)
                        .help("Spaces, tabs, breaks and the ends of paragraphs. They are not printed.")
                        .does(C::Home(H::Symbols))
                        .into(),
                ],
                vec![
                    align("left", "align-left", "Align Left", "Ctrl+L", "AL", ParaAlign::Left),
                    align("center", "align-center", "Center", "Ctrl+E", "AC", ParaAlign::Center),
                    align("right", "align-right", "Align Right", "Ctrl+R", "AR", ParaAlign::Right),
                    align("justify", "align-justify", "Justify", "Ctrl+J", "AJ", ParaAlign::Justify),
                    Button::new("spacing", "line-spacing", "Line and Paragraph Spacing")
                        .letters("K")
                        .help("The space between lines and between paragraphs.")
                        .drop(|_, _| {
                            let lines = SPACINGS
                                .map(|l| choice(format!("{l}"), C::Home(H::LineSpacing((l * 100.0).round() as u16))));
                            let paras = PARA_SPACINGS.map(|(name, before, after)| {
                                choice(name, C::Home(H::ParaSpacing(before as u16, after as u16)))
                            });
                            let more = Entry::new("More…")
                                .does(C::Layout(LayoutCommand::Dialog(LayoutDialog::Paragraph)));
                            let parts = [Entry::line(), more];
                            choices(
                                std::iter::once(Entry::heading("Lines"))
                                    .chain(lines)
                                    .chain([Entry::heading("Paragraphs")])
                                    .chain(paras)
                                    .chain(parts),
                            )
                        })
                        .into(),
                    Button::new("para-shading", "paint-bucket", "Shading")
                        .letters("H")
                        .help("A color behind the paragraphs, or the selected cells.")
                        .color(state.home.shading)
                        .drop(|shell, _| {
                            let now = shell.word_ribbon.state.home.shading;
                            colors(&PAPERS, now, H::Shading)
                        })
                        .into(),
                    Button::new("para-lines", "borders", "Borders")
                        .letters("B")
                        .on(state.home.lines.contains(&true))
                        .help("Lines around the paragraphs, or the selected cells.")
                        .drop(|shell, _| line_kinds(shell))
                        .into(),
                ],
            ])
            .more(
                "Everything about the paragraph",
                C::Layout(LayoutCommand::Dialog(LayoutDialog::Paragraph)),
            )
    }

    /// The first styles as cards, the rest in a list.
    fn word_styles_group(&self) -> Group {
        Group::new("styles", "Styles", "pen-line")
            .own(
                &[6. * CARD, 5. * CARD, 4. * CARD, 3. * CARD, 2. * CARD],
                |s, width, _, cx| s.word_style_cards((width / CARD) as usize, cx),
            )
            .item(
                Button::new("more-styles", "chevron-down", "More Styles")
                    .letters("L")
                    .keys("Ctrl+Alt+1 to 3 for headings, Ctrl+Shift+N for plain text")
                    .help("All styles, new ones, and the pane beside the page.")
                    .drop(|shell, _| style_choices(shell)),
            )
    }

    fn word_style_cards(&self, count: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let catalog = self.word_ribbon.catalog.clone();
        let here = self.word_ribbon.state.style;
        let offered = catalog.styles.iter().enumerate().filter(|s| s.1.in_gallery);
        let mut shown: Vec<(usize, &WordStyle)> = offered.take(count).collect();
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
            enable(
                div()
                    .id(("word-style-card", i))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(CARD - 4.))
                    .h(px(50.))
                    .px_1()
                    .overflow_hidden()
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(color))
                    .bg(rgb(theme::SURFACE)),
                Some(self.word(C::Style(i), cx)),
                rgb(theme::HOVER),
            )
            .on_mouse_move(cx.listener(move |shell, _, _, cx| {
                // Its look on the page, once for each card.
                if shell.word_ribbon.style_tried != Some(i) {
                    shell.word_ribbon.style_tried = Some(i);
                    cx.emit(ShellEvent::TryWord(Some(C::Style(i))));
                }
            }))
            .child(looking_like(s, 18.))
        });
        div()
            .id("word-style-cards")
            .flex()
            .items_center()
            .h_full()
            .gap_1()
            .children(cards)
            .on_hover(cx.listener(|shell, inside: &bool, _, cx| {
                if !inside && shell.word_ribbon.style_tried.take().is_some() {
                    cx.emit(ShellEvent::TryWord(None));
                }
            }))
    }
}

fn word_editing_group() -> Group {
    Group::new("editing", "Editing", "search").items([
        Button::new("find", "search", "Find")
            .letters("FD")
            .keys("Ctrl+F")
            .help("Look for words in the document.")
            .does(C::Find),
        Button::new("replace", "type", "Replace")
            .letters("R")
            .keys("Ctrl+H")
            .help("Look for words and put others in their place.")
            .does(C::Replace),
        Button::new("select-all", "mouse-pointer", "Select All")
            .letters("SL")
            .keys("Ctrl+A")
            .help("The whole text.")
            .does(C::Home(H::SelectAll)),
    ])
}
