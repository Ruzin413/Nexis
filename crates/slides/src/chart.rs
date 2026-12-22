//! Charts on slides, drawn by `ed_chart` in the slide's theme colours. What
//! was drawn is kept until the chart, its size or the colours change, so
//! typing on a slide with charts does not draw them again.

use std::collections::HashMap;
use std::rc::Rc;

use ed_chart::{Chart, Options, Theme};
use ed_model::doc::{Color as ModelColor, ThemeColor};
use ed_model::slides::{ChartPart, Presentation, SlideId};
use ed_render::Item;
use ed_text::Shaper;

use crate::text::color;

/// Drawings kept.
const MAX_KEPT: usize = 200;

struct Drawn {
    /// Holds the part, so its address stays its own.
    part: ChartPart,
    chart: Option<Rc<Chart>>,
    width: f32,
    height: f32,
    theme: Theme,
    items: Rc<Vec<Item>>,
}

#[derive(Default)]
pub(crate) struct Charts {
    drawn: HashMap<usize, Vec<Drawn>>,
    count: usize,
}

fn theme(pres: &Presentation, slide: SlideId) -> Theme {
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

impl Charts {
    pub fn clear(&mut self) {
        *self = Charts::default();
    }

    /// The chart in a box of this size with its corner at the origin, or
    /// `None` when it cannot be read.
    pub fn draw<S: Shaper>(
        &mut self,
        pres: &Presentation,
        slide: SlideId,
        part: &ChartPart,
        (width, height): (f32, f32),
        shaper: &S,
    ) -> Option<Rc<Vec<Item>>> {
        let theme = theme(pres, slide);
        if self.count >= MAX_KEPT {
            self.clear();
        }
        let kept = self.drawn.entry(part.0.as_ptr() as usize).or_default();
        let same = |d: &&Drawn| (d.width, d.height, d.theme) == (width, height, theme);
        if let Some(d) = kept.iter().find(same) {
            return d.chart.is_some().then(|| d.items.clone());
        }
        let chart = match kept.first() {
            Some(d) => d.chart.clone(),
            None => ed_chart::read(&part.0).ok().map(Rc::new),
        };
        let items = chart.as_ref().map(|chart| {
            let options = Options {
                theme,
                background: false,
                ..Options::default()
            };
            ed_chart::draw(chart, shaper, &options, width, height)
                .list
                .items
        });
        let items = Rc::new(items.unwrap_or_default());
        self.count += 1;
        kept.push(Drawn {
            part: part.clone(),
            chart: chart.clone(),
            width,
            height,
            theme,
            items: items.clone(),
        });
        debug_assert!(kept.iter().all(|d| d.part == *part));
        chart.map(|_| items)
    }
}
