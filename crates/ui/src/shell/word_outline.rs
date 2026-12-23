//! The tab for a document shown as an outline.

use super::ribbon::{Button, Choices, Entry, Group};
use crate::actions::{
    OutlineCommand as O, TextView, ViewCommand as V, WordCommand as C, WordState,
};

fn button(id: &'static str, icon: &'static str, name: &'static str, command: O) -> Button {
    Button::new(id, icon, name).does(C::View(V::Outline(command)))
}

pub(super) fn groups(s: &WordState) -> Vec<Group> {
    vec![levels(s), fold(s), close()]
}

fn levels(s: &WordState) -> Group {
    let level = s.outline_level;
    let name = match level {
        Some(l) => format!("Level {l}"),
        None => "Body Text".into(),
    };
    Group::new("outline-level", "Level", "list-tree")
        .item(
            Button::new("outline-level-list", "list-tree", name)
                .big()
                .letters("L")
                .help("How deep this heading is, or that it is no heading.")
                .drop(move |_, _| {
                    let entry = |l: Option<u8>| {
                        let name = l.map_or("Body Text".into(), |l| format!("Level {l}"));
                        Entry::new(name)
                            .on(level == l)
                            .does(C::View(V::Outline(O::Level(l))))
                    };
                    Choices::new((1..=9).map(Some).chain([None]).map(entry))
                }),
        )
        .items([
            button("outline-higher", "arrow-left", "Promote", O::Shift(false))
                .letters("P")
                .keys("Alt+Shift+Left")
                .help("One level higher. Text becomes a heading."),
            button("outline-deeper", "arrow-right", "Demote", O::Shift(true))
                .letters("D")
                .keys("Alt+Shift+Right")
                .help("One level deeper."),
        ])
        .items([
            button(
                "outline-first",
                "chevrons-up",
                "Heading 1",
                O::Level(Some(1)),
            )
            .letters("H")
            .help("Make this a heading of the highest level."),
            button("outline-text", "pilcrow", "Body Text", O::Level(None))
                .letters("B")
                .help("Make this normal text."),
        ])
        .split()
        .items([
            button("outline-up", "arrow-up", "Move Up", O::Move(false))
                .letters("U")
                .keys("Alt+Shift+Up")
                .help("Above the paragraph before. What is folded away goes along."),
            button("outline-down", "arrow-down", "Move Down", O::Move(true))
                .letters("N")
                .keys("Alt+Shift+Down")
                .help("Below the next paragraph. What is folded away goes along."),
        ])
}

fn fold(s: &WordState) -> Group {
    let folded = s.outline_folded;
    Group::new("outline-fold", "Show", "fold-groups")
        .item(
            Button::new("outline-show", "eye", "Show Level")
                .big()
                .letters("V")
                .help("Only the headings down to a level.")
                .drop(|_, _| {
                    let entry = |l: Option<u8>| {
                        let name = l.map_or("All Levels".into(), |l| format!("Level {l}"));
                        Entry::new(name).does(C::View(V::Outline(O::Show(l))))
                    };
                    Choices::new((1..=9).map(Some).chain([None]).map(entry))
                }),
        )
        .items([
            button("outline-expand", "plus", "Expand", O::Fold(false))
                .letters("E")
                .enabled(folded == Some(true))
                .help("Show what is under this heading. The plus beside it does the same."),
            button("outline-collapse", "minus", "Collapse", O::Fold(true))
                .letters("C")
                .enabled(folded == Some(false))
                .help("Fold away what is under this heading. The minus beside it does the same."),
        ])
}

fn close() -> Group {
    Group::new("outline-close", "Close", "x").item(
        Button::new("outline-end", "x", "Close Outline")
            .big()
            .letters("O")
            .help("Back to the pages.")
            .does(C::View(V::Show(TextView::Print))),
    )
}
