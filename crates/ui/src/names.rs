//! Names of the things that can be pressed: for screen readers, and for
//! `tools/window.py`, which presses them by name. With `NEXIS_NAMES` set to a
//! file, every frame writes there what is seen and where.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::LazyLock;

use gpui::{
    AnyElement, Bounds, Canvas, ElementId, IntoElement, ParentElement, Pixels, Role, SharedString,
    StatefulInteractiveElement, Styled, canvas,
};

static FILE: LazyLock<Option<PathBuf>> =
    LazyLock::new(|| std::env::var_os("NEXIS_NAMES").map(PathBuf::from));

#[derive(Default)]
struct Seen {
    now: String,
    written: String,
}

thread_local! {
    static SEEN: RefCell<Seen> = RefCell::default();
}

pub trait Named: StatefulInteractiveElement + ParentElement {
    /// A button called `name`.
    fn named(self, name: impl Into<SharedString>) -> Self {
        self.named_as(Role::Button, name)
    }

    /// A picture without words, called as its id says: `close-pane`.
    fn named_by(self, id: &ElementId) -> Self {
        let id = id.to_string();
        let words = id.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-');
        self.named(words.replace('-', " "))
    }

    fn named_as(self, role: Role, name: impl Into<SharedString>) -> Self {
        let name = name.into();
        let place = note(role, name.clone());
        self.role(role).aria_label(name).children(place)
    }
}

impl<E: StatefulInteractiveElement + ParentElement> Named for E {}

/// Notes the place of the element it is put in, if somebody wants to know.
pub fn note(role: Role, name: SharedString) -> Option<AnyElement> {
    FILE.as_ref()?;
    let place = canvas(
        move |bounds, window, _| {
            let seen = bounds.intersect(&window.content_mask().bounds);
            if seen.size.width > Pixels::ZERO && seen.size.height > Pixels::ZERO {
                let line = line(role, &name, seen, window.scale_factor());
                SEEN.with_borrow_mut(|s| s.now.push_str(&line));
            }
        },
        |_, _, _, _| {},
    );
    let place = place.absolute().top_0().left_0().size_full();
    Some(place.into_any_element())
}

/// Kind, x, y, width and height in pixels of the screen, and the name.
fn line(role: Role, name: &str, at: Bounds<Pixels>, scale: f32) -> String {
    let side = |p: Pixels| (f32::from(p) * scale).round() as i32;
    format!(
        "{role:?}\t{}\t{}\t{}\t{}\t{}\n",
        side(at.origin.x),
        side(at.origin.y),
        side(at.size.width),
        side(at.size.height),
        name.replace(['\n', '\t'], " ")
    )
}

/// The first child of a window's root: begins the list of a frame, and writes
/// it once everything has its place.
pub(crate) fn frame() -> Option<Canvas<()>> {
    let file = FILE.as_ref()?;
    let frame = canvas(
        |_, _, _| SEEN.with_borrow_mut(|s| s.now.clear()),
        move |_, _, _, _| {
            SEEN.with_borrow_mut(|s| {
                if s.now != s.written {
                    // A reader never sees half of it.
                    let new = file.with_extension("new");
                    let done =
                        std::fs::write(&new, &s.now).and_then(|()| std::fs::rename(&new, file));
                    if done.is_ok() {
                        s.written.clone_from(&s.now);
                    }
                }
            });
        },
    );
    Some(frame.absolute().size_0())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    #[test]
    fn a_line_has_the_place_in_pixels_of_the_screen() {
        let at = Bounds::new(point(px(10.), px(20.5)), size(px(30.), px(8.)));
        let told = line(Role::Button, "Save\tas", at, 2.0);
        assert_eq!(told, "Button\t20\t41\t60\t16\tSave as\n");
    }
}
