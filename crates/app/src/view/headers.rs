//! What the Header & Footer tab does.

use ed_editor::rich::{DocEditor, NumberLook, NumberPlace};
use ed_model::doc::{self, Align, HeaderKind};
use ed_ui::actions::{HeaderCommand as H, HeaderPages, HeaderState, ParaAlign};
use gpui::{Context, Window};

use super::{AppShaper, DocumentView};

fn kind(footer: bool) -> HeaderKind {
    match footer {
        true => HeaderKind::Footer,
        false => HeaderKind::Header,
    }
}

pub(super) fn state(e: &DocEditor<AppShaper>) -> Option<HeaderState> {
    let look = e.header_look()?;
    Some(HeaderState {
        footer: look.kind == HeaderKind::Footer,
        pages: match look.pages {
            doc::HeaderPages::First => HeaderPages::First,
            doc::HeaderPages::Even => HeaderPages::Even,
            doc::HeaderPages::Default if look.even_and_odd => HeaderPages::Odd,
            doc::HeaderPages::Default => HeaderPages::All,
        },
        section: look.section,
        linked: look.linked,
        first_page: look.first_page,
        even_and_odd: look.even_and_odd,
        distance: look.distance,
        beside: e.headers_beside(),
    })
}

impl DocumentView {
    pub(super) fn header_command(
        &mut self,
        command: H,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.word_edit(window, cx, |e| match command {
            H::Footer(footer) => e.open_header(kind(footer)),
            H::Next(forward) => {
                e.next_header(forward);
            }
            H::Link(on) => e.link_header(on),
            H::FirstPage(on) => e.set_first_page_header(on),
            H::EvenAndOdd(on) => e.set_even_and_odd(on),
            H::Distance { footer, distance } => e.set_header_distance(kind(footer), distance),
            H::Number(place) => e.number_pages(NumberPlace {
                kind: kind(place.footer),
                align: match place.align {
                    ParaAlign::Left => Align::Left,
                    ParaAlign::Center => Align::Center,
                    ParaAlign::Right => Align::Right,
                    ParaAlign::Justify => Align::Justify,
                },
                look: NumberLook::ALL
                    .get(place.look)
                    .copied()
                    .unwrap_or(NumberLook::Plain),
            }),
            H::RemoveNumbers => e.remove_page_numbers(),
            H::BlankPage => e.blank_page(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_look_has_its_name() {
        assert_eq!(NumberLook::ALL.len(), ed_ui::actions::NUMBER_LOOKS.len());
    }
}
