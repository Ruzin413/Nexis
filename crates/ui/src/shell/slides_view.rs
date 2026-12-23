//! The presentation's View tab.

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Group};
use crate::actions::{SlideCommand, SlideTones, SlideViewCommand as V};

const ZOOMS: [u16; 7] = [33, 50, 66, 100, 150, 200, 400];

impl Shell {
    pub(super) fn slide_view_groups(&self) -> Vec<Group> {
        use SlideCommand as C;
        let s = &self.slide_ribbon.state;
        let master = s.view.master.is_some();
        let mut views = Group::new("views", "Views", "layout-template").items([
            Button::new("view-sorter", "layout-template", "Slide Sorter")
                .big()
                .letters("I")
                .help("See all slides small, to put them in order.")
                .on(s.sorter)
                .does(C::ToggleSorter),
            Button::new("view-notes", "file-text", "Notes")
                .letters("PN")
                .help("Write what you want to say below the slide.")
                .on(s.notes)
                .does(C::ToggleNotes),
            Button::new("view-notes-page", "book-more", "Notes Page")
                .letters("NP")
                .help("The slide on a page as it is printed, with room for long notes below it.")
                .on(s.view.notes_page)
                .enabled(!master)
                .does(C::View(V::NotesPage)),
            Button::new("view-outline", "list-tree", "Outline")
                .letters("O")
                .help("All titles and text as one list. Type there, and Tab makes a title a point of the slide before.")
                .on(s.view.outline)
                .enabled(!master)
                .does(C::View(V::Outline)),
            Button::new("view-reading", "book-text", "Reading View")
                .letters("D")
                .help("The slide show in a window, from this slide on.")
                .does(C::View(V::Reading)),
        ]);
        if s.view.outline {
            views = views.item(
                Button::new("view-titles", "fold-groups", "Titles Only")
                    .keys("Alt+Shift+1")
                    .letters("T")
                    .help("Hide the text below the titles in the outline.")
                    .on(s.view.titles_only)
                    .does(C::View(V::OutlineTitles)),
            );
        }
        let masters = Group::new("masters", "Master Views", "panel-top")
            .item(super::slides_view_master::open(master));
        let show = Group::new("show", "Show", "borders").items([
            Button::new("view-ruler", "ruler", "Ruler")
                .keys("Alt+Shift+F9")
                .letters("R")
                .help("Rulers above and beside the slide. Drag out of them to draw a guide.")
                .on(s.view.ruler)
                .does(C::View(V::Ruler)),
            Button::new("view-grid", "borders", "Grid")
                .letters("G")
                .help("Lines to place shapes by; they are not in the slide show.")
                .on(s.grid)
                .does(C::ToggleGrid),
            Button::new("view-guides", "align-middle", "Guides")
                .letters("A")
                .help("Two lines you can drag; shapes snap to them.")
                .on(s.guides)
                .does(C::ToggleGuides),
        ]);
        let (fitted, percent) = (s.view.fit, s.view.zoom);
        let zoom = Group::new("zoom", "Zoom", "search").items([
            Button::new("view-zoom", "search", "Zoom")
                .big()
                .letters("Q")
                .help(
                    "Show the slide larger or smaller. Ctrl and the wheel of the mouse do it too.",
                )
                .drop(move |_, _| {
                    let fit = Entry::new("Fit").on(fitted).does(C::View(V::Zoom(None)));
                    let sizes = ZOOMS.map(|z| {
                        Entry::new(format!("{z}%"))
                            .on(!fitted && percent == z)
                            .does(C::View(V::Zoom(Some(z))))
                    });
                    Choices::new(std::iter::once(fit).chain(sizes))
                }),
            Button::new("view-fit", "zoom-selection", "Fit to Window")
                .big()
                .keys("Ctrl+Alt+O")
                .letters("F")
                .help("Show the whole slide, as large as the window allows.")
                .on(fitted)
                .does(C::View(V::Zoom(None))),
        ]);
        let tone = |id, icon, name, letters, to, help| {
            Button::new(id, icon, name)
                .letters(letters)
                .help(help)
                .on(s.view.tones == to)
                .does(C::View(V::Tones(to)))
        };
        let tones = Group::new("tones", "Color/Grayscale", "droplet").items([
            tone(
                "view-color",
                "droplet",
                "Color",
                "C",
                SlideTones::Color,
                "The slides as they are.",
            ),
            tone(
                "view-gray",
                "circle",
                "Grayscale",
                "Y",
                SlideTones::Gray,
                "How the slides look in shades of gray. Only this view changes, not the slides.",
            ),
            tone(
                "view-pure",
                "square",
                "Black and White",
                "U",
                SlideTones::Pure,
                "Black lines and letters on white. Only this view changes, not the slides.",
            ),
        ]);
        vec![views, masters, show, zoom, tones]
    }
}
