//! A new slide with a block, in the design a presentation already has, also
//! one that was not made here.

use ed_model::doc::{Color, ThemeColor};
use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    ChartPart, ColorMap, Layout, LayoutId, PlaceholderKind, Presentation, SlideError, SlideId,
    SlidePara, TextBody, resolve_rgb,
};
use ed_text::Shaper;

use super::blocks::Block;
use super::build::{Builder, style_of};
use super::colors::{Set, contrast, numbers, rgb};
use super::draw::{Box4, CHART, Draw, Fill, Style};
use super::ours;
use super::recipe::{Look, Slide};
use crate::editor::View;
use crate::{EMU_PER_PX, SlideEditor};

fn px(v: i64) -> f64 {
    v as f64 / f64::from(EMU_PER_PX)
}

/// The colors a slide on this layout has.
fn colors(pres: &Presentation, layout: &Layout) -> Option<(Set, ColorMap)> {
    let master = pres.masters.get(&layout.master)?;
    let map = layout.color_map.unwrap_or(master.color_map);
    use ThemeColor as T;
    let all = [
        T::Text1,
        T::Background1,
        T::Text2,
        T::Background2,
        T::Accent1,
        T::Accent2,
        T::Accent3,
        T::Accent4,
        T::Accent5,
        T::Accent6,
        T::Hyperlink,
        T::FollowedHyperlink,
    ];
    let one = |color| {
        let color = Color::Theme {
            color,
            tint: None,
            shade: None,
        };
        rgb(resolve_rgb(&master.theme, map, &color))
    };
    Some((all.map(one), map))
}

/// The layout for a page of this name: by what it is in the file, else by
/// its name.
fn layout_for(pres: &Presentation, near: Option<LayoutId>, page: &str) -> Option<LayoutId> {
    let master = near.and_then(|l| pres.layouts.get(&l)).map(|l| l.master);
    let master = master.or_else(|| pres.masters.keys().next().copied())?;
    let all = &pres.masters.get(&master)?.layouts;
    let kind = match page {
        "title" => "title",
        "section" => "secHead",
        "two" => "twoObj",
        "only" => "titleOnly",
        "picture" => "picTx",
        "blank" => "blank",
        "content" => "obj",
        _ => "",
    };
    let find = |fits: &dyn Fn(&Layout) -> bool| {
        let all = all.iter().copied();
        all.clone()
            .find(|id| pres.layouts.get(id).is_some_and(fits))
    };
    let has_title = |l: &Layout| {
        l.shapes.iter().any(|s| {
            let kind = s.placeholder.as_ref().map(|p| &p.kind);
            matches!(
                kind,
                Some(PlaceholderKind::Title | PlaceholderKind::CenteredTitle)
            )
        })
    };
    let named = |l: &Layout| l.name.eq_ignore_ascii_case(page);
    let of_kind = |l: &Layout| !kind.is_empty() && l.kind.as_deref() == Some(kind);
    let closing = |l: &Layout| page == "closing" && l.kind.as_deref() == Some("title");
    let content = |l: &Layout| l.kind.as_deref() == Some("obj");
    find(&of_kind)
        .or_else(|| find(&named))
        .or_else(|| find(&closing))
        .or_else(|| find(&content))
        .or_else(|| find(&has_title))
        .or_else(|| all.first().copied())
}

/// Lines of text; tabs in front lower the level.
fn body(text: &str) -> TextBody {
    let text = text.replace("**", "").replace("__", "");
    let line = |t: &str| {
        let words = t.trim_start_matches('\t');
        let mut p = SlidePara::new(&words.replace('\t', " "));
        let level = (t.len() - words.len()).min(8) as u8;
        p.format.level = (level > 0).then_some(level);
        p
    };
    let clean = |c: &char| *c == '\n' || *c == '\t' || ed_model::slides::slide_char(*c);
    let text: String = text.chars().filter(clean).collect();
    TextBody {
        paragraphs: text.split('\n').map(line).collect(),
        ..TextBody::default()
    }
}

/// How blocks look in this presentation: as in the template it was made
/// from, or in a plain way.
fn style(pres: &Presentation, layout: &Layout, set: Set) -> Style {
    let master = pres.masters.get(&layout.master);
    let theme = master.map(|m| m.theme.clone()).unwrap_or_default();
    let known = master.and_then(|m| {
        let all = ours::all().iter();
        all.map(|o| &o.recipe)
            .find(|r| r.name == m.name || r.name == m.theme.font_name)
    });
    let size = (px(pres.size.width), px(pres.size.height));
    let mut out = match known {
        Some(recipe) => {
            let mut s = style_of(recipe).0;
            // Its own sets of colors stay readable when one chooses another.
            if !s.sets.iter().any(|o| numbers(o) == numbers(&set)) {
                s.sets = vec![set];
            }
            s
        }
        None => Style {
            sets: vec![set],
            look: Look {
                many: false,
                corner: 6.0,
                // The second background of a theme may be dark.
                fill: match contrast(set[0], set[3]) >= 4.5 {
                    true => "soft".into(),
                    false => "tint".into(),
                },
                ..Look::default()
            },
            head: String::new(),
            body: String::new(),
            lang: "en-US",
            size,
        },
    };
    out.head = theme.major.latin;
    out.body = theme.minor.latin;
    out.size = size;
    if known.is_none() {
        let slides = pres.slide_ids().iter().take(3);
        let deva = slides.filter_map(|id| pres.slide(*id)).any(|s| {
            let title = s.title().unwrap_or_default();
            title.chars().any(|c| ('\u{900}'..='\u{97f}').contains(&c))
        });
        if deva {
            out.lang = "ne-NP";
        }
    }
    out
}

/// A new slide after `after` (or at the end), as one operation, and what was
/// made smaller or left out. The presentation itself stays as it is. A
/// `page` it has no layout for becomes the nearest one.
pub fn new_slide(
    pres: &mut Presentation,
    after: Option<SlideId>,
    slide: &Slide,
) -> Result<(SlideOp, Vec<String>), SlideError> {
    let near = after.and_then(|id| pres.slide(id)).map(|s| s.layout);
    let near = near.or_else(|| {
        let last = pres.slide_ids().last()?;
        pres.slide(*last).map(|s| s.layout)
    });
    let index = after.and_then(|id| pres.slide_index(id));
    let index = index.map_or(pres.slide_ids().len(), |i| i + 1);
    let texts: Vec<String> = match slide.texts.is_empty() {
        false => slide.texts.clone(),
        true if slide.text.is_empty() => Vec::new(),
        true => vec![slide.text.clone()],
    };
    let page = match (&slide.show, slide.page.as_str()) {
        (Some(_), _) if texts.is_empty() => "only",
        (Some(_), _) => "two",
        (None, "") => "content",
        (None, page) => page,
    };
    let layout = layout_for(pres, near, page).ok_or(SlideError::NoLayout(LayoutId(0)))?;
    let mut op = pres.add_slide(layout, index)?;
    let footers = after.and_then(|id| pres.slide(id)).map(|s| s.footers());
    if let (SlideOp::InsertSlide { slide: new, .. }, Some(f)) = (&mut op, &footers) {
        pres.add_footers(new, f);
    }
    // Put in for a moment, to know where its places are.
    let back = pres.apply(&op)?;
    let made = fill(pres, &mut op, layout, slide, &texts);
    pres.apply(&back)?;
    let notes = made?;
    Ok((op, notes))
}

fn fill(
    pres: &mut Presentation,
    op: &mut SlideOp,
    layout: LayoutId,
    from: &Slide,
    texts: &[String],
) -> Result<Vec<String>, SlideError> {
    let SlideOp::InsertSlide { id, slide, .. } = op else {
        return Ok(Vec::new());
    };
    let id = *id;
    let mut notes = Vec::new();
    let mut texts = texts.iter();
    // Where the block goes: the first place for content that is left.
    let mut free: Option<Box4> = None;
    let mut below_title = None;
    let mut kept = Vec::new();
    for mut shape in std::mem::take(&mut slide.shapes) {
        let kind = shape.placeholder.as_ref().map(|p| p.kind.clone());
        let at = pres.shape_transform(id, shape.id);
        let at = at.map(|t| (px(t.x), px(t.y), px(t.width), px(t.height)));
        let text = match kind.clone() {
            Some(PlaceholderKind::Title | PlaceholderKind::CenteredTitle) => {
                below_title = at;
                Some(from.title.as_str()).filter(|t| !t.is_empty())
            }
            Some(k) if k.is_footer() || k == PlaceholderKind::Picture => {
                kept.push(shape);
                continue;
            }
            Some(_) => {
                let next = texts.next().map(String::as_str);
                if next.is_none() && free.is_none() {
                    free = at;
                }
                next.filter(|t| !t.is_empty())
            }
            None => None,
        };
        // A slide about something needs a title: its place waits for one.
        let title = kind
            .as_ref()
            .is_some_and(|k| k.master_kind() == PlaceholderKind::Title);
        let speaks = matches!(from.show, None | Some(Block::Quote(_) | Block::Picture(_)));
        if title && text.is_none() && !speaks {
            kept.push(shape);
            continue;
        }
        if let (Some(text), ed_model::slides::ShapeKind::Auto(a)) = (text, &mut shape.kind) {
            a.text = Some(body(text));
            kept.push(shape);
        }
    }
    if below_title.is_none() && !from.title.is_empty() {
        notes.push("The layout has no place for a title.".to_owned());
    }
    let left = texts.count();
    if left > 0 {
        notes.push(format!("The layout has no place for {left} of the texts."));
    }
    let notes_page = from.notes.trim();
    if !notes_page.is_empty() {
        slide.notes = Some(notes_page.to_owned());
    }
    slide.shapes = kept;
    let Some(block) = &from.show else {
        return Ok(notes);
    };
    let l = pres.layouts.get(&layout).cloned();
    let l = l.ok_or(SlideError::NoLayout(layout))?;
    let Some((set, map)) = colors(pres, &l) else {
        return Err(SlideError::NoMaster(l.master));
    };
    let style = style(pres, &l, set);
    let size = style.size;
    let at = free.or_else(|| content_place(pres, &l)).unwrap_or_else(|| {
        let top = below_title.map_or(size.1 * 0.24, |t| t.1 + t.3 + 20.0);
        let top = top.min(size.1 * 0.5);
        (size.0 * 0.07, top, size.0 * 0.86, size.1 * 0.9 - top)
    });
    // Within the slide, whatever the layout says.
    let (w, h) = (
        at.2.clamp(120.0, size.0.max(120.0)),
        at.3.clamp(100.0, size.1.max(100.0)),
    );
    let at = (
        at.0.clamp(0.0, (size.0 - w).max(0.0)),
        at.1.clamp(0.0, (size.1 - h).max(0.0)),
        w,
        h,
    );
    let page = rgb(crate::background_rgb(pres, id));
    // What a template of ours paints on the page is known.
    let name = pres.masters.get(&l.master).map(|m| m.name.as_str());
    let mut all = ours::all().iter().map(|o| &o.recipe);
    let recipe = all.find(|r| Some(r.name.as_str()) == name);
    let builder = recipe.map(|r| Builder::new(r, &style, Some("only")));
    let own = builder
        .as_ref()
        .and_then(|b| b.page())
        .map(|p| Draw::on(p.0));
    let mut d = own.unwrap_or_else(|| Draw::new(&style, Fill::Fixed(page)));
    block.draw(&mut d, at);
    notes.append(&mut d.notes);
    let theme = pres.masters.get(&l.master).map(|m| m.theme.clone());
    let markup = d.items.concat().replace(CHART, "");
    let mut charts = d.charts.into_iter();
    for mut shape in ed_pptx::read_shapes(&markup, &theme.unwrap_or_default(), map) {
        pres.renew_shape_ids(&mut shape);
        if matches!(&shape.kind, ed_model::slides::ShapeKind::Opaque(o) if o.kind == "chart")
            && let Some(c) = charts.next()
        {
            shape.chart = Some(ChartPart(c.xml.into_bytes().into()));
            shape.chart_data = Some(ChartPart(c.book.into()));
        }
        slide.shapes.push(shape);
    }
    Ok(notes)
}

/// Where the master has text: free room by its design.
fn content_place(pres: &Presentation, layout: &Layout) -> Option<Box4> {
    let master = pres.masters.get(&layout.master)?;
    let content = master.layouts.iter().filter_map(|id| pres.layouts.get(id));
    let content = content.filter(|l| l.kind.as_deref() == Some("obj"));
    let shapes = content.flat_map(|l| &l.shapes).chain(&master.shapes);
    let text = |k: &PlaceholderKind| matches!(k, PlaceholderKind::Body | PlaceholderKind::Object);
    let mut found = shapes.filter(|s| s.placeholder.as_ref().is_some_and(|p| text(&p.kind)));
    let t = found.find_map(|s| s.transform)?;
    Some((px(t.x), px(t.y), px(t.width), px(t.height)))
}

impl<S: Shaper> SlideEditor<S> {
    /// Adds a slide made of words and a block after the current one and
    /// shows it, as one step to undo. Tells what does not fit.
    pub fn add_made_slide(&mut self, slide: &Slide) -> Result<Vec<String>, SlideError> {
        let after = self.deck.view.slide;
        let (op, notes) = new_slide(&mut self.deck.pres, after, slide)?;
        let id = match &op {
            SlideOp::InsertSlide { id, .. } => Some(*id),
            _ => None,
        };
        self.history.end_merge();
        self.edit("New slide", None, vec![op], move |_, _| View {
            slide: id,
            ..View::default()
        })?;
        Ok(notes)
    }

    /// The same with only a title and a block.
    pub fn add_block_slide(
        &mut self,
        title: &str,
        block: Block,
    ) -> Result<Vec<String>, SlideError> {
        self.add_made_slide(&Slide {
            title: title.to_owned(),
            show: Some(block),
            ..Slide::default()
        })
    }
}
