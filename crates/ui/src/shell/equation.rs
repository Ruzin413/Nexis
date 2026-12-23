//! The button that puts in an equation, and the tab for the one the caret is
//! in: the same in documents, slides and sheets, which say what their command
//! for an equation is.

use std::ops::Range;

use ed_math::{Align, EQUATIONS, STRUCTURES, Table};
use gpui::{App, Context, MouseButton, SharedString, div, prelude::*, px};

use super::Shell;
use super::ribbon::{Act, Button, Choices, Entry, Group, tip};
use crate::actions::{EquationCommand as C, EquationState};
use crate::equations::picture;
use crate::names::Named;
use crate::theme::{self, rgb};

/// The command of a program for one of an equation.
pub(super) type Command = fn(C) -> Act;

/// Icon and key tip of each group of [`STRUCTURES`].
const BUTTONS: [(&str, &str); 10] = [
    ("fraction", "F"),
    ("superscript", "S"),
    ("radical", "R"),
    ("integral", "I"),
    ("sigma", "N"),
    ("parentheses", "B"),
    ("function", "U"),
    ("accent", "A"),
    ("limit", "L"),
    ("matrix", "M"),
];

/// Those that the ribbon shows without opening the list.
const FIRST: &str = "±∞=≠∼×÷∝<≪>≫≤≥∓≅≈≡∀∂√∪∩∅∆∇∃∈←→↔⇒αβγδεθλμπρσφω";
const SIGN: f32 = 22.;

/// The headings of the list of symbols, and the sign each begins with.
const SECTIONS: [(&str, char); 8] = [
    ("Greek letters", 'α'),
    ("Greek capitals", 'Α'),
    ("Sums and integrals", '∑'),
    ("Operators", '±'),
    ("Relations", '≤'),
    ("Arrows", '→'),
    ("Others", '∞'),
    ("Brackets", '⟨'),
];

/// The button on the Insert tab.
pub(super) fn button(command: Command, keys: &'static str) -> Button {
    Button::new("equation", "equation", "Equation")
        .big()
        .keys(keys)
        .letters("E")
        .help(
            "Type an equation: x^2, a/b, \\sqrt and \\alpha take their form while you type. \
             Selected text becomes one. The arrow shows ready ones.",
        )
        .does(command(C::New))
        .drop(move |_, cx| ready(command, keys, cx))
}

fn ready(command: Command, keys: &'static str, cx: &App) -> Choices {
    let new = Entry::new("New Equation").icon("equation").keys(keys);
    let mut all = vec![new.does(command(C::New)), Entry::line()];
    all.extend(EQUATIONS.iter().enumerate().map(|(i, e)| {
        Entry::new(e.label)
            .draw(picture(e.linear, 17., (290., 52.), cx))
            .does(command(C::Ready(i)))
    }));
    Choices::new(all)
}

fn structures(command: Command, group: usize, cx: &App) -> Choices {
    let items = STRUCTURES[group].items.iter().enumerate();
    let entries = items.map(|(i, s)| {
        Entry::new(s.label)
            .draw(picture(s.linear, 18., (72., 60.), cx))
            .does(command(C::Structure(group, i)))
    });
    Choices::new(entries).tiles(4)
}

/// The signs with their names, each once, under its heading.
fn sections() -> Vec<(&'static str, Vec<(&'static str, char)>)> {
    let mut all: Vec<(&'static str, char)> = Vec::new();
    for (name, c) in ed_math::symbols() {
        if !all.iter().any(|s| s.1 == c) {
            all.push((name, c));
        }
    }
    let begins = |c: char| all.iter().position(|s| s.1 == c).unwrap_or(all.len());
    let edges: Vec<usize> = SECTIONS.iter().map(|s| begins(s.1)).collect();
    let range = |i: usize| -> Range<usize> {
        let end = edges.get(i + 1).copied().unwrap_or(all.len());
        edges[i].min(end)..end
    };
    let of = |(i, s): (usize, &(&'static str, char))| (s.0, all[range(i)].to_vec());
    SECTIONS.iter().enumerate().map(of).collect()
}

fn symbols(command: Command) -> Choices {
    let mut entries = Vec::new();
    for (heading, signs) in sections() {
        entries.push(Entry::heading(heading));
        entries.extend(signs.into_iter().map(|(name, c)| {
            let sign = SharedString::from(c.to_string());
            let draw = move || {
                div()
                    .size(px(SIGN))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(17.))
                    .child(sign.clone())
                    .into_any_element()
            };
            Entry::new(name)
                .keys(format!("\\{name}"))
                .draw(draw)
                .does(command(C::Symbol(c)))
        }));
    }
    Choices::new(entries).tiles(14)
}

/// The signs used most, ready to be clicked one after the other.
fn strip(command: Command, width: f32, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let fit = (width / SIGN) as usize * 3;
    let signs = FIRST.chars().take(fit).enumerate().map(|(i, c)| {
        let name = ed_math::name_of(c);
        let label = name.map_or(c.to_string(), String::from);
        let keys = name.map_or(String::new(), |n| format!("\\{n}"));
        div()
            .id(("equation-sign", i))
            .named(label.clone())
            .size(px(SIGN))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded_sm()
            .text_size(px(16.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::HOVER)))
            .tooltip(tip(label, keys, ""))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .child(SharedString::from(c.to_string()))
            .on_click(cx.listener(move |shell, _, window, cx| {
                shell.act(&command(C::Symbol(c)), window, cx);
            }))
    });
    div()
        .w(px(width))
        .flex()
        .flex_wrap()
        .children(signs.collect::<Vec<_>>())
}

/// The tab while the caret is in an equation.
pub(super) fn groups(state: EquationState, command: Command) -> Vec<Group> {
    let does = |b: Button, c: C| b.does(command(c));
    let tools = Group::new("equation-tools", "Tools", "equation")
        .item(button(command, "Alt+="))
        .item(does(
            Button::new("equation-built", "fraction", "Built Up")
                .letters("P")
                .help("Shows fractions, roots and powers in their form."),
            C::Built(true),
        ))
        .item(does(
            Button::new("equation-line", "minus", "In One Line")
                .letters("O")
                .help("Shows the equation as it is typed, such as a/b and x^2."),
            C::Built(false),
        ))
        .item(does(
            Button::new("equation-words", "type", "Words")
                .letters("W")
                .on(state.words)
                .help("Upright words with spaces, in English or Devanagari, in the equation."),
            C::Words,
        ));
    let signs = Group::new("equation-symbols", "Symbols", "omega")
        .own(&[330., 220., 132.], move |_, width, _, cx| {
            strip(command, width, cx)
        })
        .item(
            Button::new("equation-more-symbols", "omega", "More Symbols")
                .big()
                .letters("Y")
                .help("All signs, each with the name that types it.")
                .drop(move |_, _| symbols(command)),
        );
    let shapes = STRUCTURES.iter().zip(BUTTONS).enumerate();
    let shapes = shapes.map(|(i, (g, (icon, letters)))| {
        Button::new(g.label, icon, g.label)
            .big()
            .letters(letters)
            .help("Puts one in at the caret. The dotted boxes are for what goes in.")
            .drop(move |_, cx| structures(command, i, cx))
    });
    let shapes = Group::new("equation-structures", "Structures", "fraction").items(shapes);
    let table = |id, icon, label, letters, change| {
        let b = Button::new(id, icon, label).letters(letters);
        does(b.enabled(state.table), C::Table(change))
    };
    let matrix = Group::new("equation-matrix", "Matrix", "matrix")
        .item(
            table(
                "matrix-row",
                "rows-insert",
                "Add Row",
                "DR",
                Table::RowBelow,
            )
            .help("A row or a line below the one with the caret."),
        )
        .item(
            table(
                "matrix-column",
                "columns-right",
                "Add Column",
                "DC",
                Table::ColumnRight,
            )
            .help("A column to the right of the caret."),
        )
        .item(
            Button::new("matrix-delete", "rows-delete", "Delete")
                .letters("DD")
                .enabled(state.table)
                .help("Takes the row or column with the caret away.")
                .drop(move |_, _| {
                    Choices::new([
                        Entry::new("Delete Row").does(command(C::Table(Table::DeleteRow))),
                        Entry::new("Delete Column").does(command(C::Table(Table::DeleteColumn))),
                    ])
                }),
        );
    let mut place = Group::new("equation-place", "Equation", "align-center");
    if state.places {
        let align = |id, icon, label, letters, to| {
            let b = Button::new(id, icon, label).letters(letters);
            let b = b
                .enabled(state.display)
                .on(state.display && state.align == to);
            does(b, C::Align(to)).help("Where the equation stands on its line.")
        };
        place = place
            .item(does(
                Button::new("equation-display", "align-center", "Own Line")
                    .big()
                    .letters("DO")
                    .on(state.display)
                    .enabled(state.alone || state.display)
                    .help("Large, on a line of its own. The line must have nothing else on it."),
                C::Display(!state.display),
            ))
            .item(align(
                "equation-left",
                "align-left",
                "Left",
                "DL",
                Align::Left,
            ))
            .item(align(
                "equation-center",
                "align-center",
                "Center",
                "DM",
                Align::Center,
            ))
            .item(align(
                "equation-right",
                "align-right",
                "Right",
                "DG",
                Align::Right,
            ));
    }
    let place = place
        .split()
        .item(does(
            Button::new("equation-latex", "copy", "Copy as LaTeX")
                .letters("DX")
                .enabled(!state.empty)
                .help("Copies the equation, or what is selected of it, as LaTeX."),
            C::CopyLatex,
        ))
        .item(does(
            Button::new("equation-delete", "trash-2", "Delete Equation")
                .letters("DE")
                .help("Takes the whole equation out."),
            C::Delete,
        ));
    vec![tools, signs, shapes, matrix, place]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sign_is_in_the_list_once_and_under_its_heading() {
        let all = sections();
        let count: usize = all.iter().map(|s| s.1.len()).sum();
        let mut signs: Vec<char> = ed_math::symbols().map(|s| s.1).collect();
        signs.sort_unstable();
        signs.dedup();
        assert_eq!(count, signs.len());
        let of = |name: &str| &all.iter().find(|s| s.0 == name).unwrap().1;
        assert_eq!(of("Greek letters").last(), Some(&("omega", 'ω')));
        assert_eq!(of("Greek capitals").len(), 24);
        assert!(of("Relations").contains(&("in", '∈')));
        assert!(of("Arrows").contains(&("Rightarrow", '⇒')));
        assert_eq!(of("Brackets")[0], ("langle", '⟨'));
    }

    #[test]
    fn there_is_a_button_for_every_group_of_structures() {
        assert_eq!(BUTTONS.len(), STRUCTURES.len());
    }
}
