//! What the Home tab has for a presentation besides the clipboard and the
//! slides: letters, paragraphs, shapes and finding.

use super::ribbon::{Button, Choices, Entry, Field, Group, Small};
use super::{PARA_SPACINGS, SIZES, SPACINGS, Shell, pickers, size_label};
use crate::actions::{
    FormatCommand as F, InsertCommand, NewShape, ParaAlign, ShapeAlign, SlideAnchor,
    SlideCommand as C, SlideHomeCommand as H, SlideTextTurn, TextCase,
};
use crate::color_picker::{self, Colors};
use crate::colors::{OFFICE, Paint};
use crate::fonts;

pub(super) const GRADIENTS: [(u32, u32, &str); 6] = [
    (0x9DC3E6, 0x1F4E79, "Blue"),
    (0xF8CBAD, 0xC55A11, "Orange"),
    (0xC5E0B4, 0x385723, "Green"),
    (0xFFE699, 0xBF9000, "Gold"),
    (0xD9C3E8, 0x5B2C83, "Purple"),
    (0xF2F2F2, 0x7F7F7F, "Gray"),
];
pub(super) const WIDTHS: [f32; 6] = [0.5, 1.0, 1.5, 2.25, 3.0, 6.0];
pub(super) const DASHES: [(&str, &str); 5] = [
    ("solid", "Solid"),
    ("sysDot", "Dots"),
    ("dash", "Dashes"),
    ("lgDash", "Long dashes"),
    ("dashDot", "Dash and dot"),
];

const CASES: [(TextCase, &str); 5] = [
    (TextCase::Sentence, "Sentence case."),
    (TextCase::Lower, "lowercase"),
    (TextCase::Upper, "UPPERCASE"),
    (TextCase::Words, "Capitalize Each Word"),
    (TextCase::Swap, "tOGGLE cASE"),
];
const HIGHLIGHTS: [(u32, &str); 15] = [
    (0xFFFF00, "Yellow"),
    (0x00FF00, "Bright green"),
    (0x00FFFF, "Turquoise"),
    (0xFF00FF, "Pink"),
    (0x0000FF, "Blue"),
    (0xFF0000, "Red"),
    (0x000080, "Dark blue"),
    (0x008080, "Teal"),
    (0x008000, "Green"),
    (0x800080, "Violet"),
    (0x800000, "Dark red"),
    (0x808000, "Dark yellow"),
    (0x808080, "Gray 50%"),
    (0xC0C0C0, "Gray 25%"),
    (0x000000, "Black"),
];
/// Hundredths of a point.
const LETTER_SPACINGS: [(i32, &str); 5] = [
    (-300, "Very Tight"),
    (-150, "Tight"),
    (0, "Normal"),
    (300, "Loose"),
    (600, "Very Loose"),
];
const TURNS: [(SlideTextTurn, &str); 3] = [
    (SlideTextTurn::Across, "Horizontal"),
    (SlideTextTurn::Down, "Rotate all text 90°"),
    (SlideTextTurn::Up, "Rotate all text 270°"),
];
const ANCHORS: [(SlideAnchor, &str, &str); 3] = [
    (SlideAnchor::Top, "Top", "align-top"),
    (SlideAnchor::Middle, "Middle", "align-middle"),
    (SlideAnchor::Bottom, "Bottom", "align-bottom"),
];

/// A button for a color, which may be one of the theme or any other.
pub(super) fn color(
    button: Button,
    clear: &'static str,
    now: fn(&Shell) -> Option<u32>,
    command: fn(Paint) -> H,
) -> Button {
    button.opens(pickers::colors(
        move |shell| {
            let now = now(shell).map_or(Paint::Clear, Paint::Rgb);
            Colors::new(shell.slide_colors(), now).clear(clear)
        },
        move |picked| match picked {
            color_picker::Picked::Choose(paint) => Some(C::Home(command(paint)).into()),
            _ => None,
        },
    ))
}

impl Shell {
    /// The colors of the presentation's theme, as far as it is a built-in one.
    pub(super) fn slide_colors(&self) -> [u32; 12] {
        let state = &self.slide_ribbon.state;
        let theme = state.colors.or(state.theme);
        let theme = theme.and_then(|i| state.themes.get(i));
        theme.map_or(OFFICE, |t| t.colors)
    }

    pub(super) fn slide_home_groups(&self) -> Vec<Group> {
        vec![
            self.slide_font_group().last_to_fold(),
            self.slide_paragraph_group(),
            self.slide_drawing_group(),
            self.slide_find_group(),
        ]
    }

    fn slide_font_group(&self) -> Group {
        let f = self.text_format();
        let home = self.slide_ribbon.state.home;
        let font = f.font.clone().unwrap_or_default();
        let size = f.size.map(size_label).unwrap_or_default();
        let toggle = |id, icon, label, keys: &'static str, letters, on, act: F| -> Small {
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
                        |picked| match picked {
                            fonts::Picked::Choose(name) => Some(F::Font(name.to_string()).into()),
                            other => Some(pickers::try_font(&other)),
                        },
                    ))
                    .into(),
                Field::new("size", "Font Size", size, 52.)
                    .letters("FS")
                    .help("How large the text is, in points.")
                    .drop(|shell, _| {
                        let now = shell.text_format().size;
                        Choices::new(SIZES.map(|size| {
                            Entry::new(size_label(size))
                                .on(now == Some(size))
                                .does(F::Size(size))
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
                    .enabled(home.text)
                    .drop(|_, _| {
                        Choices::new(
                            CASES.map(|(case, name)| Entry::new(name).does(C::Home(H::Case(case)))),
                        )
                    })
                    .into(),
                Button::new("clear-format", "remove-formatting", "Clear All Formatting")
                    .letters("E")
                    .keys("Ctrl+Space")
                    .help("Letters look as their place on the slide has them. Links stay.")
                    .enabled(home.text)
                    .does(C::Home(H::Clear))
                    .into(),
            ],
            vec![
                toggle("bold", "bold", "Bold", "Ctrl+B", "1", f.bold, F::Bold),
                toggle(
                    "italic",
                    "italic",
                    "Italic",
                    "Ctrl+I",
                    "2",
                    f.italic,
                    F::Italic,
                ),
                toggle(
                    "underline",
                    "underline",
                    "Underline",
                    "Ctrl+U",
                    "3",
                    f.underline,
                    F::Underline,
                ),
                toggle(
                    "strike",
                    "strikethrough",
                    "Strikethrough",
                    "",
                    "4",
                    f.strike,
                    F::Strike,
                ),
                Button::new("subscript", "subscript", "Subscript")
                    .letters("5")
                    .keys("Ctrl+=")
                    .on(home.raised == Some(false))
                    .does(C::Home(H::Raise(false)))
                    .into(),
                Button::new("superscript", "superscript", "Superscript")
                    .letters("6")
                    .keys("Ctrl+Shift+=")
                    .on(home.raised == Some(true))
                    .does(C::Home(H::Raise(true)))
                    .into(),
                Button::new("letter-spacing", "letter-spacing", "Character Spacing")
                    .letters("9")
                    .help("The space between letters.")
                    .enabled(home.text)
                    .drop(|shell, _| {
                        let now = shell.slide_ribbon.state.home.letter_spacing;
                        let kinds = LETTER_SPACINGS.map(|(by, name)| {
                            Entry::new(name)
                                .on(by == now)
                                .does(C::Home(H::LetterSpacing(by)))
                        });
                        let more = Entry::new("More Spacing…").does(C::Home(H::AskLetterSpacing));
                        Choices::new(kinds.into_iter().chain([Entry::line(), more]))
                    })
                    .into(),
                Button::new("highlight", "highlighter", "Text Highlight Color")
                    .letters("I")
                    .help("Marks the text like a pen.")
                    .color(home.highlight)
                    .enabled(home.text)
                    .drop(|shell, _| {
                        let now = shell.slide_ribbon.state.home.highlight;
                        let pens = HIGHLIGHTS.map(|(rgb, name)| {
                            Entry::new(name)
                                .swatch(Some(rgb))
                                .on(now == Some(rgb))
                                .does(C::Home(H::Highlight(Some(rgb))))
                        });
                        let none = Entry::new("No color")
                            .swatch(None)
                            .does(C::Home(H::Highlight(None)));
                        Choices::new(std::iter::once(none).chain(pens))
                    })
                    .into(),
                color(
                    Button::new("color", "font-color", "Font Color")
                        .letters("FC")
                        .help("The color of the text.")
                        .color(f.color),
                    "Automatic",
                    |shell| shell.text_format().color,
                    H::Color,
                )
                .into(),
            ],
        ])
    }

    fn slide_paragraph_group(&self) -> Group {
        let f = self.text_format();
        let home = self.slide_ribbon.state.home;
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
                        .on(f.bullets)
                        .help("A list with a sign before each paragraph.")
                        .does(F::Bullets)
                        .into(),
                    Button::new("numbers", "list-ordered", "Numbering")
                        .letters("N")
                        .on(f.numbers)
                        .help("A list with numbers that count by themselves.")
                        .does(F::Numbers)
                        .into(),
                    Button::new("outdent", "indent-less", "Decrease List Level")
                        .letters("AO")
                        .keys("Shift+Tab")
                        .help("One level up in the list.")
                        .does(F::Indent(false))
                        .into(),
                    Button::new("indent", "indent-more", "Increase List Level")
                        .letters("AI")
                        .keys("Tab")
                        .help("One level down in the list.")
                        .does(F::Indent(true))
                        .into(),
                    Button::new("spacing", "line-spacing", "Line Spacing")
                        .letters("K")
                        .help("The space between lines and between paragraphs.")
                        .drop(|_, _| {
                            let more =
                                Entry::new("Line Spacing Options…").does(C::Home(H::AskParagraph));
                            let lines = SPACINGS
                                .map(|l| Entry::new(format!("{l}")).does(F::LineSpacing(l)));
                            let paras = PARA_SPACINGS.map(|(name, before, after)| {
                                Entry::new(name).does(F::ParaSpacing(before, after))
                            });
                            Choices::new(
                                std::iter::once(Entry::heading("Lines"))
                                    .chain(lines)
                                    .chain([Entry::heading("Paragraphs")])
                                    .chain(paras)
                                    .chain([Entry::line(), more]),
                            )
                        })
                        .into(),
                    Button::new("text-direction", "turn-text", "Text Direction")
                        .letters("AX")
                        .help("Turns the text in its box.")
                        .enabled(home.text)
                        .drop(|shell, _| {
                            let now = shell.slide_ribbon.state.home.direction;
                            Choices::new(TURNS.map(|(turn, name)| {
                                Entry::new(name)
                                    .on(now == Some(turn))
                                    .does(C::Home(H::Direction(turn)))
                            }))
                        })
                        .into(),
                ],
                vec![
                    align(
                        "left",
                        "align-left",
                        "Align Left",
                        "Ctrl+L",
                        "AL",
                        ParaAlign::Left,
                    ),
                    align(
                        "center",
                        "align-center",
                        "Center",
                        "Ctrl+E",
                        "AC",
                        ParaAlign::Center,
                    ),
                    align(
                        "right",
                        "align-right",
                        "Align Right",
                        "Ctrl+R",
                        "AR",
                        ParaAlign::Right,
                    ),
                    align(
                        "justify",
                        "align-justify",
                        "Justify",
                        "Ctrl+J",
                        "AJ",
                        ParaAlign::Justify,
                    ),
                    Button::new("text-columns", "columns-2", "Columns")
                        .letters("J")
                        .help("Puts the text of a shape into columns beside each other.")
                        .enabled(home.text && !home.in_cells)
                        .drop(|shell, _| {
                            let now = shell.slide_ribbon.state.home.columns;
                            let kinds = [
                                (1, "One Column", "columns-1"),
                                (2, "Two Columns", "columns-2"),
                                (3, "Three Columns", "columns-3"),
                            ];
                            let kinds = kinds.map(|(n, name, icon)| {
                                Entry::new(name)
                                    .icon(icon)
                                    .on(now == n)
                                    .does(C::Home(H::Columns(n)))
                            });
                            let more = Entry::new("More Columns…").does(C::Home(H::AskColumns));
                            Choices::new(kinds.into_iter().chain([Entry::line(), more]))
                        })
                        .into(),
                    Button::new("align-text", "align-middle", "Align Text")
                        .letters("AT")
                        .help(
                            "Puts the text at the top, in the middle or at the bottom of its box.",
                        )
                        .enabled(home.text)
                        .drop(|shell, _| {
                            let now = shell.slide_ribbon.state.home.anchor;
                            Choices::new(ANCHORS.map(|(anchor, name, icon)| {
                                Entry::new(name)
                                    .icon(icon)
                                    .on(now == Some(anchor))
                                    .does(C::Home(H::Anchor(anchor)))
                            }))
                        })
                        .into(),
                ],
            ])
            .more("Everything about the paragraph", C::Home(H::AskParagraph))
    }

    fn slide_drawing_group(&self) -> Group {
        let there = self.slide_ribbon.state.shape_selected;
        Group::new("drawing", "Drawing", "square")
            .item(
                Button::new("home-shapes", "square", "Shapes")
                    .big()
                    .letters("SH")
                    .help("Lines, boxes, arrows, stars and more. Drag on the slide to draw one.")
                    .opens(pickers::shapes(true, |pick| {
                        C::Place(InsertCommand::Shape(pick)).into()
                    })),
            )
            .item(
                Button::new("home-text-box", "type", "Text Box")
                    .letters("X1")
                    .help("Drag on the slide, then type.")
                    .does(C::Insert(NewShape::TextBox)),
            )
            .item(
                Button::new("arrange", "align-middle", "Arrange")
                    .letters("G")
                    .help("Which shape lies in front, groups, and shapes in line.")
                    .enabled(there)
                    .drop(|_, _| arrangements()),
            )
            .item(
                super::slides_shape::quick_styles("SS")
                    .enabled(self.slide_ribbon.state.home.can_style),
            )
            .item(color(
                Button::new("fill", "paint-bucket", "Fill")
                    .letters("SF")
                    .help("The color inside the selected shapes.")
                    .enabled(there),
                "No fill",
                |_| None,
                H::Fill,
            ))
            .item(color(
                Button::new("outline", "pen-line", "Outline")
                    .letters("SO")
                    .help("The color of the line around the selected shapes.")
                    .enabled(there),
                "No outline",
                |_| None,
                H::Outline,
            ))
            .item(
                Button::new("shape-line", "minus", "Line")
                    .letters("SW")
                    .help("How thick the line is, and its dashes.")
                    .enabled(there)
                    .drop(|_, _| {
                        let widths =
                            WIDTHS.map(|w| Entry::new(format!("{w} pt")).does(C::OutlineWidth(w)));
                        let dashes =
                            DASHES.map(|(dash, name)| Entry::new(name).does(C::OutlineDash(dash)));
                        Choices::new(widths.into_iter().chain([Entry::line()]).chain(dashes))
                    }),
            )
            .item(
                Button::new("effects", "circle", "Effects")
                    .letters("SE")
                    .help("Two colors that run into each other, a picture inside, a shadow.")
                    .enabled(there)
                    .drop(|_, _| {
                        let gradients = GRADIENTS.map(|(from, to, name)| {
                            Entry::new(format!("{name} gradient"))
                                .swatch(Some(to))
                                .does(C::Gradient(from, to))
                        });
                        Choices::new(gradients.into_iter().chain([
                            Entry::new("Picture from a file…").does(C::FillPicture),
                            Entry::line(),
                            Entry::new("Shadow").does(C::Shadow(true)),
                            Entry::new("No shadow").does(C::Shadow(false)),
                        ]))
                    }),
            )
            .item(
                Button::new("format-pane", "settings", "Format Pane")
                    .letters("O")
                    .help("Fill, line, shadow, size, place and text box in numbers, beside the slide.")
                    .does(C::Home(H::FormatPane)),
            )
    }

    fn slide_find_group(&self) -> Group {
        let s = &self.slide_ribbon.state;
        Group::new("editing", "Editing", "search")
            .item(
                Button::new("find", "search", "Find")
                    .letters("FD")
                    .keys("Ctrl+F")
                    .help("Find text on all slides.")
                    .does(C::Find),
            )
            .item(
                Button::new("replace", "refresh", "Replace")
                    .letters("R")
                    .keys("Ctrl+H")
                    .help("Put other text in the place of what is found.")
                    .does(C::Replace),
            )
            .item(
                Button::new("select", "mouse-pointer", "Select")
                    .letters("SL")
                    .help("All shapes of the slide, or one of them by its name.")
                    .drop(|_, _| {
                        Choices::new([
                            Entry::new("Select All")
                                .icon("mouse-pointer")
                                .keys("Ctrl+A")
                                .does(C::Home(H::SelectAll)),
                            Entry::new("Selection Pane")
                                .icon("list-checks")
                                .keys("Alt+F10")
                                .does(C::Home(H::SelectionPane)),
                        ])
                    }),
            )
            .item(
                Button::new("format-painter", "paintbrush", "Format Painter")
                    .letters("FP")
                    .help("Give the next shape you click the look of this one.")
                    .enabled(s.shape_selected || s.painting)
                    .on(s.painting)
                    .does(C::FormatPainter),
            )
    }
}

fn arrangements() -> Choices {
    let align = |name, icon: &'static str, a| Entry::new(name).icon(icon).does(C::AlignShapes(a));
    Choices::new([
        Entry::new("Bring to Front")
            .icon("bring-to-front")
            .does(C::BringToFront),
        Entry::new("Send to Back")
            .icon("send-to-back")
            .does(C::SendToBack),
        Entry::new("Bring Forward").does(C::Home(H::Step(true))),
        Entry::new("Send Backward").does(C::Home(H::Step(false))),
        Entry::line(),
        Entry::new("Group")
            .icon("group-cells")
            .keys("Ctrl+G")
            .does(C::Group),
        Entry::new("Ungroup")
            .icon("ungroup-cells")
            .keys("Ctrl+Shift+G")
            .does(C::Ungroup),
        Entry::line(),
        align("Align Left", "align-left", ShapeAlign::Left),
        align("Align Center", "align-center", ShapeAlign::Center),
        align("Align Right", "align-right", ShapeAlign::Right),
        align("Align Top", "align-top", ShapeAlign::Top),
        align("Align Middle", "align-middle", ShapeAlign::Middle),
        align("Align Bottom", "align-bottom", ShapeAlign::Bottom),
        Entry::line(),
        Entry::new("Distribute Horizontally").does(C::Distribute { across: true }),
        Entry::new("Distribute Vertically").does(C::Distribute { across: false }),
        Entry::line(),
        Entry::new("Selection Pane")
            .icon("list-checks")
            .keys("Alt+F10")
            .does(C::Home(H::SelectionPane)),
    ])
}
