//! The Slides group on the Home tab: new slides, their layout and sections.

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Group};
use super::slides_gallery::{PICTURE, frame, named};
use crate::actions::{
    SectionCommand, SlideCommand, SlideHomeCommand, SlideLayoutPicture, SlidePageCommand,
};
use crate::theme::{self, rgb};
use gpui::{AnyElement, div, prelude::*, px};

const TITLE: u32 = 0xE8B9A8;
const CONTENT: u32 = 0xD5D9DE;

/// The places of a layout on a small slide.
fn picture(l: &SlideLayoutPicture) -> AnyElement {
    let (w, h) = PICTURE;
    let place = |([x, y, pw, ph], title): &([f32; 4], bool)| {
        div()
            .absolute()
            .left(px(x * w))
            .top(px(y * h))
            .w(px((pw * w - 1.).max(1.)))
            .h(px((ph * h - 1.).max(1.)))
            .bg(rgb(if *title { TITLE } else { CONTENT }))
    };
    frame()
        .bg(rgb(theme::SURFACE))
        .children(l.places.iter().map(place))
        .into_any_element()
}

fn layouts(shell: &Shell, chosen: bool, command: fn(usize) -> SlideCommand) -> Choices {
    let state = &shell.slide_ribbon.state.pages;
    let entry = |(i, l): (usize, &SlideLayoutPicture)| {
        let shown = l.clone();
        let e = Entry::new(l.name.clone())
            .draw(move || named(picture(&shown), shown.name.clone()))
            .does(command(i));
        match chosen {
            true => e.on(state.layout == Some(i)),
            false => e,
        }
    };
    Choices::new(state.layouts.iter().enumerate().map(entry)).tiles(4)
}

fn sections(shell: &Shell) -> Choices {
    use SectionCommand as S;
    let state = &shell.slide_ribbon.state.pages;
    let entry = |name: &'static str, command: S, enabled: bool| {
        let command = SlideCommand::Page(SlidePageCommand::Section(command));
        Entry::new(name).enabled(enabled).does(command)
    };
    let here = state.section.is_some();
    let any = state.sections > 0;
    Choices::new([
        entry("Add Section", S::Add, state.can_add)
            .help("Starts with the slide you see and ends before the next section."),
        entry("Rename Section", S::Rename, here),
        entry("Move Section Up", S::Move { up: true }, {
            state.section.is_some_and(|s| s > 0)
        }),
        entry("Move Section Down", S::Move { up: false }, {
            state.section.is_some_and(|s| s + 1 < state.sections)
        }),
        Entry::line(),
        entry("Remove Section", S::Remove, here).help("Its slides stay."),
        entry("Remove Section & Slides", S::DeleteWithSlides, here),
        entry("Remove All Sections", S::RemoveAll, any).help("All slides stay."),
        Entry::line(),
        entry("Collapse All", S::FoldAll(true), any),
        entry("Expand All", S::FoldAll(false), any),
    ])
}

impl Shell {
    pub(super) fn slide_page_group(&self) -> Group {
        use SlideCommand as C;
        let state = &self.slide_ribbon.state;
        let there = state.pages.layout.is_some();
        Group::new("slides", "Slides", "presentation")
            .item(
                Button::new("new-slide", "layout-template", "New Slide")
                    .big()
                    .letters("I")
                    .help("A slide after this one, with the layout you choose.")
                    .drop(|shell, _| layouts(shell, false, C::NewSlide)),
            )
            .item(
                Button::new("reuse-slides", "folder-open", "Reuse Slides")
                    .letters("WU")
                    .help("Take slides from another presentation.")
                    .enabled(there)
                    .does(C::Home(SlideHomeCommand::Reuse)),
            )
            .item(
                Button::new("slide-layout", "panel-top", "Layout")
                    .letters("L")
                    .help("Give the slide another arrangement; what is on it moves along.")
                    .enabled(there)
                    .drop(|shell, _| {
                        layouts(shell, true, |i| C::Page(SlidePageCommand::Layout(i)))
                    }),
            )
            .item(
                Button::new("slide-reset", "rotate-ccw", "Reset")
                    .letters("Q")
                    .help("Put titles and text back in the places and the look of the layout.")
                    .enabled(there)
                    .does(C::Page(SlidePageCommand::Reset)),
            )
            .item(
                Button::new("slide-section", "list-tree", "Section")
                    .letters("T1")
                    .help("Divide a long presentation into parts with names.")
                    .enabled(there)
                    .drop(|shell, _| sections(shell)),
            )
            .item(
                Button::new("duplicate-slide", "copy-plus", "Duplicate")
                    .letters("DU")
                    .keys("Ctrl+D")
                    .help("The same slide once more.")
                    .enabled(there)
                    .does(C::Duplicate),
            )
            .item(
                Button::new("delete-slide", "trash-2", "Delete")
                    .letters("DE")
                    .help("Take this slide away.")
                    .enabled(there)
                    .does(C::Delete),
            )
            .item(
                Button::new("hide-slide", "eye-off", "Hide")
                    .letters("HI")
                    .help("Leave this slide out of the slide show.")
                    .enabled(there)
                    .on(state.hidden)
                    .does(C::Hide),
            )
    }
}
