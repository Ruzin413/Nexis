//! The tabs of a selected shape, picture and diagram, and the groups that
//! all objects of a slide have.

use super::Shell;
use super::home_slides::{DASHES, GRADIENTS, WIDTHS, color};
use super::number::Number;
use super::pickers;
use super::ribbon::{Button, Choices, Entry, Group};
use super::slides_shape::quick_styles;
use crate::actions::{
    InsertCommand as I, ShapeAlign, SlideCommand as C, SlideHomeCommand as H,
    SlideShapeCommand as S,
};

/// The most PowerPoint takes, in points.
const MOST: f64 = 4032.0;

fn act(s: S) -> C {
    C::Shape(s)
}

impl Shell {
    pub(super) fn slide_shape_groups(&self) -> Vec<Group> {
        vec![
            self.slide_shape_look_group(),
            self.slide_fancy_group(),
            self.slide_arrange_group(),
            self.slide_size_group("shape-size", "Size"),
        ]
    }

    fn slide_shape_look_group(&self) -> Group {
        let state = &self.slide_ribbon.state;
        let line = state.insert.line.is_some();
        Group::new("shape", "Shape", "square")
            .item(quick_styles("S").enabled(state.home.can_style))
            .item(color(
                Button::new("shape-fill", "paint-bucket", "Fill")
                    .letters("SF")
                    .help("The color inside the shape.")
                    .enabled(!line),
                "No fill",
                |_| None,
                H::Fill,
            ))
            .item(color(
                Button::new("shape-outline", "pen-line", "Outline")
                    .letters("SO")
                    .help("The color of the line around the shape."),
                "No outline",
                |_| None,
                H::Outline,
            ))
            .item(
                Button::new("shape-change", "refresh", "Change Shape")
                    .letters("E")
                    .help("Another form with the same text and colors.")
                    .enabled(state.insert.shape && !line)
                    .opens(pickers::shapes(false, |pick| {
                        C::Place(I::ChangeShape(pick.preset)).into()
                    })),
            )
            .item(
                Button::new("shape-weight", "line-spacing", "Weight")
                    .letters("SW")
                    .help("How thick the line is, and its dashes.")
                    .drop(|_, _| line_entries()),
            )
            .item(
                Button::new("shape-effects", "circle", "Effects")
                    .letters("SE")
                    .help("Two colors that run into each other, a picture inside, a shadow.")
                    .drop(|_, _| effect_entries()),
            )
            .item(
                Button::new("shape-text", "type", "Edit Text")
                    .letters("X")
                    .help("Type in the shape. A double click does the same.")
                    .enabled(state.shape.can_type)
                    .does(act(S::EditText)),
            )
    }

    fn slide_fancy_group(&self) -> Group {
        let fancy = &self.slide_ribbon.state.fancy;
        Group::new("shape-words", "Text", "type")
            .item(
                Button::new("text-look", "sparkles", "Text Look")
                    .letters("TL")
                    .help("Letters with a gradient, a line or a shadow, for all text of the shape.")
                    .enabled(fancy.text)
                    .opens(pickers::fancy_styles(
                        |shell| shell.slide_ribbon.state.fancy.styles.clone(),
                        |i| C::Place(I::Fancy(i)).into(),
                    )),
            )
            .item(
                Button::new("text-bend", "rainbow", "Bend Text")
                    .letters("TB")
                    .help("Stretch and bend the text into an arch, a circle, a wave and more.")
                    .enabled(fancy.bends)
                    .on(fancy.form.is_some())
                    .opens(pickers::bends(
                        |shell| shell.slide_ribbon.state.fancy.form,
                        |form| C::Place(I::Bend(form)).into(),
                    )),
            )
            .item(
                Button::new("text-shadow", "copy", "Text Shadow")
                    .letters("TS")
                    .help("A soft shadow behind the letters.")
                    .enabled(fancy.text)
                    .on(fancy.shadow)
                    .does(C::Place(I::LetterShadow(!fancy.shadow))),
            )
    }

    pub(super) fn slide_picture_groups(&self) -> Vec<Group> {
        let state = &self.slide_ribbon.state;
        let picture = Group::new("picture", "Picture", "image")
            .item(
                Button::new("picture-crop", "scissors", "Crop")
                    .big()
                    .letters("V")
                    .help("Drag the handles to cut off the edges. What is cut stays in the file.")
                    .on(state.cropping)
                    .does(C::ToggleCrop),
            )
            .item(
                Button::new("picture-replace", "refresh", "Change Picture")
                    .letters("G")
                    .help("Another picture in the same place, as wide as this one.")
                    .does(act(S::ReplacePicture)),
            )
            .item(
                Button::new("picture-reset", "rotate-ccw", "Reset Picture")
                    .letters("Q")
                    .help("Uncropped, upright, without line and shadow, and in its own size again.")
                    .does(act(S::ResetPicture)),
            );
        let look = Group::new("picture-look", "Picture Styles", "sparkles")
            .item(color(
                Button::new("picture-border", "pen-line", "Picture Border")
                    .letters("SO")
                    .help("The color of the line around the picture."),
                "No outline",
                |_| None,
                H::Outline,
            ))
            .item(
                Button::new("picture-weight", "line-spacing", "Weight")
                    .letters("SW")
                    .help("How thick the line is, and its dashes.")
                    .drop(|_, _| line_entries()),
            )
            .item(
                Button::new("picture-shadow", "copy", "Shadow")
                    .letters("SE")
                    .help("A soft shadow behind the picture.")
                    .drop(|_, _| {
                        Choices::new([
                            Entry::new("Shadow").does(C::Shadow(true)),
                            Entry::new("No shadow").does(C::Shadow(false)),
                        ])
                    }),
            );
        vec![
            picture,
            look,
            self.slide_arrange_group(),
            self.slide_size_group("picture-size", "Size"),
        ]
    }

    pub(super) fn slide_diagram_groups(&self) -> Vec<Group> {
        let diagram = Group::new("diagram-tab", "Diagram", "network").item(
            Button::new("diagram-tab-list", "list-tree", "Edit Diagram")
                .big()
                .letters("ML")
                .help("The list the diagram is drawn from, its kind and its colors.")
                .does(C::Place(I::DiagramList)),
        );
        vec![
            diagram,
            self.slide_arrange_group(),
            self.slide_size_group("diagram-size", "Size"),
        ]
    }

    /// The group that all objects have.
    pub(super) fn slide_arrange_group(&self) -> Group {
        let s = self.slide_ribbon.state.shape;
        let some = self.slide_ribbon.state.shape_selected;
        let order = |id, icon, name, letters, front: bool, all: (&'static str, C), help| {
            Button::new(id, icon, name)
                .letters(letters)
                .help(help)
                .enabled(some)
                .does(C::Home(H::Step(front)))
                .drop(move |_, _| {
                    Choices::new([
                        Entry::new(name).icon(icon).does(C::Home(H::Step(front))),
                        Entry::new(all.0).icon(icon).does(all.1.clone()),
                    ])
                })
        };
        Group::new("arrange", "Arrange", "layout-template")
            .item(order(
                "object-forward",
                "bring-to-front",
                "Bring Forward",
                "AF",
                true,
                ("Bring to Front", C::BringToFront),
                "Put the object over the next one that covers it.",
            ))
            .item(order(
                "object-backward",
                "send-to-back",
                "Send Backward",
                "AE",
                false,
                ("Send to Back", C::SendToBack),
                "Put the object under the next one that it covers.",
            ))
            .item(
                Button::new("object-list", "list-checks", "Selection Pane")
                    .letters("AP")
                    .keys("Alt+F10")
                    .help("A list of all objects, to select, hide and name them.")
                    .does(C::Home(H::SelectionPane)),
            )
            .item(
                Button::new("object-align", "align-left", "Align")
                    .letters("AA")
                    .help("Align the object with the slide, or several with each other.")
                    .enabled(some)
                    .drop(|shell, _| {
                        let three = shell.slide_ribbon.state.shape.three;
                        let one =
                            |name, icon, to| Entry::new(name).icon(icon).does(C::AlignShapes(to));
                        let spread = |name, icon, across| {
                            Entry::new(name)
                                .icon(icon)
                                .help("The same room between the objects. Select three or more.")
                                .enabled(three)
                                .does(C::Distribute { across })
                        };
                        Choices::new([
                            one("Align Left", "align-left", ShapeAlign::Left),
                            one("Align Center", "align-center", ShapeAlign::Center),
                            one("Align Right", "align-right", ShapeAlign::Right),
                            Entry::line(),
                            one("Align Top", "align-top", ShapeAlign::Top),
                            one("Align Middle", "align-middle", ShapeAlign::Middle),
                            one("Align Bottom", "align-bottom", ShapeAlign::Bottom),
                            Entry::line(),
                            spread("Distribute Horizontally", "distribute-across", true),
                            spread("Distribute Vertically", "distribute-down", false),
                        ])
                    }),
            )
            .item(
                Button::new("object-rotate", "redo-2", "Rotate")
                    .letters("AY")
                    .help("Turn or mirror the object. Tables and charts stay upright.")
                    .enabled(s.can_turn)
                    .drop(|_, _| {
                        let one = |name, icon, c| Entry::new(name).icon(icon).does(act(c));
                        Choices::new([
                            one("Rotate Right 90°", "redo-2", S::Turn(90)),
                            one("Rotate Left 90°", "undo-2", S::Turn(-90)),
                            one("Flip Vertical", "flip-vertical", S::Flip { across: false }),
                            one(
                                "Flip Horizontal",
                                "flip-horizontal",
                                S::Flip { across: true },
                            ),
                        ])
                    }),
            )
            .item(
                Button::new("object-group", "group-objects", "Group")
                    .letters("AG")
                    .help("Make one object of several. Select them with Ctrl held down.")
                    .enabled(s.can_group || s.can_ungroup)
                    .drop(|shell, _| {
                        let s = shell.slide_ribbon.state.shape;
                        Choices::new([
                            Entry::new("Group")
                                .icon("group-objects")
                                .keys("Ctrl+G")
                                .enabled(s.can_group)
                                .does(C::Group),
                            Entry::new("Ungroup")
                                .icon("ungroup-objects")
                                .keys("Ctrl+Shift+G")
                                .enabled(s.can_ungroup)
                                .does(C::Ungroup),
                        ])
                    }),
            )
    }

    /// Height and width of what is selected, and its text for people who do
    /// not see it.
    pub(super) fn slide_size_group(&self, id: &'static str, name: &'static str) -> Group {
        let s = self.slide_ribbon.state.shape;
        Group::new(id, name, "square-arrow-out-down-right")
            .rows([
                vec![
                    Number::length("object-height", "Height", s.size.map(|s| s.1))
                        .range(0.0, MOST)
                        .letters("H")
                        .enabled(s.size.is_some())
                        .does(|v| act(S::Height(v)).into())
                        .into(),
                    Button::new("object-alt", "accessibility", "Alt Text")
                        .letters("AT")
                        .help("Say in words what is shown, for people who cannot see it.")
                        .enabled(s.one)
                        .does(act(S::AltText))
                        .into(),
                ],
                vec![
                    Number::length("object-width", "Width", s.size.map(|s| s.0))
                        .range(0.0, MOST)
                        .letters("W")
                        .enabled(s.size.is_some())
                        .does(|v| act(S::Width(v)).into())
                        .into(),
                    Button::new("object-details", "settings", "Size and Position")
                        .letters("SZ")
                        .help("Size, turn and place in numbers, beside the slide.")
                        .does(C::Home(H::SizePane))
                        .into(),
                ],
            ])
            .more("Size, turn and place in numbers", C::Home(H::SizePane))
    }
}

fn line_entries() -> Choices {
    let widths = WIDTHS.map(|w| Entry::new(format!("{w} pt")).does(C::OutlineWidth(w)));
    let dashes = DASHES.map(|(dash, name)| Entry::new(name).does(C::OutlineDash(dash)));
    Choices::new(widths.into_iter().chain([Entry::line()]).chain(dashes))
}

fn effect_entries() -> Choices {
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
}
