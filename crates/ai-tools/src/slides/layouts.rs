//! The design of layouts: where their places are and how text looks there.
//! Every slide made from a layout follows it.

use ed_model::doc::{CharProp, Color};
use ed_model::history::Document;
use ed_model::slides::{
    AutoShape, Background, Geometry, LayoutId, LevelStyle, ListStyle, Master, Placeholder,
    PlaceholderKind, Presentation, Shape, ShapeId, ShapeKind, SlideParaProp, TextAnchor, TextBody,
    TextClass,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::draw::ink;
use super::pages::{Draft, Page, find_page, places, places_json, read_box};
use super::{LayoutArg, SlideTools};
use crate::args::plain;
use crate::rewrite::{fresh_ids, short};
use crate::tools::object;
use crate::word::AlignArg;

const MAX_LAYOUTS_AT_ONCE: usize = 20;
/// Most places a layout gets.
const MAX_PLACES: usize = 12;
/// How large the text of each level is beside the first.
const LEVEL_SIZES: [f64; 9] = [1.0, 0.86, 0.72, 0.64, 0.64, 0.64, 0.64, 0.64, 0.64];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LayoutsArgs {
    layouts: Vec<LayoutChange>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LayoutChange {
    layout: LayoutArg,
    like: Option<LayoutArg>,
    #[serde(default)]
    clear: bool,
    master_drawings: Option<bool>,
    text_color: Option<String>,
    #[serde(default)]
    places: Vec<PlaceChange>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaceChange {
    place: String,
    #[serde(rename = "box")]
    at: Option<Vec<f64>>,
    size: Option<f64>,
    color: Option<String>,
    bold: Option<bool>,
    align: Option<AlignArg>,
    anchor: Option<AnchorArg>,
    #[serde(default)]
    remove: bool,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum AnchorArg {
    Top,
    Middle,
    Bottom,
}

/// How the text of a place is to look.
#[derive(Clone, Default)]
struct TextLook {
    size: Option<f64>,
    color: Option<Color>,
    bold: Option<bool>,
    align: Option<AlignArg>,
    anchor: Option<AnchorArg>,
}

impl TextLook {
    fn is_empty(&self) -> bool {
        self.size.is_none()
            && self.color.is_none()
            && self.bold.is_none()
            && self.align.is_none()
            && self.anchor.is_none()
    }

    fn on(&self, list: &mut ListStyle) {
        for (level, share) in list.levels.iter_mut().zip(LEVEL_SIZES) {
            let mut style: LevelStyle = level.clone().unwrap_or_default();
            let mut props = Vec::new();
            if let Some(size) = self.size {
                // In half points, and never too small to read.
                let half = Some((size * share).max(size.min(12.0)).round() as u32 * 2);
                props.extend([CharProp::Size(half), CharProp::SizeCs(half)]);
            }
            if let Some(color) = &self.color {
                props.push(CharProp::Color(Some(color.clone())));
            }
            if let Some(bold) = self.bold {
                props.extend([CharProp::Bold(Some(bold)), CharProp::BoldCs(Some(bold))]);
            }
            props.iter().for_each(|p| style.chars.apply(p));
            if let Some(align) = self.align {
                style.para.apply(&SlideParaProp::Align(Some(align.model())));
            }
            *level = Some(style);
        }
    }
}

fn text_of(shape: &mut Shape) -> Option<&mut TextBody> {
    match &mut shape.kind {
        ShapeKind::Auto(a) => Some(a.text.get_or_insert_default()),
        _ => None,
    }
}

/// Gives a place of the draft this look: on a layout in the place itself, on
/// the master in the styles all text comes from.
fn look(draft: &mut Draft, at: usize, look: &TextLook) {
    if look.is_empty() {
        return;
    }
    if let (Some(anchor), Some(text)) = (look.anchor, draft.shapes().get_mut(at).and_then(text_of))
    {
        text.props.anchor = Some(match anchor {
            AnchorArg::Top => TextAnchor::Top,
            AnchorArg::Middle => TextAnchor::Middle,
            AnchorArg::Bottom => TextAnchor::Bottom,
        });
    }
    if let Draft::Master(_, m) = draft {
        let m: &mut Master = m;
        let place = m.shapes.get(at).and_then(|s| s.placeholder.as_ref());
        match place.map(|p| p.kind.text_class()) {
            Some(TextClass::Title) => return look.on(&mut m.title_style),
            Some(TextClass::Body) => return look.on(&mut m.body_style),
            _ => {}
        }
    }
    if let Some(text) = draft.shapes().get_mut(at).and_then(text_of) {
        look.on(&mut text.list_style);
    }
}

/// The date, the footer and the slide number.
fn footers(shapes: &[Shape]) -> Vec<usize> {
    let is = |s: &Shape| s.placeholder.as_ref().is_some_and(|p| p.kind.is_footer());
    let all = shapes.iter().enumerate();
    all.filter(|(_, s)| is(s)).map(|(i, _)| i).collect()
}

/// A place of this kind that a layout can get.
fn new_kind(name: &str) -> Option<(PlaceholderKind, &'static str)> {
    let word = name.split_whitespace().next()?;
    Some(match word {
        "content" => (PlaceholderKind::Object, "Content"),
        "text" => (PlaceholderKind::Body, "Text"),
        "picture" => (PlaceholderKind::Picture, "Picture"),
        "title" => (PlaceholderKind::Title, "Title"),
        _ => return None,
    })
}

fn new_place(shapes: &[Shape], kind: (PlaceholderKind, &str), id: ShapeId) -> Shape {
    let used = shapes.iter().filter_map(|s| s.placeholder.as_ref());
    let last = used.map(|p| p.index).max().unwrap_or(0);
    // Ten to twelve are the date, the footer and the number.
    let index = match kind.0 {
        PlaceholderKind::Title => 0,
        _ => last.max(12).saturating_add(1),
    };
    let auto = AutoShape {
        geometry: Geometry::Rect,
        text: Some(TextBody::default()),
        text_box: false,
        connector: false,
    };
    let name = format!("{} Placeholder {index}", kind.1);
    let mut shape = Shape::new(id, &name, ShapeKind::Auto(auto));
    shape.placeholder = Some(Placeholder {
        kind: kind.0,
        index,
    });
    shape
}

/// Which of its shapes a name means.
fn find_place(shapes: &[Shape], name: &str) -> Option<usize> {
    let all = places(shapes);
    let exact = all.iter().find(|(n, _)| plain(n) == plain(name));
    let is_text = |n: &str| matches!(n, "content" | "text" | "subtitle");
    // The only text besides the title goes by any of its names.
    let mut texts = all
        .iter()
        .filter(|(n, _)| is_text(n.split(' ').next().unwrap_or("")));
    let only = match (texts.next(), texts.next()) {
        (Some(only), None) if is_text(name) => Some(only),
        _ => None,
    };
    exact.or(only).map(|(_, i)| *i)
}

fn change_place(
    draft: &mut Draft,
    pres: &Presentation,
    p: &PlaceChange,
    id: ShapeId,
) -> Result<(), String> {
    let name = p.place.trim().to_lowercase();
    if p.size.is_some_and(|s| !(8.0..=200.0).contains(&s)) {
        return Err("size is in points, from 8 to 200.".into());
    }
    let text = TextLook {
        size: p.size,
        color: match &p.color {
            Some(c) => ink(c)?.color,
            None => None,
        },
        bold: p.bold,
        align: p.align,
        anchor: p.anchor,
    };
    if name == "footer" {
        if p.remove {
            draft
                .shapes()
                .retain(|s| !s.placeholder.as_ref().is_some_and(|p| p.kind.is_footer()));
            return Ok(());
        }
        if p.at.is_some() {
            return Err("The date, footer and slide number keep their places. Give footer a color or size only.".into());
        }
        for i in footers(draft.shapes()) {
            look(draft, i, &text);
        }
        return Ok(());
    }
    let there = find_place(draft.shapes(), &name);
    if p.remove {
        if matches!(draft, Draft::Master(..)) {
            return Err("The master keeps its places. Remove them from layouts.".into());
        }
        let at = there.ok_or_else(|| format!("There is no place {name}."))?;
        draft.shapes().remove(at);
        return Ok(());
    }
    let at = match there {
        Some(at) => at,
        None => {
            let kind =
                new_kind(&name).filter(|_| p.at.is_some() && !matches!(draft, Draft::Master(..)));
            let shapes = draft.shapes();
            let Some(kind) = kind else {
                let names: Vec<String> = places(shapes).into_iter().map(|p| p.0).collect();
                return Err(format!(
                    "There is no place {name}. The places are: {}. A layout gets a new content, text or picture place when you give it a box.",
                    names.join(", ")
                ));
            };
            if places(shapes).len() >= MAX_PLACES {
                return Err(format!("A layout has at most {MAX_PLACES} places."));
            }
            let new = new_place(shapes, kind, id);
            shapes.push(new);
            shapes.len() - 1
        }
    };
    if let Some(given) = &p.at {
        let place = read_box(pres, given)?;
        if let Some(shape) = draft.shapes().get_mut(at) {
            shape.transform = Some(place);
        }
    }
    look(draft, at, &text);
    Ok(())
}

impl SlideTools<'_> {
    pub(super) fn design_layouts(&mut self, args: LayoutsArgs) -> Result<Value, String> {
        let count = args.layouts.len();
        if count == 0 || count > MAX_LAYOUTS_AT_ONCE {
            return Err(format!("Give 1 to {MAX_LAYOUTS_AT_ONCE} layouts."));
        }
        // Worked out on a copy, as each change builds on those before it.
        let mut copy = self.scratch.clone();
        let mut ops = Vec::new();
        let mut pages: Vec<Page> = Vec::new();
        let mut next = fresh_ids(copy.new_shape_id().0);
        for (i, change) in args.layouts.into_iter().enumerate() {
            let (draft, page) = draft(&copy, change, &mut next).map_err(|e| match count {
                1 => e,
                _ => format!("Layout {}: {e} Nothing was changed.", i + 1),
            })?;
            let op = draft.into_op(&copy);
            copy.apply(&op)
                .map_err(|e| format!("The layout cannot be changed so: {e}."))?;
            ops.push(op);
            if !pages.contains(&page) {
                pages.push(page);
            }
        }
        if copy == self.scratch {
            return Err("The layouts already look so. Nothing was proposed.".into());
        }
        let label = match pages.as_slice() {
            [Page::Layout(id)] => {
                let name = copy.layouts.get(id).map_or("", |l| &l.name);
                format!("Design the layout \u{201c}{}\u{201d}", short(name, 40))
            }
            [_] => "Design the text of all slides".to_owned(),
            all => format!("Design {} layouts", all.len()),
        };
        let shown: Vec<Value> = pages
            .iter()
            .map(|page| match page {
                Page::Layout(id) => {
                    let name = copy.layouts.get(id).map_or("", |l| &l.name);
                    json!({"layout": id.0, "name": name, "places": places_json(&copy, *page)})
                }
                _ => json!({"layout": "master", "places": places_json(&copy, *page)}),
            })
            .collect();
        let out = self.propose(label, ops, Vec::new(), json!({"layouts": shown}))?;
        pages.into_iter().for_each(|p| self.see(p));
        Ok(out)
    }
}

fn draft(
    pres: &Presentation,
    change: LayoutChange,
    next: &mut u64,
) -> Result<(Draft, Page), String> {
    let mut id = || {
        *next += 1;
        *next
    };
    let (mut draft, page) = match (
        find_page(pres, &change.layout),
        &change.like,
        &change.layout,
    ) {
        (Ok(page), ..) => {
            let draft = Draft::of(pres, page).ok_or("There is no such layout.")?;
            (draft, page)
        }
        (Err(_), Some(like), LayoutArg::Name(name)) => {
            let Page::Layout(like) = find_page(pres, like)? else {
                return Err("like names a layout, not the master.".into());
            };
            let name = short(name.trim(), 60);
            if name.is_empty() {
                return Err("A new layout needs a name.".into());
            }
            let new = LayoutId(id());
            let mut draft =
                Draft::of(pres, Page::Layout(like)).ok_or("There is no such layout.")?;
            if let Draft::Layout { id, page, is_new } = &mut draft {
                (*id, *is_new, page.layout.name) = (new, true, name);
            }
            for shape in draft.shapes() {
                shape.visit_mut(&mut |s| s.id = ShapeId(id()));
            }
            (draft, Page::Layout(new))
        }
        (Err(e), ..) => {
            return Err(format!(
                "{e} For a new layout give it a new name in layout, and in like the layout it is made from."
            ));
        }
    };
    if change.clear {
        draft.shapes().retain(|s| s.placeholder.is_some());
        if let Draft::Layout { .. } = draft {
            draft.set_background(Background::Inherit, None);
        }
    }
    match (&mut draft, change.master_drawings) {
        (Draft::Layout { page, .. }, Some(show)) => page.layout.show_master_shapes = show,
        (Draft::Master(..), Some(_)) => {
            return Err("master_drawings is for a layout, not for the master.".into());
        }
        _ => {}
    }
    if let Some(color) = &change.text_color {
        let all = TextLook {
            color: ink(color)?.color,
            ..TextLook::default()
        };
        for i in 0..draft.shapes().len() {
            if draft.shapes()[i].placeholder.is_some() {
                look(&mut draft, i, &all);
            }
        }
    }
    for p in &change.places {
        change_place(&mut draft, pres, p, ShapeId(id()))?;
    }
    Ok((draft, page))
}

/// Name, description and schema of the tool here.
pub(super) fn schema() -> (&'static str, String, Value) {
    let text = |d: &str| json!({"type": "string", "description": d});
    let color = json!({"type": "string"});
    let place = object(
        json!({
            "place": text("title, subtitle, content, content 2, text, picture; or footer for date, footer and number."),
            "box": {"type": "array", "items": {"type": "number"}, "description": "[left, top, width, height]. A content, text or picture place that is not there yet is added."},
            "size": {"type": "number", "description": "Of the text, in points."},
            "color": color,
            "bold": {"type": "boolean"},
            "align": {"type": "string", "enum": ["left", "center", "right"]},
            "anchor": {"type": "string", "enum": ["top", "middle", "bottom"]},
            "remove": {"type": "boolean"},
        }),
        &["place"],
    );
    let layout = object(
        json!({
            "layout": {"type": ["string", "integer"], "description": "Name of a layout, \"master\" for the text of all, or a new name together with like."},
            "like": text("Name of the layout a new one is copied from."),
            "clear": {"type": "boolean", "description": "First take its drawings and background away."},
            "master_drawings": {"type": "boolean", "description": "Whether what is drawn on the master shows."},
            "text_color": text("Of all its text, such as light on a dark background."),
            "places": {"type": "array", "items": place},
        }),
        &["layout"],
    );
    (
        "design_layouts",
        "Place and style the text of layouts, or make new ones; slides made from them follow. Units and colors as in draw.".into(),
        object(
            json!({"layouts": {"type": "array", "items": layout}}),
            &["layouts"],
        ),
    )
}
