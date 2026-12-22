//! Charts as they were drawn, kept until the chart, its size or the colours
//! change, so that typing beside charts does not draw them again.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use ed_render::Item;
use ed_text::Shaper;

use crate::{Chart, Options, Theme};

/// Drawings kept.
const MAX_KEPT: usize = 200;

struct Drawn {
    /// Holds the part, so its address stays its own.
    _part: Arc<[u8]>,
    chart: Option<Rc<Chart>>,
    size: (f32, f32),
    theme: Theme,
    items: Rc<Vec<Item>>,
}

#[derive(Default)]
pub struct Cache {
    drawn: HashMap<usize, Vec<Drawn>>,
    count: usize,
}

impl Cache {
    pub fn clear(&mut self) {
        *self = Cache::default();
    }

    /// The chart in the chart part `part`, in a box of this size with its
    /// corner at the origin and without a background of its own; `None`
    /// when it cannot be read.
    pub fn draw<S: Shaper>(
        &mut self,
        part: &Arc<[u8]>,
        size: (f32, f32),
        theme: Theme,
        shaper: &S,
    ) -> Option<Rc<Vec<Item>>> {
        if self.count >= MAX_KEPT {
            self.clear();
        }
        let kept = self.drawn.entry(part.as_ptr() as usize).or_default();
        let same = |d: &&Drawn| (d.size, d.theme) == (size, theme);
        if let Some(d) = kept.iter().find(same) {
            return d.chart.is_some().then(|| d.items.clone());
        }
        let chart = match kept.first() {
            Some(d) => d.chart.clone(),
            None => crate::read(part).ok().map(Rc::new),
        };
        let items = chart.as_ref().map(|chart| {
            let options = Options {
                theme,
                background: false,
                ..Options::default()
            };
            crate::draw(chart, shaper, &options, size.0, size.1)
                .list
                .items
        });
        let items = Rc::new(items.unwrap_or_default());
        self.count += 1;
        kept.push(Drawn {
            _part: part.clone(),
            chart: chart.clone(),
            size,
            theme,
            items: items.clone(),
        });
        chart.map(|_| items)
    }
}
