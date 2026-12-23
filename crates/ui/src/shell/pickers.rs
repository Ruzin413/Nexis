//! The pickers as what opens below a button of the ribbon:
//!
//! ```ignore
//! Button::new("font-color", "font-color", "Font Color")
//!     .does(FormatCommand::Color(Some(last)))
//!     .opens(pickers::colors(
//!         |shell| Colors::new(theme, now).clear("Automatic"),
//!         |picked| match picked {
//!             Picked::Try(paint) => Some(WordCommand::TryColor(paint).into()),
//!             Picked::Leave => Some(WordCommand::EndTry.into()),
//!             Picked::Choose(paint) => Some(WordCommand::Color(paint).into()),
//!         },
//!     ))
//! ```
//!
//! Without a live preview answer `None` to `Try` and `Leave`. As with lists,
//! `Leave` comes before `Choose` when something was shown.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{Context, EventEmitter, ManagedView, SharedString, Window, prelude::*};

use super::Shell;
use super::ribbon::{Act, DropView, Opens};
use crate::actions::FancyPicture;
use crate::color_picker::{self, ColorPicker, Colors};
use crate::diagram_picker::{self, DiagramPicker};
use crate::fancy_picker::{self, FancyPicker, Tile};
use crate::fonts::{self, FontPicker};
use crate::shape_picker::{IconPick, IconPicker, Pick, ShapePicker};
use crate::symbols::{self, SymbolPicker};

/// What a picker says, whichever it is.
enum Said<T> {
    Try(T),
    Leave,
    Choose(T),
}

fn opens<V, E, T>(
    make: impl Fn(&Shell, &mut Window, &mut Context<V>) -> V + 'static,
    read: impl Fn(&E) -> Said<T> + Copy + 'static,
    act: impl Fn(Said<T>) -> Option<Act> + 'static,
) -> Opens
where
    V: ManagedView + EventEmitter<E>,
    E: 'static,
    T: 'static,
{
    let act = Rc::new(act);
    Opens::View(Rc::new(move |shell, window, cx| {
        let view = cx.new(|cx| make(shell, window, cx));
        let tried = Rc::new(Cell::new(false));
        let does = act.clone();
        let shown = tried.clone();
        let watch = cx.subscribe_in(&view, window, move |shell, _, event: &E, window, cx| {
            let said = read(event);
            let chosen = matches!(said, Said::Choose(_));
            match said {
                Said::Try(_) => shown.set(true),
                Said::Leave if !shown.replace(false) => return,
                _ => {}
            }
            match does(said) {
                Some(act) if chosen => shell.choose(&act, window, cx),
                Some(act) => shell.act(&act, window, cx),
                None => {}
            }
        });
        let leave = act.clone();
        DropView::new(view, window, cx)
            .keep(watch)
            .on_close(move |shell, window, cx| {
                if tried.replace(false)
                    && let Some(act) = leave(Said::Leave)
                {
                    shell.act(&act, window, cx);
                }
            })
    }))
}

/// See the top of this file.
pub fn colors(
    from: impl Fn(&Shell) -> Colors + 'static,
    act: impl Fn(color_picker::Picked) -> Option<Act> + 'static,
) -> Opens {
    use color_picker::Picked;
    opens(
        move |shell, window, cx| ColorPicker::new(from(shell), window, cx),
        |picked: &Picked| match *picked {
            Picked::Try(paint) => Said::Try(paint),
            Picked::Leave => Said::Leave,
            Picked::Choose(paint) => Said::Choose(paint),
        },
        move |said| {
            act(match said {
                Said::Try(paint) => Picked::Try(paint),
                Said::Leave => Picked::Leave,
                Said::Choose(paint) => Picked::Choose(paint),
            })
        },
    )
}

/// The fonts: `from` gives the name of the one used now, and the two of the
/// document's theme, for headings and for text.
pub fn fonts(
    from: impl Fn(&Shell) -> (SharedString, Option<[SharedString; 2]>) + 'static,
    act: impl Fn(fonts::Picked) -> Option<Act> + 'static,
) -> Opens {
    use fonts::Picked;
    opens(
        move |shell, window, cx| {
            let (now, theme) = from(shell);
            FontPicker::new(now, theme, window, cx)
        },
        |picked: &Picked| match picked.clone() {
            Picked::Try(name) => Said::Try(name),
            Picked::Leave => Said::Leave,
            Picked::Choose(name) => Said::Choose(name),
        },
        move |said| {
            act(match said {
                Said::Try(name) => Picked::Try(name),
                Said::Leave => Picked::Leave,
                Said::Choose(name) => Picked::Choose(name),
            })
        },
    )
}

/// Shows the text or the cells in the font the mouse is on, or as they were.
pub fn try_font(picked: &fonts::Picked) -> Act {
    let name = match picked {
        fonts::Picked::Try(name) => Some(name.to_string()),
        _ => None,
    };
    Act::Event(super::ShellEvent::TryFont(name))
}

/// The symbols. The list stays open, for several one after the other.
pub fn symbols(act: impl Fn(SharedString) -> Act + 'static) -> Opens {
    let act = Rc::new(act);
    Opens::View(Rc::new(move |_, window, cx| {
        let view = cx.new(|cx| SymbolPicker::new(window, cx));
        let act = act.clone();
        let watch = cx.subscribe_in(
            &view,
            window,
            move |shell, _, chosen: &symbols::Chosen, window, cx| {
                shell.act(&act(chosen.0.clone()), window, cx);
            },
        );
        DropView::new(view, window, cx).keep(watch)
    }))
}

/// The shapes, with the lines or without them.
pub fn shapes(lines: bool, act: impl Fn(Pick) -> Act + 'static) -> Opens {
    opens(
        move |_, window, cx| ShapePicker::new(lines, window, cx),
        |picked: &Pick| Said::Choose(*picked),
        move |said| match said {
            Said::Choose(pick) => Some(act(pick)),
            _ => None,
        },
    )
}

/// The icons, by their names in [`ed_shapes::icon`].
pub fn icons(act: impl Fn(&'static str) -> Act + 'static) -> Opens {
    opens(
        |_, window, cx| IconPicker::new(window, cx),
        |picked: &IconPick| Said::Choose(picked.0),
        move |said| match said {
            Said::Choose(name) => Some(act(name)),
            _ => None,
        },
    )
}

/// The diagrams.
pub fn diagrams(act: impl Fn(ed_shapes::Diagram) -> Act + 'static) -> Opens {
    opens(
        |_, _, cx| DiagramPicker::new(cx),
        |picked: &diagram_picker::Chosen| Said::Choose(picked.0),
        move |said| match said {
            Said::Choose(kind) => Some(act(kind)),
            _ => None,
        },
    )
}

/// The looks of Fancy Text, by their index in the list.
pub fn fancy_styles(
    styles: impl Fn(&Shell) -> Rc<Vec<FancyPicture>> + 'static,
    act: impl Fn(usize) -> Act + 'static,
) -> Opens {
    opens(
        move |shell, _, cx| {
            let tiles = styles(shell).iter().map(Tile::style).collect();
            FancyPicker::new(tiles, None, None, cx)
        },
        |picked: &fancy_picker::Chosen| Said::Choose(picked.0),
        move |said| match said {
            Said::Choose(Some(i)) => Some(act(i)),
            _ => None,
        },
    )
}

/// The forms text can be bent into, by their names in the file, and the one
/// it has now; `None` for straight text.
pub fn bends(
    now: impl Fn(&Shell) -> Option<&'static str> + 'static,
    act: impl Fn(Option<&'static str>) -> Act + 'static,
) -> Opens {
    let names: Vec<&'static str> = fancy_picker::form_names();
    opens(
        move |shell, _, cx| {
            let form = now(shell);
            let all = fancy_picker::forms();
            let now = all.iter().position(|(n, _)| Some(*n) == form);
            let tiles = all.into_iter().map(|t| t.1).collect();
            FancyPicker::new(tiles, Some("Straight"), now, cx)
        },
        |picked: &fancy_picker::Chosen| Said::Choose(picked.0),
        move |said| match said {
            Said::Choose(i) => Some(act(i.and_then(|i| names.get(i).copied()))),
            _ => None,
        },
    )
}
