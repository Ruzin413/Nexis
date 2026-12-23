//! Links on text and shapes: which addresses are allowed, making and
//! removing links, and what a click in the slide show follows.

use ed_model::doc::CharProp;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    LinkTarget, Presentation, ShapeId, ShapeLink, SlideError, SlideId, TextLoc, TextPos,
};
use ed_render::Point;
use ed_text::Shaper;

use crate::editor::SlideEditor;
use crate::scene::{ShapeBox, SlideScene};

/// Whether an address may be opened: web pages and e-mail only, so a file
/// from somebody else cannot start programs or open files.
pub fn safe_url(url: &str) -> bool {
    let known = ["https://", "http://", "mailto:"].iter().any(|s| {
        url.get(..s.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(s))
            && url.len() > s.len()
    });
    known && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// What the user typed as a link: a web or e-mail address, `slide 5`,
/// `next`, `previous`, `first`, `last` or `end`. The error is for the user.
pub fn parse_link(input: &str, pres: &Presentation) -> Result<LinkTarget, String> {
    let s = input.trim();
    let word = s.to_lowercase();
    let named = match word.as_str() {
        "" => return Err("Type an address, or \"slide 3\".".into()),
        "next" | "next slide" => Some(LinkTarget::NextSlide),
        "previous" | "previous slide" => Some(LinkTarget::PreviousSlide),
        "first" | "first slide" => Some(LinkTarget::FirstSlide),
        "last" | "last slide" => Some(LinkTarget::LastSlide),
        "end" | "end show" => Some(LinkTarget::EndShow),
        _ => None,
    };
    if let Some(t) = named {
        return Ok(t);
    }
    if let Some(n) = word.strip_prefix("slide")
        && let Ok(n) = n.trim().parse::<usize>()
    {
        let id = n.checked_sub(1).and_then(|i| pres.slide_ids().get(i));
        let all = pres.slide_ids().len();
        return id
            .map(|id| LinkTarget::Slide(*id))
            .ok_or(format!("There is no slide {n}; there are {all}."));
    }
    let url = if safe_url(s) {
        s.to_string()
    } else if s.contains("://") || s.contains(char::is_whitespace) {
        String::new()
    } else if s.contains('@') && !s.contains(['/', ':']) {
        format!("mailto:{s}")
    } else if s.contains('.')
        && !s.contains('\\')
        && !s.split('/').next().unwrap_or("").contains(':')
    {
        format!("https://{s}")
    } else {
        String::new()
    };
    if safe_url(&url) {
        Ok(LinkTarget::Url(url))
    } else {
        Err("Links can go to http, https and mailto addresses, or to a slide.".into())
    }
}

/// How [`parse_link`] takes a link, for editing it.
pub fn link_text(target: &LinkTarget, pres: &Presentation) -> String {
    match target {
        LinkTarget::Url(u) | LinkTarget::File(u) => u.clone(),
        LinkTarget::Slide(id) => pres
            .slide_index(*id)
            .map_or(String::new(), |i| format!("slide {}", i + 1)),
        LinkTarget::NextSlide => "next".into(),
        LinkTarget::PreviousSlide => "previous".into(),
        LinkTarget::FirstSlide => "first".into(),
        LinkTarget::LastSlide => "last".into(),
        LinkTarget::EndShow => "end".into(),
        LinkTarget::Other(_) => String::new(),
    }
}

/// The link at `p` (slide pixels) in the slide show: on the text there,
/// else on the shape, else on its group; the topmost first. Shapes that are
/// `hidden` at the moment are not there.
pub fn link_at(
    pres: &Presentation,
    slide: SlideId,
    scene: &SlideScene,
    p: Point,
    hidden: impl Fn(ShapeId) -> bool,
) -> Option<LinkTarget> {
    let own = |b: &ShapeBox| -> Option<LinkTarget> {
        let shape = pres.shape(slide, b.id)?;
        text_link_at(pres, slide, b, p).or_else(|| Some(shape.link.as_ref()?.target.clone()))
    };
    scene
        .shapes
        .iter()
        .rev()
        .filter(|b| !hidden(b.id) && scene.covers(b, p))
        .find_map(|b| {
            let inner = scene.inside_at(b.id, p, 0.0).and_then(own);
            inner.or_else(|| own(b))
        })
}

/// The topmost of the shapes that `wanted` picks at `p`, in slide pixels.
pub fn shape_at(
    scene: &SlideScene,
    p: Point,
    hidden: impl Fn(ShapeId) -> bool,
    wanted: impl Fn(ShapeId) -> bool,
) -> Option<ShapeId> {
    let there = |b: &&ShapeBox| !hidden(b.id) && scene.covers(b, p);
    scene.shapes.iter().rev().filter(there).find_map(|b| {
        let inner = scene.inside_at(b.id, p, 0.0).map(|b| b.id);
        inner
            .filter(|id| wanted(*id))
            .or(wanted(b.id).then_some(b.id))
    })
}

fn text_link_at(pres: &Presentation, slide: SlideId, b: &ShapeBox, p: Point) -> Option<LinkTarget> {
    let q = b.text_affine().invert()?.apply(p);
    let tb = b
        .cells
        .iter()
        .find(|c| c.frame.contains(q))
        .or(b.text.as_ref())?;
    let loc = tb.loc.unwrap_or(TextLoc::shape(slide, b.id));
    for (i, para) in pres.text(loc)?.paragraphs.iter().enumerate() {
        let mut at = 0;
        for s in &para.text.spans {
            let end = at + s.len;
            if let Some(l) = &s.format.link
                && tb
                    .span_rects(i, at, end, false)
                    .iter()
                    .any(|r| r.contains(q))
            {
                return LinkTarget::of_text(l);
            }
            at = end;
        }
    }
    None
}

impl<S: Shaper> SlideEditor<S> {
    /// The text a link would go on: the selection, the link the caret is
    /// in, or the word it is in. `None` when there is no text there.
    fn link_range(&self) -> Option<(TextPos, TextPos)> {
        let (a, h) = self.deck.view.text?;
        let (a, b) = if (a.para, a.offset) <= (h.para, h.offset) {
            (a, h)
        } else {
            (h, a)
        };
        if a != b {
            return Some((a, b));
        }
        let text = &self.deck.pres.paragraph(a.loc, a.para)?.text;
        let mut at = 0;
        for s in &text.spans {
            let end = at + s.len;
            if s.format.link.is_some() && at <= a.offset && a.offset <= end {
                return Some((a.loc.at(a.para, at), a.loc.at(a.para, end)));
            }
            at = end;
        }
        let w = self.renderer.shaper().word_at(&text.text, a.offset);
        let word = text.text.get(w.clone())?;
        (!word.trim().is_empty()).then(|| (a.loc.at(a.para, w.start), a.loc.at(a.para, w.end)))
    }

    /// The link on what is selected.
    pub fn current_link(&self) -> Option<LinkTarget> {
        let pres = &self.deck.pres;
        if self.deck.view.text.is_some() {
            let (a, _) = self.link_range()?;
            // `format_at` is the character that starts here.
            let f = pres.paragraph(a.loc, a.para)?.text.format_at(a.offset)?;
            return LinkTarget::of_text(f.link.as_ref()?);
        }
        let shape = pres.shape(self.deck.view.slide?, *self.deck.view.shapes.first()?)?;
        Some(shape.link.as_ref()?.target.clone())
    }

    /// Whether there is something a link could go on.
    pub fn can_link(&self) -> bool {
        match self.deck.view.text {
            Some(_) => self.link_range().is_some(),
            None => !self.deck.view.shapes.is_empty(),
        }
    }

    /// Puts a link on the selected text or shapes, or takes it off.
    pub fn set_link(&mut self, target: Option<LinkTarget>) -> Result<(), SlideError> {
        self.history.end_merge();
        if self.deck.view.text.is_some() {
            let Some((a, b)) = self.link_range() else {
                return Ok(());
            };
            let link = target.as_ref().and_then(LinkTarget::text_link);
            let mut ops = Vec::new();
            for p in a.para..=b.para {
                let len = self
                    .deck
                    .pres
                    .paragraph(a.loc, p)
                    .map_or(0, |x| x.text.len());
                let from = if p == a.para { a.offset } else { 0 };
                let to = if p == b.para { b.offset } else { len };
                if to > from {
                    ops.push(SlideOp::FormatText {
                        at: a.loc.at(p, from),
                        len: to - from,
                        props: vec![CharProp::Link(link.clone())],
                    });
                }
            }
            return self.edit("Link", None, ops, |_, v| v.clone());
        }
        let Some(slide) = self.deck.view.slide else {
            return Ok(());
        };
        let ids = self.deck.view.shapes.iter();
        let ops = ids.map(|id| SlideOp::SetLink {
            slide,
            shape: *id,
            link: target.clone().map(ShapeLink::new),
        });
        let ops = ops.collect();
        self.edit("Link", None, ops, |_, v| v.clone())
    }
}
