//! The small card at the top right that asks whether to look for new
//! versions, offers one, and shows how far it is.

use gpui::{
    Context, Div, EventEmitter, Pixels, SharedString, Window, div, prelude::*, px, relative,
};

use crate::controls::{muted, small_button};
use crate::theme::{self, rgb};

/// What a request tells GitHub.
pub const SENT: &str = "At each start and once a day, Nexis then asks github.com for a small file \
    that names the newest version. Nothing about you or your files is sent, no name and no number. \
    GitHub sees the address of your internet connection, as every website does.";

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Offer {
    #[default]
    None,
    /// May Nexis look by itself? Only on the start page.
    Ask,
    New {
        /// Such as "build 1234, 24 December 2026".
        build: SharedString,
        news: Vec<SharedString>,
        /// Nexis can put it in place itself; else the page is opened.
        can_install: bool,
    },
    /// How much is loaded, from 0 to 1.
    Loading(f32),
    /// It waits for the user.
    Ready,
    /// It waits for this Nexis to be closed.
    Waits,
    /// It is put in place.
    Working,
    /// Why not, in one line.
    Failed(SharedString),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfferEvent {
    /// The answer to the first question.
    Look(bool),
    Update,
    OpenPage,
    Later,
    Skip,
    Stop,
    Restart,
    AtClose,
}

#[derive(Default)]
pub struct UpdateCard {
    offer: Offer,
}

impl EventEmitter<OfferEvent> for UpdateCard {}

impl UpdateCard {
    pub fn offer(&self) -> &Offer {
        &self.offer
    }

    pub fn set(&mut self, offer: Offer, cx: &mut Context<Self>) {
        if self.offer != offer {
            self.offer = offer;
            cx.notify();
        }
    }

    /// Whether there is something to show, on the start page or elsewhere.
    pub fn shows(&self, on_start_page: bool) -> bool {
        match self.offer {
            Offer::None | Offer::Waits => false,
            Offer::Ask => on_start_page,
            _ => true,
        }
    }

    /// How far it is from the top and the right of the window.
    pub(crate) fn place(&self) -> (Pixels, Pixels) {
        match self.offer {
            Offer::Ask => (px(40.), px(132.)),
            _ => (px(84.), px(16.)),
        }
    }

    fn buttons(
        buttons: impl IntoIterator<Item = (&'static str, bool, OfferEvent)>,
        cx: &mut Context<Self>,
    ) -> Div {
        let buttons = buttons.into_iter().enumerate();
        let buttons = buttons.map(|(index, (label, primary, event))| {
            small_button(("update", index), label, primary)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(event)))
        });
        div().flex().flex_wrap().gap_2().children(buttons)
    }
}

fn title(text: impl Into<SharedString>) -> Div {
    div()
        .font_weight(gpui::FontWeight::MEDIUM)
        .child(text.into())
}

impl Render for UpdateCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use OfferEvent as E;
        let card = div()
            .id("update-card")
            .occlude()
            .flex()
            .flex_col()
            .gap_2()
            .w(px(340.))
            .p_3()
            .rounded_lg()
            .shadow_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .text_color(rgb(theme::TEXT))
            .text_size(px(13.));
        match self.offer.clone() {
            Offer::None | Offer::Waits => card,
            // One line beside the settings, where all about it is said.
            Offer::Ask => card
                .w_auto()
                .p_2()
                .flex_row()
                .items_center()
                .child(title("Look for new versions by itself?"))
                .child(muted("Nothing about you is sent."))
                .child(Self::buttons(
                    [("Yes", true, E::Look(true)), ("No", false, E::Look(false))],
                    cx,
                )),
            Offer::New {
                build,
                news,
                can_install,
            } => {
                let first = match can_install {
                    true => ("Update", true, E::Update),
                    false => ("Open the download page", true, E::OpenPage),
                };
                card.child(title("There is a new version of Nexis"))
                    .children(news.into_iter().map(|line| div().child(line)))
                    .child(muted(build))
                    .child(Self::buttons(
                        [
                            first,
                            ("Later", false, E::Later),
                            ("Skip this one", false, E::Skip),
                        ],
                        cx,
                    ))
            }
            Offer::Loading(share) => card
                .child(title(format!(
                    "Loading the new version: {:.0} %",
                    share * 100.
                )))
                .child(
                    div()
                        .h(px(4.))
                        .w_full()
                        .rounded_full()
                        .bg(rgb(theme::HOVER))
                        .child(
                            div()
                                .h_full()
                                .rounded_full()
                                .w(relative(share.clamp(0., 1.)))
                                .bg(rgb(theme::FOCUS)),
                        ),
                )
                .child(Self::buttons([("Stop", false, E::Stop)], cx)),
            Offer::Ready => card
                .child(title("The new version is ready"))
                .child(muted(
                    "A restart asks about unsaved work first and opens the same files again.",
                ))
                .child(Self::buttons(
                    [
                        ("Restart now", true, E::Restart),
                        ("When I close Nexis", false, E::AtClose),
                    ],
                    cx,
                )),
            Offer::Working => card.child(title("Putting the new version in place...")),
            Offer::Failed(why) => card.child(div().child(why)).child(Self::buttons(
                [
                    ("Open the download page", false, E::OpenPage),
                    ("Close", false, E::Later),
                ],
                cx,
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_question_is_asked_on_the_start_page_only() {
        let shows = |offer: Offer, on_start_page| UpdateCard { offer }.shows(on_start_page);
        assert!(shows(Offer::Ask, true) && !shows(Offer::Ask, false));
        assert!(shows(Offer::Ready, false) && shows(Offer::Loading(0.5), true));
        assert!(!shows(Offer::None, true) && !shows(Offer::Waits, true));
    }
}
