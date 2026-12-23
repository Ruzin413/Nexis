//! What tells two versions of a presentation apart, and the operations that
//! take one such difference into the first of them.

use std::collections::{HashMap, HashSet, VecDeque};

use super::*;
use crate::slide_ops::SlideOp;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChangeKind {
    Text,
    /// Where it stands, its size or turn.
    Place,
    Look,
    Added,
    Deleted,
    /// The speaker notes, of no shape.
    Notes,
}

/// One difference on a slide that both versions have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapeChange {
    pub kind: ChangeKind,
    pub ours: Option<ShapeId>,
    pub theirs: Option<ShapeId>,
    pub name: String,
    /// False for a chart, a diagram or a video: it only comes with its slide.
    pub alone: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlideChange {
    Changed {
        ours: SlideId,
        theirs: SlideId,
        changes: Vec<ShapeChange>,
        /// Its background, layout, transition, animations or whether it is
        /// hidden differ too; that only comes with the whole slide.
        more: bool,
    },
    /// Only the other version has it.
    Added { theirs: SlideId },
    /// Only this version has it.
    Deleted { ours: SlideId },
    /// It stands after another slide there.
    Moved { ours: SlideId, theirs: SlideId },
}

/// The slide of the first version for each of the second that has one.
type Pairs = HashMap<SlideId, SlideId>;

/// Everything said on a slide, and the names of its shapes.
fn content(s: &Slide) -> (Vec<String>, Vec<&str>) {
    let (mut words, mut names) = (Vec::new(), Vec::new());
    for top in &s.shapes {
        top.visit(&mut |s| {
            names.push(s.name.as_str());
            match &s.kind {
                ShapeKind::Auto(a) => words.extend(a.text.as_ref().map(TextBody::to_plain)),
                ShapeKind::Table(t) => {
                    let cells = t.rows.iter().flat_map(|r| &r.cells);
                    words.extend(cells.map(|c| c.text.to_plain()));
                }
                _ => {}
            }
        });
    }
    words.retain(|w| !w.trim().is_empty());
    (words, names)
}

/// Whether these may be two versions of one slide.
fn alike(a: &Slide, b: &Slide) -> bool {
    let ((text_a, names_a), (text_b, names_b)) = (content(a), content(b));
    let share = |a: HashSet<&str>, b: HashSet<&str>| {
        let most = a.len().max(b.len());
        (most > 0).then(|| a.intersection(&b).count() as f32 / most as f32)
    };
    fn words(all: &[String]) -> HashSet<&str> {
        all.iter().flat_map(|t| t.split_whitespace()).collect()
    }
    match share(words(&text_a), words(&text_b)) {
        Some(same) if same >= 0.3 => true,
        // Short texts, such as a title that was changed.
        said => {
            let same = share(names_a.into_iter().collect(), names_b.into_iter().collect());
            said.is_none_or(|s| s > 0.0) && same.is_none_or(|s| s >= 0.5)
        }
    }
}

fn pair_slides(ours: &Presentation, theirs: &Presentation) -> Pairs {
    let mut pairs = Pairs::new();
    let mut used: HashSet<SlideId> = HashSet::new();
    let of = |p: &Presentation, id: SlideId, whole: bool| {
        let s = p.slide(id)?;
        match whole {
            true => {
                let (words, names) = content(s);
                Some(format!("{words:?}{names:?}"))
            }
            false => s.title().filter(|t| !t.trim().is_empty()),
        }
    };
    for whole in [true, false] {
        let mut by: HashMap<String, VecDeque<SlideId>> = HashMap::new();
        for &id in ours.slide_ids().iter().filter(|id| !used.contains(id)) {
            if let Some(key) = of(ours, id, whole) {
                by.entry(key).or_default().push_back(id);
            }
        }
        for &id in theirs.slide_ids() {
            if pairs.contains_key(&id) {
                continue;
            }
            let found = of(theirs, id, whole).and_then(|key| by.get_mut(&key)?.pop_front());
            if let Some(found) = found {
                pairs.insert(id, found);
                used.insert(found);
            }
        }
    }
    // Those left over: the ones after the same slide.
    let places: HashMap<SlideId, usize> = places(ours);
    let mut next = 0;
    for &id in theirs.slide_ids() {
        if let Some(found) = pairs.get(&id) {
            next = places.get(found).map_or(next, |i| i + 1);
            continue;
        }
        let Some(&candidate) = ours.slide_ids().get(next) else {
            continue;
        };
        let (a, b) = (ours.slide(candidate), theirs.slide(id));
        if !used.contains(&candidate) && a.zip(b).is_some_and(|(a, b)| alike(a, b)) {
            pairs.insert(id, candidate);
            used.insert(candidate);
            next += 1;
        }
    }
    pairs
}

fn places(p: &Presentation) -> HashMap<SlideId, usize> {
    let ids = p.slide_ids().iter().enumerate();
    ids.map(|(i, id)| (*id, i)).collect()
}

/// The longest run of rising numbers in `all`, as places in it.
fn rising(all: &[usize]) -> HashSet<usize> {
    let mut ends: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = vec![None; all.len()];
    for (i, v) in all.iter().enumerate() {
        let at = ends.partition_point(|e| all[*e] < *v);
        before[i] = at.checked_sub(1).map(|p| ends[p]);
        match ends.get_mut(at) {
            Some(e) => *e = i,
            None => ends.push(i),
        }
    }
    let mut out = HashSet::new();
    let mut at = ends.last().copied();
    while let Some(i) = at {
        out.insert(i);
        at = before[i];
    }
    out
}

/// The text without what does not show: markup, languages, proofing.
fn bare_text(body: &mut TextBody) {
    for p in &mut body.paragraphs {
        p.format.origin = None;
        let ends = std::iter::once(&mut p.end);
        for f in ends.chain(p.text.spans.iter_mut().map(|s| &mut s.format)) {
            f.language = None;
            f.language_cs = None;
            f.no_proof = None;
        }
        // Runs that only differed in that are one.
        let mut joined: Vec<crate::doc::Span> = Vec::new();
        for s in p.text.spans.drain(..) {
            match joined.last_mut() {
                Some(l) if l.format == s.format => l.len += s.len,
                _ => joined.push(s),
            }
        }
        p.text.spans = joined;
        if !p.text.text.is_empty() {
            p.end = Default::default();
        }
    }
}

fn bare_link(l: &mut Option<ShapeLink>) {
    if let Some(ShapeLink {
        target: LinkTarget::Slide(id),
        ..
    }) = l
    {
        *id = SlideId(0);
    }
}

/// The shape without its ids, markup and the names of its media, which are
/// other ones in another file.
fn bare(s: &Shape) -> Shape {
    let mut s = s.clone();
    s.visit_mut(&mut |s| {
        s.id = ShapeId(0);
        s.origin = None;
        bare_link(&mut s.link);
        if let Some(FillDetail::Picture(p)) = &mut s.fill_detail {
            p.media.clear();
            s.fill = None;
        }
        match &mut s.kind {
            ShapeKind::Auto(a) => {
                if let Some(t) = &mut a.text {
                    bare_text(t);
                }
            }
            ShapeKind::Picture(p) => p.media.clear(),
            ShapeKind::Table(t) => {
                for c in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    c.origin = None;
                    bare_text(&mut c.text);
                }
            }
            ShapeKind::Opaque(_) => {}
        }
        if s.group.is_some() || s.chart.is_some() {
            // Its markup names parts of the file; the parts are compared.
            s.kind = ShapeKind::Table(SlideTable::default());
        }
    });
    s
}

/// Whether the shape can be moved to another file by itself.
fn portable(s: &Shape) -> bool {
    let mut ok = true;
    s.visit(&mut |s| {
        ok &= s.chart.is_none() && s.clip().is_none() && (s.group.is_some() || !s.is_opaque());
        // Kept as its markup, which may name a part.
        ok &= !matches!(&s.fill, Some(Fill::Other(_))) || s.fill_detail.is_some();
    });
    ok
}

fn same_media(a: (&Presentation, &Shape), b: (&Presentation, &Shape)) -> bool {
    let bytes = |(p, s): (&'_ Presentation, &'_ Shape)| -> Vec<Option<Arc<[u8]>>> {
        let all = s.media().into_iter();
        all.map(|m| p.media.get(m).map(|m| m.bytes.clone()))
            .collect()
    };
    bytes(a) == bytes(b)
}

fn paragraphs(s: &Shape) -> Option<&Vec<SlidePara>> {
    s.text().map(|t| &t.paragraphs)
}

fn with_paragraphs(mut s: Shape, from: &Shape) -> Shape {
    if let ShapeKind::Auto(a) = &mut s.kind {
        match (&mut a.text, from.text()) {
            (Some(t), Some(f)) => t.paragraphs = f.paragraphs.clone(),
            (t @ None, Some(f)) => *t = Some(f.clone()),
            (Some(t), None) => t.paragraphs = vec![SlidePara::default()],
            (None, None) => {}
        }
    }
    s
}

fn is_empty(s: &Shape) -> bool {
    s.text()
        .is_none_or(|t| t.paragraphs.iter().all(|p| p.text.text.is_empty()))
}

fn compare_shapes(
    a: (&Presentation, SlideId, &Slide),
    b: (&Presentation, SlideId, &Slide),
) -> Vec<ShapeChange> {
    let sort = |s: &Shape| (s.name.clone(), std::mem::discriminant(&s.kind));
    let mut by: HashMap<_, VecDeque<&Shape>> = HashMap::new();
    for s in &a.2.shapes {
        by.entry(sort(s)).or_default().push_back(s);
    }
    let mut out = Vec::new();
    let mut found = HashSet::new();
    let mut push = |kind, ours: Option<&Shape>, theirs: Option<&Shape>| {
        let shape = theirs.or(ours);
        out.push(ShapeChange {
            kind,
            ours: ours.map(|s| s.id),
            theirs: theirs.map(|s| s.id),
            name: shape.map(|s| s.name.clone()).unwrap_or_default(),
            alone: match kind {
                ChangeKind::Added | ChangeKind::Look => theirs.is_some_and(portable),
                _ => true,
            },
        });
    };
    for t in &b.2.shapes {
        let Some(o) = by.get_mut(&sort(t)).and_then(VecDeque::pop_front) else {
            push(ChangeKind::Added, None, Some(t));
            continue;
        };
        found.insert(o.id);
        let (place_o, place_t) = (
            a.0.shape_transform(a.1, o.id),
            b.0.shape_transform(b.1, t.id),
        );
        let (mut x, mut y) = (bare(o), bare(t));
        let both_empty = is_empty(o) && is_empty(t);
        if !both_empty && paragraphs(&x) != paragraphs(&y) {
            push(ChangeKind::Text, Some(o), Some(t));
        }
        if place_o != place_t {
            push(ChangeKind::Place, Some(o), Some(t));
        }
        x.transform = None;
        y.transform = None;
        let x = with_paragraphs(x, &y);
        if x != y || !same_media((a.0, o), (b.0, t)) {
            push(ChangeKind::Look, Some(o), Some(t));
        }
    }
    for o in a.2.shapes.iter().filter(|o| !found.contains(&o.id)) {
        push(ChangeKind::Deleted, Some(o), None);
    }
    let notes = |s: &Slide| s.notes.clone().unwrap_or_default();
    if notes(a.2).trim_end() != notes(b.2).trim_end() {
        push(ChangeKind::Notes, None, None);
    }
    out
}

/// What of the whole slide differs, besides its shapes and notes.
fn differs(a: (&Presentation, &Slide), b: (&Presentation, &Slide)) -> bool {
    let layout = |(p, s): (&Presentation, &Slide)| {
        let l = p.layouts.get(&s.layout);
        l.map(|l| l.name.to_lowercase())
    };
    let steps = |s: &Slide| -> Vec<Animation> {
        let all = s.animations.iter().cloned();
        all.map(|mut a| {
            a.shape = ShapeId(0);
            a
        })
        .collect()
    };
    let turn = |s: &Slide| {
        s.transition.clone().map(|mut t| {
            if let Some(TransitionSound::Play { media, .. }) = &mut t.sound {
                media.clear();
            }
            t
        })
    };
    // The markup of a picture in the background names a part of its file.
    let back = |s: &Slide| match (&s.background, &s.background_detail) {
        (Background::Other(_), Some(FillDetail::Gradient(g))) => Err(Some(g.clone())),
        (Background::Other(_), _) => Err(None),
        (b, _) => Ok(b.clone()),
    };
    a.1.hidden != b.1.hidden
        || layout(a) != layout(b)
        || back(a.1) != back(b.1)
        || turn(a.1) != turn(b.1)
        || steps(a.1) != steps(b.1)
}

/// What the presentation `theirs` has other than `ours`, in the order of its
/// slides; those that are gone there stand last.
pub fn compare(ours: &Presentation, theirs: &Presentation) -> Vec<SlideChange> {
    let pairs = pair_slides(ours, theirs);
    let place = places(ours);
    let order: Vec<(SlideId, usize)> = theirs
        .slide_ids()
        .iter()
        .filter_map(|id| Some((*id, *place.get(pairs.get(id)?)?)))
        .collect();
    let at: Vec<usize> = order.iter().map(|o| o.1).collect();
    let still = rising(&at);
    let moved: HashSet<SlideId> = (0..order.len())
        .filter(|i| !still.contains(i))
        .map(|i| order[i].0)
        .collect();
    let mut out = Vec::new();
    for &id in theirs.slide_ids() {
        let Some(&own) = pairs.get(&id) else {
            out.push(SlideChange::Added { theirs: id });
            continue;
        };
        if moved.contains(&id) {
            out.push(SlideChange::Moved {
                ours: own,
                theirs: id,
            });
        }
        let (Some(a), Some(b)) = (ours.slide(own), theirs.slide(id)) else {
            continue;
        };
        let changes = compare_shapes((ours, own, a), (theirs, id, b));
        let more = differs((ours, a), (theirs, b));
        if more || !changes.is_empty() {
            out.push(SlideChange::Changed {
                ours: own,
                theirs: id,
                changes,
                more,
            });
        }
    }
    let kept: HashSet<SlideId> = pairs.into_values().collect();
    let gone = ours.slide_ids().iter().filter(|id| !kept.contains(id));
    out.extend(gone.map(|id| SlideChange::Deleted { ours: *id }));
    out
}

/// The slide of `ours` that the one with this id in `theirs` stands after;
/// `None` when it stands first.
pub fn slide_before(ours: &Presentation, theirs: &Presentation, slide: SlideId) -> Option<SlideId> {
    let pairs = pair_slides(ours, theirs);
    let ids = theirs.slide_ids();
    let at = ids.iter().position(|id| *id == slide)?;
    ids[..at].iter().rev().find_map(|id| pairs.get(id).copied())
}

impl Presentation {
    /// A shape of `theirs` as it can go into this presentation. Media it
    /// needs is added to this one, which is not an edit.
    fn adopted(&mut self, theirs: &Presentation, shape: &Shape) -> Shape {
        let mut names: HashMap<String, String> = HashMap::new();
        for key in shape.media() {
            let Some(media) = theirs.media.get(key) else {
                continue;
            };
            let mut name = key.to_string();
            let mut n = 1;
            while self
                .media
                .get(&name)
                .is_some_and(|m| m.bytes != media.bytes)
            {
                let (stem, end) = key.rsplit_once('.').unwrap_or((key, "bin"));
                name = format!("{stem}-{n}.{end}");
                n += 1;
            }
            self.media.entry(name.clone()).or_insert(media.clone());
            names.insert(key.to_string(), name);
        }
        let mut s = shape.clone();
        s.visit_mut(&mut |s| {
            // Relationships are named for the slide it was on.
            if s.origin.as_deref().is_some_and(|o| o.contains(" r:")) {
                s.origin = None;
            }
            if let Some(FillDetail::Picture(p)) = &mut s.fill_detail
                && let Some(to) = names.get(&p.media)
            {
                p.media = to.clone();
            }
            if let ShapeKind::Picture(p) = &mut s.kind
                && let Some(to) = names.get(&p.media)
            {
                p.media = to.clone();
            }
            let gone = |l: &ShapeLink| matches!(l.target, LinkTarget::Slide(_));
            if s.link.as_ref().is_some_and(gone) {
                s.link = None;
            }
        });
        s
    }

    /// The operations that take one difference from `theirs`, nothing when
    /// it cannot be taken by itself or is gone.
    pub fn take_change(
        &mut self,
        theirs: &Presentation,
        (ours_on, theirs_on): (SlideId, SlideId),
        change: &ShapeChange,
    ) -> Vec<SlideOp> {
        let Some(from) = theirs.slide(theirs_on) else {
            return Vec::new();
        };
        if change.kind == ChangeKind::Notes {
            return vec![SlideOp::SetNotes {
                slide: ours_on,
                notes: from.notes.clone(),
            }];
        }
        let slide = ours_on;
        let their = change
            .theirs
            .and_then(|id| from.shapes.iter().find(|s| s.id == id));
        let Some(on) = self.slide(slide) else {
            return Vec::new();
        };
        let index = change
            .ours
            .and_then(|id| on.shapes.iter().position(|s| s.id == id));
        let count = on.shapes.len();
        let own = index.map(|i| on.shapes[i].clone());
        match (change.kind, own, their) {
            (ChangeKind::Deleted, Some(o), _) => {
                vec![SlideOp::DeleteShape { slide, shape: o.id }]
            }
            (ChangeKind::Place, Some(o), Some(t)) => vec![SlideOp::SetTransform {
                slide,
                shape: o.id,
                transform: t
                    .transform
                    .or_else(|| theirs.shape_transform(theirs_on, t.id)),
            }],
            (ChangeKind::Text, Some(o), Some(t)) => {
                let body = with_paragraphs(o.clone(), t);
                vec![SlideOp::SetText {
                    loc: TextLoc::shape(slide, o.id),
                    body: body.text().cloned().map(Box::new),
                }]
            }
            (ChangeKind::Look, Some(o), Some(t)) if change.alone => {
                let mut new = self.adopted(theirs, t);
                let at = o.transform;
                let same =
                    theirs.shape_transform(theirs_on, t.id) == self.shape_transform(slide, o.id);
                if !same {
                    new.transform = at.or_else(|| self.shape_transform(slide, o.id));
                }
                let mut new = with_paragraphs(new, &o);
                self.renew_shape_ids(&mut new);
                // What points to it, such as an animation, stays.
                new.id = o.id;
                vec![
                    SlideOp::DeleteShape { slide, shape: o.id },
                    SlideOp::InsertShape {
                        slide,
                        index: index.unwrap_or(count),
                        shape: Box::new(new),
                    },
                ]
            }
            (ChangeKind::Added, _, Some(t)) if change.alone => {
                let mut new = self.adopted(theirs, t);
                self.renew_shape_ids(&mut new);
                let at = from.shapes.iter().position(|s| s.id == t.id);
                vec![SlideOp::InsertShape {
                    slide,
                    index: at.unwrap_or(count).min(count),
                    shape: Box::new(new),
                }]
            }
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
#[path = "compare_tests.rs"]
mod tests;
