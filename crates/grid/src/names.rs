//! Names of what can be pressed: for screen readers, and for the program
//! around this view, which may want to know where it is.

use std::sync::OnceLock;

use gpui::{AnyElement, ParentElement, Role, SharedString, StatefulInteractiveElement};

/// Makes what notes the place of an element with this name.
pub type Note = fn(Role, SharedString) -> Option<AnyElement>;

static NOTE: OnceLock<Note> = OnceLock::new();

/// To be told of every named element that is drawn.
pub fn note_names(note: Note) {
    // The first one stays.
    let _ = NOTE.set(note);
}

pub(crate) trait Named: StatefulInteractiveElement + ParentElement {
    fn named_as(self, role: Role, name: impl Into<SharedString>) -> Self {
        let name = name.into();
        let note = NOTE.get().and_then(|note| note(role, name.clone()));
        self.role(role).aria_label(name).children(note)
    }
}

impl<E: StatefulInteractiveElement + ParentElement> Named for E {}
