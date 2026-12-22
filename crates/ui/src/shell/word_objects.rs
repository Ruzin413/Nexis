//! The tabs that come with a selected picture, shape, text box or chart.

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Group};
use crate::actions::{
    ObjectAlign as A, ObjectKind, ObjectOrder as O, ObjectWrap, WordCommand,
    WordObjectCommand as C, WordObjectState,
};

fn act(command: C) -> WordCommand {
    WordCommand::Object(command)
}

/// Width of the outline: eighths of a point, and its name.
const WEIGHTS: [(u16, &str); 9] = [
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
                .help("Align the object with the margins of the page.")
                .enabled(some)
                .drop(|shell, _| {
                    let floats = object(shell).is_some_and(|s| s.wrap.is_some());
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
                    ])
                }),
        )
        .item(
            Button::new("object-rotate", "redo-2", "Rotate")
                .letters("AY")
                .help("Turn or mirror the object.")
                .enabled(some)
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
}

/// The standard colours.
const STANDARD: [u32; 8] = [
    0xC00000, 0xFF0000, 0xFFC000, 0xFFFF00, 0x92D050, 0x00B050, 0x0070C0, 0x7030A0,
];

fn paint(id: &'static str, icon: &'static str, name: &'static str, fill: bool) -> Button {
    let command = move |color| match fill {
        true => C::Fill(color),
        false => C::Outline(color),
    };
    Button::new(id, icon, name).drop(move |shell, _| {
        let s = object(shell);
        let now = s.and_then(|s| if fill { s.fill } else { s.outline });
        let theme = s.map_or([0; 12], |s| s.theme);
        let color = |c: u32| {
            Entry::new(format!("#{c:06X}"))
                .swatch(Some(c))
                .on(now == Some(c))
                .does(act(command(Some(c))))
        };
        let none = Entry::new(if fill { "No fill" } else { "No outline" })
            .swatch(None)
            .on(now.is_none())
            .does(act(command(None)));
        Choices::new(
            [none, Entry::heading("Theme")]
                .into_iter()
                .chain(theme[..10].iter().map(|c| color(*c)))
                .chain([Entry::heading("Standard")])
                .chain(STANDARD.map(color)),
        )
    })
}

impl Shell {
    /// The name of the tab for the selected object.
    pub(super) fn word_object_tab(&self) -> Option<&'static str> {
        Some(match object(self)?.kind {
            ObjectKind::Picture => "Picture",
            ObjectKind::Chart => "Chart",
            ObjectKind::Shape | ObjectKind::Line | ObjectKind::TextBox => "Shape",
        })
    }

    pub(super) fn word_object_groups(&self) -> Vec<Group> {
        let Some(s) = object(self) else {
            return Vec::new();
        };
        let own = match s.kind {
            ObjectKind::Picture => vec![picture_group(s)],
            ObjectKind::Chart => Vec::new(),
            _ => vec![shape_group(s)],
        };
        own.into_iter().chain([arrange_group(Some(s))]).collect()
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

fn shape_group(s: WordObjectState) -> Group {
    let line = s.kind == ObjectKind::Line;
    Group::new("shape", "Shape", "square")
        .item(
            paint("shape-fill", "paint-bucket", "Fill", true)
                .letters("SF")
                .help("The colour inside the shape.")
                .enabled(!line),
        )
        .item(
            paint("shape-outline", "pen-line", "Outline", false)
                .letters("SO")
                .help("The colour of the line around the shape."),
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
