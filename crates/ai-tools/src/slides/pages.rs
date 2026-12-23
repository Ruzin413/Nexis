//! Where a design goes: one slide, a layout, or the master that every slide
//! follows.

use ed_model::doc::{Color, Emu};
use ed_model::slide_ops::{LayoutPage, MasterPages, SlideOp};
use ed_model::slides::{
    Background, ColorMap, FillDetail, Layout, LayoutId, Master, MasterId, Presentation, Shape,
    ShapeId, ShapeKind, SlideId, Transform, resolve_rgb,
};
use serde_json::{Value, json};

use super::{LayoutArg, SlideTools, find_layout, place_name};
use crate::args::plain;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Page {
    /// With its number.
    Slide(SlideId, usize),
    Layout(LayoutId),
    Master(MasterId),
}

/// A layout or master while it is changed.
pub(super) enum Draft {
    Layout {
        id: LayoutId,
        page: Box<LayoutPage>,
        is_new: bool,
    },
    Master(MasterId, Box<Master>),
}

/// A decoration drawn on a page: no text, and no place of the layout.
/// Shapes that hold content may stand on it.
pub(super) fn is_scenery(shape: &Shape) -> bool {
    if shape.placeholder.is_some() {
        return false;
    }
    match (&shape.kind, &shape.group) {
        (_, Some(group)) => group.shapes.iter().all(is_scenery),
        (ShapeKind::Auto(a), None) => a.text.is_none() && !a.connector,
        _ => false,
    }
}

/// How many EMU one unit of a drawing has: a slide is 1000 units wide.
pub(super) fn unit(pres: &Presentation) -> f64 {
    pres.size.width as f64 / 1000.0
}

/// A place as the model reads and writes it: left, top, width and height.
pub(super) fn box_json(pres: &Presentation, t: &Transform) -> Value {
    let unit = unit(pres);
    let whole = |v: Emu| (v as f64 / unit).round() as i64;
    json!([whole(t.x), whole(t.y), whole(t.width), whole(t.height)])
}

/// Reads such a place.
pub(super) fn read_box(pres: &Presentation, given: &[f64]) -> Result<Transform, String> {
    let unit = unit(pres);
    let high = (pres.size.height as f64 / unit).round();
    let [x, y, w, h] = given else {
        return Err(format!(
            "box is [left, top, width, height] on a slide 1000 wide and {high} high."
        ));
    };
    let fits = given.iter().all(|v| v.is_finite())
        && *w >= 5.0
        && *h >= 5.0
        && *x >= -1.0
        && *y >= -1.0
        && x + w <= 1001.0
        && y + h <= high + 1.0;
    if !fits {
        return Err(format!(
            "The box {given:?} is not on the slide. It is [left, top, width, height] on a slide 1000 wide and {high} high."
        ));
    }
    let emu = |v: &f64| (v * unit).round() as Emu;
    Ok(Transform::new(emu(x), emu(y), emu(w), emu(h)))
}

/// The places of a layout by name with where they are among its shapes. The
/// second one of a kind is "content 2".
pub(super) fn places(shapes: &[Shape]) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for (i, s) in shapes.iter().enumerate() {
        let Some(name) = place_name(s) else { continue };
        seen.push(name);
        let nth = seen.iter().filter(|n| **n == name).count();
        out.push(match nth {
            1 => (name.to_owned(), i),
            n => (format!("{name} {n}"), i),
        });
    }
    out
}

impl Draft {
    pub fn of(pres: &Presentation, page: Page) -> Option<Draft> {
        match page {
            Page::Slide(..) => None,
            Page::Layout(id) => Some(Draft::Layout {
                id,
                page: Box::new(LayoutPage {
                    layout: pres.layouts.get(&id)?.clone(),
                    background: pres.layout_backgrounds.get(&id).cloned(),
                }),
                is_new: false,
            }),
            Page::Master(id) => {
                let master = pres.masters.get(&id)?.clone();
                Some(Draft::Master(id, Box::new(master)))
            }
        }
    }

    pub fn shapes(&mut self) -> &mut Vec<Shape> {
        match self {
            Draft::Layout { page, .. } => &mut page.layout.shapes,
            Draft::Master(_, m) => &mut m.shapes,
        }
    }

    pub fn set_background(&mut self, background: Background, detail: Option<FillDetail>) {
        match self {
            Draft::Layout { page, .. } => {
                (page.layout.background, page.background) = (background, detail);
            }
            Draft::Master(_, m) => (m.background, m.background_detail) = (background, detail),
        }
    }

    pub fn into_op(self, pres: &Presentation) -> SlideOp {
        let mut to = MasterPages::default();
        match self {
            Draft::Layout { id, page, is_new } => {
                let master = page.layout.master;
                if is_new && let Some(m) = pres.masters.get(&master) {
                    let mut m = m.clone();
                    m.layouts.push(id);
                    to.masters.push((master, m));
                }
                to.layouts.push((id, Some(*page)));
            }
            Draft::Master(id, m) => to.masters.push((id, *m)),
        }
        SlideOp::SetPages(Box::new(to))
    }
}

/// The master the presentation shows most: that of its first slide.
fn main_master(pres: &Presentation) -> Option<MasterId> {
    let first = pres.slide_ids().first().and_then(|id| pres.slide(*id));
    let layout = first.and_then(|s| pres.layouts.get(&s.layout));
    let master = layout.map(|l| l.master);
    master.or_else(|| pres.masters.keys().next().copied())
}

/// A layout by name or id, or the master.
pub(super) fn find_page(pres: &Presentation, wanted: &LayoutArg) -> Result<Page, String> {
    match wanted {
        LayoutArg::Name(name) if plain(name) == "master" => {
            let master = main_master(pres).ok_or("This presentation has no master.")?;
            Ok(Page::Master(master))
        }
        other => find_layout(pres, other).map(Page::Layout),
    }
}

pub(super) fn shapes_of(pres: &Presentation, page: Page) -> &[Shape] {
    let found = match page {
        Page::Slide(id, _) => pres.slide(id).map(|s| &s.shapes),
        Page::Layout(id) => pres.layouts.get(&id).map(|l| &l.shapes),
        Page::Master(id) => pres.masters.get(&id).map(|m| &m.shapes),
    };
    found.map_or(&[], |s| s.as_slice())
}

/// Where the places of a layout or master are.
pub(super) fn places_json(pres: &Presentation, page: Page) -> Value {
    let shapes = shapes_of(pres, page);
    let master = match page {
        Page::Layout(id) => pres.layouts.get(&id).map(|l| l.master),
        _ => None,
    };
    let master = master.and_then(|id| pres.masters.get(&id));
    let found = places(shapes).into_iter().filter_map(|(name, i)| {
        let own = shapes[i].transform;
        let from_master = || {
            let place = shapes[i].placeholder.as_ref()?;
            pres.master_placeholder(master?, place)?.transform
        };
        Some((name, box_json(pres, &own.or_else(from_master)?)))
    });
    Value::Object(found.collect())
}

fn colors(pres: &Presentation, l: &Layout) -> Option<(MasterId, ColorMap)> {
    let master = pres.masters.get(&l.master)?;
    Some((l.master, l.color_map.unwrap_or(master.color_map)))
}

/// 0xRRGGBB of a colour on a page.
pub(super) fn rgb_on(pres: &Presentation, page: Page, color: &Color) -> u32 {
    let found = match page {
        Page::Slide(id, _) => return pres.rgb(id, color),
        Page::Layout(id) => pres.layouts.get(&id).and_then(|l| colors(pres, l)),
        Page::Master(id) => pres.masters.get(&id).map(|m| (id, m.color_map)),
    };
    let theme = found.and_then(|(id, map)| Some((&pres.masters.get(&id)?.theme, map)));
    theme.map_or(0, |(theme, map)| resolve_rgb(theme, map, color))
}

impl SlideTools<'_> {
    /// The page a call names: a slide, or a layout or the master.
    pub(super) fn page(
        &self,
        slide: Option<u64>,
        layout: Option<&LayoutArg>,
    ) -> Result<Page, String> {
        match (slide, layout) {
            (Some(slide), None) => {
                let (id, number) = self.slide_number(slide)?;
                Ok(Page::Slide(id, number))
            }
            (None, Some(layout)) => find_page(&self.scratch, layout),
            // Said of no page, it is meant for all; the answer says so.
            (None, None) => find_page(&self.scratch, &LayoutArg::Name("master".into())),
            _ => Err("Say where with one of the two: slide, for one slide only, or layout, with the name of a layout or \"master\" for all slides.".into()),
        }
    }

    pub(super) fn page_name(&self, page: Page) -> String {
        match page {
            Page::Slide(_, number) => format!("slide {number}"),
            Page::Layout(id) => {
                let name = self.scratch.layouts.get(&id).map_or("", |l| &l.name);
                format!("the layout \u{201c}{name}\u{201d}")
            }
            Page::Master(_) => "all slides".into(),
        }
    }

    /// What takes the decoration with this name away and puts `new` there,
    /// at its place or behind what holds content. `lowest` puts it behind
    /// everything, `front` before everything on a slide.
    pub(super) fn decorate(
        &self,
        page: Page,
        name: &str,
        new: Option<Shape>,
        lowest: bool,
        front: bool,
    ) -> Vec<SlideOp> {
        let shapes = shapes_of(&self.scratch, page);
        let same = |s: &&Shape| is_scenery(s) && plain(&s.name) == plain(name);
        let old: Vec<ShapeId> = shapes.iter().filter(same).map(|s| s.id).collect();
        let before = shapes.iter().position(|s| old.contains(&s.id));
        let left = shapes.iter().filter(|s| !old.contains(&s.id));
        let index = match before {
            Some(at) => at,
            None if lowest => 0,
            None if front => left.count(),
            // After the decorations that are at the back already.
            None => match page {
                Page::Slide(..) => left.take_while(|s| is_scenery(s)).count(),
                _ => {
                    let left: Vec<&Shape> = left.collect();
                    let last = left.iter().rposition(|s| s.placeholder.is_none());
                    last.map_or(0, |i| i + 1)
                }
            },
        };
        if let Page::Slide(slide, _) = page {
            let gone = old.iter().map(|shape| SlideOp::DeleteShape {
                slide,
                shape: *shape,
            });
            let new = new.map(|shape| SlideOp::InsertShape {
                slide,
                index,
                shape: Box::new(shape),
            });
            return gone.chain(new).collect();
        }
        let Some(mut draft) = Draft::of(&self.scratch, page) else {
            return Vec::new();
        };
        if old.is_empty() && new.is_none() {
            return Vec::new();
        }
        let list = draft.shapes();
        list.retain(|s| !old.contains(&s.id));
        if let Some(new) = new {
            list.insert(index.min(list.len()), new);
        }
        vec![draft.into_op(&self.scratch)]
    }
}
