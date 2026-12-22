//! Charts on slides, drawn by [`ed_chart`] in the slide's theme colours.

use ed_chart::Theme;
use ed_model::doc::{Color as ModelColor, ThemeColor};
use ed_model::slides::{Presentation, SlideId};

use crate::text::color;

pub(crate) fn theme(pres: &Presentation, slide: SlideId) -> Theme {
    let c = |c: ThemeColor| {
        let c = ModelColor::Theme {
            color: c,
            tint: None,
            shade: None,
        };
        color(pres.rgb(slide, &c))
    };
    use ThemeColor as T;
    // Charts name their colours text and background, as the slide maps them.
    Theme {
        dark1: c(T::Text1),
        light1: c(T::Background1),
        dark2: c(T::Text2),
        light2: c(T::Background2),
        accents: [
            T::Accent1,
            T::Accent2,
            T::Accent3,
            T::Accent4,
            T::Accent5,
            T::Accent6,
        ]
        .map(c),
        link: c(T::Hyperlink),
        followed_link: c(T::FollowedHyperlink),
    }
}
