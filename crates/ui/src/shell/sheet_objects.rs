//! Pictures, shapes and text boxes over the cells: their buttons on the
//! Insert tab, how they are arranged, and the tab of the selected ones.

use super::Shell;
use super::pickers;
use super::ribbon::{Act, Button, Choices, Entry, Group};
use super::word_objects::WEIGHTS;
use crate::actions::{
    ObjectAlign as A, ObjectKind, ObjectOrder as O, SheetCommand, SheetObject,
    SheetObjectCommand as C, SlideFancyState,
};
use crate::color_picker::{Colors, Picked};
use crate::colors::{OFFICE, Paint};

fn act(command: C) -> SheetCommand {
    SheetCommand::Object(command)
}

/// Dashes by their names in the file.
const DASHES: [(&str, &str); 7] = [
    ("solid", "Solid"),
    ("sysDot", "Round dots"),
    ("sysDash", "Square dots"),
    ("dash", "Dashes"),
    ("dashDot", "Dash and dot"),
    ("lgDash", "Long dashes"),
    ("lgDashDot", "Long dash and dot"),
];

fn paint(id: &'static str, icon: &'static str, name: &'static str, fill: bool) -> Button {
    let command = move |paint| match fill {
        true => C::Fill(paint),
        false => C::Outline(paint),
    };
    Button::new(id, icon, name).opens(pickers::colors(
        move |shell| {
            let s = shell.sheet_format.chosen;
            let now = s.map_or_else(Default::default, |s| if fill { s.fill } else { s.outline });
            let theme = s.map_or(OFFICE, |s| s.theme);
            Colors::new(theme, now).clear(if fill { "No fill" } else { "No outline" })
        },
        move |picked| match picked {
            Picked::Choose(paint) => Some(act(command(paint)).into()),
            Picked::Try(_) | Picked::Leave => None,
        },
    ))
}

/// Pictures, Shapes and Icons on the Insert tab.
pub(super) fn illustrations_group() -> Group {
    Group::new("illustrations", "Illustrations", "image")
        .item(
            Button::new("sheet-pictures", "image", "Pictures")
                .big()
                .letters("P")
                .help("Put pictures from files over the cells.")
                .does(act(C::Pictures)),
        )
        .item(
            Button::new("sheet-shapes", "square", "Shapes")
                .big()
                .letters("SH")
                .help("Lines, boxes, arrows, stars and more. Drag over the cells to draw one.")
                .opens(pickers::shapes(true, |pick| act(C::Draw(pick)).into())),
        )
        .item(
            Button::new("sheet-icons", "star", "Icons")
                .big()
                .letters("NC")
                .help("Small pictures that take the colors of the workbook.")
                .opens(pickers::icons(|name| act(C::Icon(name)).into())),
        )
        .item(
            Button::new("sheet-diagram", "network", "Diagram")
                .big()
                .letters("M")
                .help("Steps, cycles, trees and more, drawn from a list you type.")
                .opens(pickers::diagrams(|kind| act(C::Diagram(kind)).into())),
        )
}

pub(super) fn text_box_button() -> Button {
    Button::new("sheet-text-box", "type", "Text Box")
        .big()
        .letters("X")
        .help("Drag over the cells to draw a box for text, or click for the usual size.")
        .does(act(C::TextBox))
}

pub(super) fn fancy_button() -> Button {
    Button::new("sheet-fancy-text", "sparkles", "Fancy Text")
        .big()
        .letters("W")
        .help("Letters with a gradient, a line or a shadow, for new or marked text.")
        .opens(pickers::fancy_styles(
            |shell| shell.sheet_format.fancy.styles.clone(),
            |i| act(C::Fancy(i)).into(),
        ))
}

/// How the letters of the selected shapes look.
fn letters_group(s: &SlideFancyState) -> Group {
    Group::new("sheet-letters", "Text", "type")
        .item(
            Button::new("sheet-letter-style", "sparkles", "Text Style")
                .letters("TS")
                .help("Ready-made looks for the text of the selected shape.")
                .enabled(s.text)
                .opens(pickers::fancy_styles(
                    |shell| shell.sheet_format.fancy.styles.clone(),
                    |i| act(C::LetterStyle(i)).into(),
                )),
        )
        .item(
            Button::new("sheet-bend-text", "rainbow", "Bend Text")
                .letters("TB")
                .help("Bend the text of the selected shape into an arch, a circle, a wave...")
                .enabled(s.bends)
                .on(s.form.is_some())
                .opens(pickers::bends(
                    |shell| shell.sheet_format.fancy.form,
                    |form| act(C::Bend(form)).into(),
                )),
        )
        .item(
            Button::new("sheet-letter-line", "pen-line", "Text Outline")
                .letters("TO")
                .help("A line around the letters of the selected text.")
                .enabled(s.text)
                .color(s.line)
                .opens(pickers::colors(
                    |shell| {
                        let format = &shell.sheet_format;
                        let theme = format.chosen.map_or(OFFICE, |s| s.theme);
                        let now = format.fancy.line.map_or(Paint::Clear, Paint::Rgb);
                        Colors::new(theme, now).clear("No outline")
                    },
                    |picked| match picked {
                        Picked::Choose(paint) => Some(Act::run(move |shell, _, cx| {
                            let theme = shell.sheet_format.chosen.map_or(OFFICE, |s| s.theme);
                            let line = C::LetterLine(paint.rgb(&theme));
                            cx.emit(act(line));
                        })),
                        _ => None,
                    },
                )),
        )
        .item(
            Button::new("sheet-letter-shadow", "copy", "Text Shadow")
                .letters("TH")
                .help("A soft shadow behind the letters of the selected text.")
                .enabled(s.text)
                .on(s.shadow)
                .does(act(C::LetterShadow(!s.shadow))),
        )
}

fn diagram_group() -> Group {
    Group::new("sheet-diagrams", "Diagram", "network").item(
        Button::new("sheet-diagram-list", "list-tree", "Edit Diagram")
            .big()
            .letters("ML")
            .help("The list the selected diagram is drawn from, its kind and its colors.")
            .does(act(C::DiagramList)),
    )
}

fn weights(now: u16) -> Choices {
    Choices::new(WEIGHTS.map(|(w, name)| Entry::new(name).on(w == now).does(act(C::Weight(w)))))
}

fn shape_group(s: SheetObject) -> Group {
    let line = s.kind == ObjectKind::Line;
    let picture = s.kind == ObjectKind::Picture;
    let mut group = Group::new("sheet-shape", "Shape", "square");
    if !picture {
        group = group
            .item(
                Button::new("sheet-shape-text", "type", "Edit Text")
                    .big()
                    .letters("X")
                    .keys("F2")
                    .help("Type in the shape. A double click does the same.")
                    .enabled(s.takes_text && s.count == 1)
                    .does(act(C::EditText)),
            )
            .item(
                paint("sheet-shape-fill", "paint-bucket", "Fill", true)
                    .letters("SF")
                    .help("The color inside the shape.")
                    .enabled(!line),
            );
    }
    group = group
        .item(
            paint("sheet-shape-outline", "pen-line", "Outline", false)
                .letters("SO")
                .help("The color of the line around it."),
        )
        .item(
            Button::new("sheet-shape-weight", "minus", "Weight")
                .letters("SW")
                .help("How thick the outline is.")
                .drop(move |_, _| weights(s.weight)),
        )
        .item(
            Button::new("sheet-shape-dashes", "line-numbers", "Dashes")
                .letters("SD")
                .help("A solid line, dots or dashes.")
                .drop(|_, _| {
                    Choices::new(
                        DASHES.map(|(dash, name)| Entry::new(name).does(act(C::Dash(dash)))),
                    )
                }),
        );
    if line {
        group = group.item(
            Button::new("sheet-arrows", "arrow-right", "Arrows")
                .letters("AR")
                .help("Arrows at the ends of the line.")
                .drop(move |_, _| {
                    let entry = |name, on: [bool; 2]| {
                        Entry::new(name)
                            .on(s.arrows == Some(on))
                            .does(act(C::Arrows(on)))
                    };
                    Choices::new([
                        entry("None", [false, false]),
                        entry("At the Start", [true, false]),
                        entry("At the End", [false, true]),
                        entry("At Both Ends", [true, true]),
                    ])
                }),
        );
    }
    group = group.item(
        Button::new("sheet-shadow", "copy", "Shadow")
            .letters("SE")
            .help("A soft shadow below and to the right.")
            .drop(|_, _| {
                Choices::new([
                    Entry::new("No Shadow").does(act(C::Shadow(false))),
                    Entry::new("Shadow").does(act(C::Shadow(true))),
                ])
            }),
    );
    if !line && !picture {
        group = group.item(
            Button::new("sheet-change-shape", "refresh", "Change Shape")
                .letters("EN")
                .help("Give the shape another form; its text and colors stay.")
                .opens(pickers::shapes(false, |pick| {
                    act(C::ChangeShape(pick.preset)).into()
                })),
        );
    }
    group
}

fn size_group() -> Group {
    Group::new("sheet-object-size", "Size", "square-arrow-out-down-right")
        .item(
            Button::new("sheet-size", "settings", "Size")
                .big()
                .letters("SZ")
                .help("Give the width, height and rotation as numbers.")
                .does(act(C::Size)),
        )
        .item(
            Button::new("sheet-alt", "accessibility", "Alt Text")
                .big()
                .letters("AT")
                .help("Say in words what is shown, for people who cannot see it.")
                .does(act(C::AltText)),
        )
}

impl Shell {
    /// The name of the tab for the selected objects; charts have their own.
    pub(super) fn sheet_object_tab(&self) -> Option<&'static str> {
        let s = self.sheet_format.chosen?;
        match s.kind {
            ObjectKind::Picture => Some("Picture"),
            ObjectKind::Chart | ObjectKind::File | ObjectKind::Signature => None,
            _ => Some("Shape"),
        }
    }

    pub(super) fn sheet_object_groups(&self) -> Vec<Group> {
        let Some(s) = self.sheet_format.chosen else {
            return Vec::new();
        };
        let mut groups = vec![shape_group(s)];
        if s.diagram {
            groups.insert(0, diagram_group());
        }
        if s.kind != ObjectKind::Picture && s.kind != ObjectKind::Line {
            groups.push(letters_group(&self.sheet_format.fancy));
        }
        groups.extend([self.sheet_arrange_group(), size_group()]);
        groups
    }

    /// Order, places and groups of the objects on the sheet; gray while none
    /// is selected.
    pub(super) fn sheet_arrange_group(&self) -> Group {
        let s = self.sheet_format.chosen;
        let some = s.is_some();
        let count = s.map_or(0, |s| s.count);
        let turns = s.is_some_and(|s| s.kind != ObjectKind::Chart || s.count > 1);
        let (can_group, can_ungroup) = s.map_or((false, false), |s| (s.can_group, s.can_ungroup));
        let order = |id, icon, name, letters, one: O, all: O, all_name, help| {
            Button::new(id, icon, name)
                .letters(letters)
                .help(help)
                .enabled(some)
                .does(act(C::Order(one)))
                .drop(move |_, _| {
                    Choices::new([
                        Entry::new(name).icon(icon).does(act(C::Order(one))),
                        Entry::new(all_name).icon(icon).does(act(C::Order(all))),
                    ])
                })
        };
        Group::new("arrange", "Arrange", "bring-to-front")
            .item(order(
                "sheet-forward",
                "bring-to-front",
                "Bring Forward",
                "AF",
                O::Forward,
                O::ToFront,
                "Bring to Front",
                "Put the object over the next one that covers it.",
            ))
            .item(order(
                "sheet-backward",
                "send-to-back",
                "Send Backward",
                "AE",
                O::Backward,
                O::ToBack,
                "Send to Back",
                "Put the object under the next one that it covers.",
            ))
            .item(
                Button::new("sheet-pane", "list-checks", "Selection Pane")
                    .letters("AP")
                    .help("All objects of the sheet by name: select, hide, rename and sort them.")
                    .on(self.sheet_format.object_pane)
                    .does(act(C::Pane)),
            )
            .item(
                Button::new("sheet-align", "align-left", "Align")
                    .letters("AA")
                    .help("Line up two or more objects, or give three the same gaps.")
                    .enabled(count > 1)
                    .drop(move |_, _| {
                        let one =
                            |name, icon, to| Entry::new(name).icon(icon).does(act(C::Align(to)));
                        let gaps = |name, across| {
                            Entry::new(name)
                                .enabled(count > 2)
                                .does(act(C::Distribute { across }))
                        };
                        Choices::new([
                            one("Align Left", "align-left", A::Left),
                            one("Align Center", "align-center", A::Center),
                            one("Align Right", "align-right", A::Right),
                            Entry::line(),
                            one("Align Top", "align-top", A::Top),
                            one("Align Middle", "align-middle", A::Middle),
                            one("Align Bottom", "align-bottom", A::Bottom),
                            Entry::line(),
                            gaps("Distribute Horizontally", true),
                            gaps("Distribute Vertically", false),
                        ])
                    }),
            )
            .item(
                Button::new("sheet-group", "group-cells", "Group")
                    .letters("AG")
                    .help("Make one object of several, or take it apart again.")
                    .enabled(can_group || can_ungroup)
                    .drop(move |_, _| {
                        Choices::new([
                            Entry::new("Group")
                                .icon("group-cells")
                                .enabled(can_group)
                                .does(act(C::Group)),
                            Entry::new("Ungroup")
                                .icon("ungroup-cells")
                                .enabled(can_ungroup)
                                .does(act(C::Ungroup)),
                        ])
                    }),
            )
            .item(
                Button::new("sheet-rotate", "redo-2", "Rotate")
                    .letters("AY")
                    .help("Turn or mirror the object.")
                    .enabled(some && turns)
                    .drop(|_, _| {
                        let one = |name, icon, c| Entry::new(name).icon(icon).does(act(c));
                        Choices::new([
                            one("Rotate Right 90°", "redo-2", C::Turn(90)),
                            one("Rotate Left 90°", "undo-2", C::Turn(-90)),
                            one("Flip Vertical", "flip-vertical", C::Flip { across: false }),
                            one(
                                "Flip Horizontal",
                                "flip-horizontal",
                                C::Flip { across: true },
                            ),
                            Entry::line(),
                            Entry::new("Size and Rotation...").does(act(C::Size)),
                        ])
                    }),
            )
    }
}
