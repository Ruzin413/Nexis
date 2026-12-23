//! Equations in a document: what the button, the tab and the key do, and the
//! pictures of the galleries.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use ed_editor::rich::math::{EQUATIONS, STRUCTURES, from_linear};
use ed_editor::rich::{DocEditor, EquationArt, EquationPainter};
use ed_ui::actions::{EquationCommand, EquationState};
use ed_ui::{WordCommand, equations};
use gpui::{App, ClipboardItem, Context, KeyBinding, Window, actions, prelude::*};

use super::{AppShaper, CONTEXT, DocumentView};

actions!(document, [NewEquation]);

pub(super) fn key_bindings() -> [KeyBinding; 1] {
    [KeyBinding::new("alt-=", NewEquation, Some(CONTEXT))]
}

pub(super) fn on_keys(div: gpui::Div, cx: &mut Context<DocumentView>) -> gpui::Div {
    div.on_action(cx.listener(|v, _: &NewEquation, w, cx| {
        v.word_command(WordCommand::Equation(EquationCommand::New), w, cx);
    }))
}

fn edit(e: &mut DocEditor<AppShaper>, command: EquationCommand) {
    use EquationCommand as C;
    match command {
        C::New => e.insert_equation(None),
        C::Ready(i) => EQUATIONS
            .get(i)
            .is_some_and(|r| e.insert_equation(Some(r.row()))),
        C::Structure(group, i) => STRUCTURES
            .get(group)
            .and_then(|g| g.items.get(i))
            .is_some_and(|r| e.insert_in_equation(r.row())),
        C::Symbol(c) => e.type_in_equation(c),
        C::Table(change) => e.change_equation_table(change),
        C::Display(own_line) => e.set_equation_display(own_line),
        C::Align(to) => e.set_equation_align(to),
        C::Built(built) => e.build_equation(built),
        C::Words => e.toggle_equation_words(),
        C::Delete => e.delete_equation(),
        // Changes nothing in the text.
        C::CopyLatex => false,
    };
}

pub(super) fn state(e: &DocEditor<AppShaper>) -> Option<EquationState> {
    let s = e.equation_state()?;
    Some(EquationState {
        empty: s.empty,
        display: s.display,
        alone: s.alone,
        places: true,
        align: s.align,
        table: s.table,
        words: s.words,
    })
}

impl DocumentView {
    pub(super) fn equation_command(
        &mut self,
        command: EquationCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if command == EquationCommand::CopyLatex {
            if let Some(text) = self.word().and_then(|e| e.equation_text(true)) {
                ed_ui::clipboard::write(cx, ClipboardItem::new_string(text));
            }
            return;
        }
        self.word_edit(window, cx, |e| edit(e, command));
    }
}

fn picture(art: EquationArt) -> equations::Picture {
    let part = |(path, line, empty)| equations::Part { path, line, empty };
    equations::Picture {
        parts: art.parts.into_iter().map(part).collect(),
        width: art.width,
        height: art.height,
    }
}

type Drawn = HashMap<(String, u32), Option<Rc<equations::Picture>>>;

/// Lets the galleries show their equations. The fonts are read when the first
/// is asked for.
pub(crate) fn start(cx: &mut App) {
    let shaper: RefCell<Option<(AppShaper, Option<EquationPainter>)>> = RefCell::default();
    let done: RefCell<Drawn> = RefCell::default();
    let draw = move |linear: &str, size: f32, room| {
        let key = (linear.to_string(), size.to_bits());
        if let Some(done) = done.borrow().get(&key) {
            return done.clone();
        }
        let mut shaper = shaper.borrow_mut();
        let (shaper, painter) = shaper.get_or_insert_with(|| {
            let shaper = crate::shaper();
            let painter = EquationPainter::new(&shaper);
            (shaper, painter)
        });
        let painter = painter.as_ref();
        let new =
            painter.map(|p| Rc::new(picture(p.draw(&*shaper, &from_linear(linear), size, room))));
        done.borrow_mut().insert(key, new.clone());
        new
    };
    equations::set_art(draw, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ribbon names equations and structures by their place.
    #[test]
    fn every_entry_of_the_galleries_does_something() {
        let shaper = || AppShaper(Box::new(ed_text::TextShaper::bundled().unwrap()));
        for (i, ready) in EQUATIONS.iter().enumerate() {
            let mut e = DocEditor::new(shaper(), Default::default());
            edit(&mut e, EquationCommand::Ready(i));
            let s = state(&e).unwrap();
            assert!(!s.empty && s.display, "{}", ready.label);
            assert!(!e.equation_text(true).unwrap().is_empty());
        }
        for (g, group) in STRUCTURES.iter().enumerate() {
            for (i, ready) in group.items.iter().enumerate() {
                let mut e = DocEditor::new(shaper(), Default::default());
                edit(&mut e, EquationCommand::New);
                assert!(state(&e).unwrap().empty);
                edit(&mut e, EquationCommand::Structure(g, i));
                assert!(!state(&e).unwrap().empty, "{}", ready.label);
                e.undo();
                assert!(state(&e).is_none_or(|s| s.empty), "{}", ready.label);
            }
        }
    }
}
