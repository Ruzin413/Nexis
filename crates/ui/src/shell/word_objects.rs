//! The tabs that come with a selected picture, shape, text box or chart.

use super::Shell;
use super::pickers;
use super::ribbon::{Button, Choices, Entry, Group};
use crate::actions::{
    ObjectAlign as A, ObjectKind, ObjectOrder as O, ObjectWrap, WordCommand,
    WordObjectCommand as C, WordObjectState,
};
use crate::color_picker::{Colors, Picked};
use crate::theme::{self, rgb};
use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, px};

fn act(command: C) -> WordCommand {
    WordCommand::Object(command)
}

/// Width of the outline: eighths of a point, and its name.
pub(super) const WEIGHTS: [(u16, &str); 9] = [
    (2, "¼ pt"),
    (4, "½ pt"),
    (6, "¾ pt"),
    (8, "1 pt"),
    (12, "1½ pt"),
    (18, "2¼ pt"),
    (24, "3 pt"),
    (36, "4½ pt"),
    (48, "6 pt"),
];

const PLACES: [[&str; 3]; 3] = [
    ["Top left", "Top center", "Top right"],
    ["Middle left", "Middle center", "Middle right"],
    ["Bottom left", "Bottom center", "Bottom right"],
];

/// A small page with an object at one of its nine places.
fn place(x: u8, y: u8) -> AnyElement {
    const PAGE: (f32, f32) = (42., 54.);
    const OBJECT: (f32, f32) = (14., 14.);
    let at = |n: u8, room: f32, size: f32| 5. + f32::from(n) * (room - 12. - size) / 2.;
    let (left, top) = (at(x, PAGE.0, OBJECT.0), at(y, PAGE.1, OBJECT.1));
    let lines = (0..9).map(|i| {
        div()
            .absolute()
            .left(px(5.))
            .top(px(5. + 5. * i as f32))
            .w(px(PAGE.0 - 12.))
            .h(px(2.))
            .bg(rgb(0xC8_CCD2))
    });
    div()
        .relative()
        .w(px(PAGE.0))
        .h(px(PAGE.1))
        .bg(rgb(0xFF_FFFF))
        .border_1()
        .border_color(rgb(theme::BORDER))
        .children(lines)
        .child(
            div()
                .absolute()
                .left(px(left - 2.))
                .top(px(top - 1.))
                .w(px(OBJECT.0 + 4.))
                .h(px(OBJECT.1 + 2.))
                .border_2()
                .border_color(rgb(0xFF_FFFF))
                .bg(rgb(0x44_72C4)),
        )
        .into_any_element()
}

fn object(shell: &Shell) -> Option<WordObjectState> {
    shell.word_ribbon.state.object
}

fn wraps(now: Option<ObjectWrap>) -> Choices {
    let line = Entry::new("In Line with Text")
        .help("The object stands in the line like a letter.")
        .on(now.is_none())
        .does(act(C::Wrap(None)));
    let others = ObjectWrap::ALL.map(|(wrap, name, help)| {
        Entry::new(name)
            .help(help)
            .on(now == Some(wrap))
            .does(act(C::Wrap(Some(wrap))))
    });
    Choices::new([line, Entry::line()].into_iter().chain(others))
}

/// The group that all objects have.
pub(super) fn arrange_group(s: Option<WordObjectState>) -> Group {
    let some = s.is_some();
    let floats = s.is_some_and(|s| s.wrap.is_some());
    let turns = s.is_some_and(|s| s.kind != ObjectKind::Chart);
    let order = |id, icon, name, letters, one: O, all: O, all_name, help| {
        Button::new(id, icon, name)
            .letters(letters)
            .help(help)
            .enabled(floats)
            .does(act(C::Order(one)))
            .drop(move |_, _| {
                Choices::new([
                    Entry::new(name).icon(icon).does(act(C::Order(one))),
                    Entry::new(all_name).icon(icon).does(act(C::Order(all))),
                ])
            })
    };
    Group::new("arrange", "Arrange", "layout-template")
        .item(
            Button::new("object-position", "layout-template", "Position")
                .big()
                .letters("PO")
                .help("Put the object at a place on the page, with text around it.")
                .enabled(some)
                .drop(|_, _| {
                    let places = (0..9u8).map(|i| {
                        let (x, y) = (i % 3, i / 3);
                        Entry::new(PLACES[usize::from(y)][usize::from(x)])
                            .draw(move || place(x, y))
                            .does(act(C::Position(x, y)))
                    });
                    Choices::new(places).tiles(3)
                }),
        )
        .item(
            Button::new("object-wrap", "wrap-text", "Wrap Text")
                .big()
                .letters("TW")
                .help("How the text goes around the object.")
                .enabled(some)
                .drop(|shell, _| wraps(object(shell).and_then(|s| s.wrap))),
        )
        .item(order(
            "object-forward",
            "bring-to-front",
            "Bring Forward",
            "AF",
            O::Forward,
            O::ToFront,
            "Bring to Front",
            "Put the object over the next one that covers it.",
        ))
        .item(order(
            "object-backward",
            "send-to-back",
            "Send Backward",
            "AE",
            O::Backward,
            O::ToBack,
            "Send to Back",
            "Put the object under the next one that it covers.",
        ))
        .item(
            Button::new("object-align", "align-left", "Align")
                .letters("AA")
                .help("Align the object with the margins of the page, or several with each other.")
                .enabled(some)
                .drop(|shell, _| {
                    let s = object(shell);
                    let floats = s.is_some_and(|s| s.wrap.is_some());
                    let three = s.is_some_and(|s| s.count > 2);
                    let spread = |name, icon, across| {
                        Entry::new(name)
                            .icon(icon)
                            .help("The same room between the objects. Select three or more.")
                            .enabled(three)
                            .does(act(C::Distribute { across }))
                    };
                    let one = |name, icon, to, can| {
                        Entry::new(name)
                            .icon(icon)
                            .enabled(can)
                            .does(act(C::Align(to)))
                    };
                    Choices::new([
                        one("Align Left", "align-left", A::Left, true),
                        one("Align Center", "align-center", A::Center, true),
                        one("Align Right", "align-right", A::Right, true),
                        Entry::line(),
                        one("Align Top", "align-top", A::Top, floats),
                        one("Align Middle", "align-middle", A::Middle, floats),
                        one("Align Bottom", "align-bottom", A::Bottom, floats),
                        Entry::line(),
                        spread("Distribute Horizontally", "distribute-across", true),
                        spread("Distribute Vertically", "distribute-down", false),
                    ])
                }),
        )
        .item(
            Button::new("object-rotate", "redo-2", "Rotate")
                .letters("AY")
                .help("Turn or mirror the object. Charts stay upright.")
                .enabled(turns)
                .drop(|_, _| {
                    let one = |name, icon, c| Entry::new(name).icon(icon).does(act(c));
                    Choices::new([
                        one("Rotate Right 90°", "redo-2", C::Turn(90)),
                        one("Rotate Left 90°", "undo-2", C::Turn(-90)),
                        one("Flip Vertical", "chevrons-up", C::Flip { across: false }),
                        one("Flip Horizontal", "chevron-right", C::Flip { across: true }),
                    ])
                }),
        )
        .item(
            Button::new("object-group", "group-objects", "Group")
                .letters("AG")
                .help("Make one object of several. Select them with Ctrl held down.")
                .enabled(s.is_some_and(|s| s.count > 1 || s.group))
                .drop(|shell, _| {
                    let s = object(shell);
                    Choices::new([
                        Entry::new("Group")
                            .icon("group-objects")
                            .enabled(s.is_some_and(|s| s.count > 1))
                            .does(act(C::Group)),
                        Entry::new("Ungroup")
                            .icon("ungroup-objects")
                            .enabled(s.is_some_and(|s| s.count == 1 && s.group))
                            .does(act(C::Ungroup)),
                    ])
                }),
        )
        .item(
            Button::new("object-list", "list-checks", "Selection Pane")
                .letters("AP")
                .help("A list of all objects, to select, hide and name them.")
                .does(act(C::List)),
        )
}

fn size_group() -> Group {
    Group::new("object-size", "Size", "square-arrow-out-down-right")
        .item(
            Button::new("object-details", "settings", "Size")
                .big()
                .letters("SZ")
                .help("Give the width, height and turn as numbers.")
                .does(act(C::Details)),
        )
        .item(
            Button::new("object-alt", "accessibility", "Alt Text")
                .big()
                .letters("AT")
                .help("Say in words what is shown, for people who cannot see it.")
                .does(act(C::AltText)),
        )
}

fn paint(id: &'static str, icon: &'static str, name: &'static str, fill: bool) -> Button {
    let command = move |paint| match fill {
        true => C::Fill(paint),
        false => C::Outline(paint),
    };
    Button::new(id, icon, name).opens(pickers::colors(
        move |shell| {
            let s = object(shell);
            let now = s.map_or_else(Default::default, |s| if fill { s.fill } else { s.outline });
            let theme = s.map_or(crate::colors::OFFICE, |s| s.theme);
            Colors::new(theme, now).clear(if fill { "No fill" } else { "No outline" })
        },
        move |picked| match picked {
            Picked::Choose(paint) => Some(act(command(paint)).into()),
            Picked::Try(_) | Picked::Leave => None,
        },
    ))
}

impl Shell {
    /// The name of the tab for the selected object.
    pub(super) fn word_object_tab(&self) -> Option<&'static str> {
        Some(match object(self)?.kind {
            ObjectKind::Picture => "Picture",
            ObjectKind::Chart => "Chart",
            ObjectKind::File => "Object",
            ObjectKind::Signature => "Signature",
            ObjectKind::Shape | ObjectKind::Line | ObjectKind::TextBox => "Shape",
        })
    }

    pub(super) fn word_object_groups(&self) -> Vec<Group> {
        let Some(s) = object(self) else {
            return Vec::new();
        };
        let own = match s.kind {
            ObjectKind::Picture => vec![picture_group(s)],
            ObjectKind::Chart => vec![chart_group()],
            ObjectKind::File | ObjectKind::Signature => {
                return vec![super::word_objects_special::group(s.kind), size_group()];
            }
            _ => vec![shape_group(s), text_group(s)],
        };
        own.into_iter()
            .chain([arrange_group(Some(s)), size_group()])
            .collect()
    }
}

fn picture_group(s: WordObjectState) -> Group {
    Group::new("picture", "Picture", "image")
        .item(
            Button::new("picture-crop", "scissors", "Crop")
                .big()
                .letters("V")
                .help("Drag the handles to cut off the edges. What is cut stays in the file.")
                .on(s.cropping)
                .does(act(C::Crop)),
        )
        .item(
            Button::new("picture-replace", "refresh", "Change Picture")
                .letters("G")
                .help("Another picture in the same place, as wide as this one.")
                .does(act(C::Replace)),
        )
        .item(
            Button::new("picture-reset", "rotate-ccw", "Reset Picture")
                .letters("Q")
                .help("Uncropped, upright and in its own size again.")
                .does(act(C::Reset)),
        )
}

fn chart_group() -> Group {
    Group::new("chart", "Chart", "chart-column")
        .item(
            Button::new("chart-numbers", "table", "Edit Numbers")
                .big()
                .letters("D")
                .help("Show or hide the small sheet with the numbers of the chart.")
                .does(act(C::ChartNumbers)),
        )
        .item(
            Button::new("chart-parts", "settings", "Titles and Axes")
                .big()
                .letters("L")
                .help("Titles, legend, axes, labels and the colors of the series.")
                .does(act(C::ChartParts)),
        )
        .item(
            Button::new("chart-kind", "refresh", "Change Kind")
                .big()
                .letters("K")
                .help("Draw the same numbers as another kind of chart.")
                .does(act(C::ChartKind)),
        )
}

fn text_group(s: WordObjectState) -> Group {
    Group::new("shape-words", "Text", "type")
        .item(
            Button::new("text-look", "sparkles", "Text Look")
                .letters("TL")
                .help("Letters with a gradient, a line or a shadow, for all text of the shape.")
                .enabled(s.text)
                .opens(pickers::fancy_styles(
                    |shell| shell.word_ribbon.catalog.fancy.clone(),
                    |i| act(C::TextLook(Some(i))).into(),
                )),
        )
        .item(
            Button::new("text-bend", "rainbow", "Bend Text")
                .letters("TB")
                .help("Stretch and bend the text into an arch, a circle, a wave and more.")
                .enabled(s.text)
                .on(s.bend.is_some())
                .opens(pickers::bends(
                    |shell| object(shell).and_then(|s| s.bend),
                    |form| act(C::Bend(form)).into(),
                )),
        )
        .item(
            Button::new("text-plain", "remove-formatting", "Plain Text")
                .letters("TP")
                .help("Letters without color, line and shadow of their own.")
                .enabled(s.text)
                .does(act(C::TextLook(None))),
        )
}

fn shape_group(s: WordObjectState) -> Group {
    let line = s.kind == ObjectKind::Line;
    let mut group = Group::new("shape", "Shape", "square");
    if s.diagram {
        group = group.item(
            Button::new("diagram-list", "list-tree", "Edit Diagram")
                .big()
                .letters("ML")
                .help("The list the diagram is drawn from, its kind and its colors.")
                .does(act(C::DiagramList)),
        );
    }
    group
        .item(
            paint("shape-fill", "paint-bucket", "Fill", true)
                .letters("SF")
                .help("The color inside the shape.")
                .enabled(!line),
        )
        .item(
            paint("shape-outline", "pen-line", "Outline", false)
                .letters("SO")
                .help("The color of the line around the shape."),
        )
        .item(
            Button::new("shape-change", "refresh", "Change Shape")
                .letters("EN")
                .help("Give the shape another form; its text and colors stay.")
                .enabled(!line)
                .opens(pickers::shapes(false, |pick| {
                    act(C::ChangeShape(pick.preset)).into()
                })),
        )
        .item(
            Button::new("shape-weight", "minus", "Weight")
                .letters("SW")
                .help("How thick the outline is.")
                .drop(|shell, _| {
                    let now = object(shell).map_or(0, |s| s.weight);
                    Choices::new(
                        WEIGHTS
                            .map(|(w, name)| Entry::new(name).on(w == now).does(act(C::Weight(w)))),
                    )
                }),
        )
        .item(
            Button::new("shape-text", "type", "Edit Text")
                .letters("X")
                .help("Type in the shape. A double click does the same.")
                .enabled(!line)
                .does(act(C::EditText)),
        )
}
