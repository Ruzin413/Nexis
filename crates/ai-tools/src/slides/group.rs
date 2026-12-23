//! What one answer proposed, put together for the user: the design of all
//! slides, and one entry for each slide, however many calls it took.

use ed_model::history::Document;
use ed_model::slide_ops::{SlideOp, SlideTarget};
use ed_model::slides::{Presentation, SlideId};
use ed_model::suggest::{Inspect, Suggestion, Suggestions};

use crate::rewrite::short;

/// Slides shown for a change of the design.
const SHOWN: usize = 4;

#[derive(Clone, Copy, PartialEq)]
enum About {
    Design,
    Slide(SlideId),
    /// The order of slides, one for each suggestion.
    Order(usize),
}

struct Group {
    about: About,
    labels: Vec<String>,
    author: String,
    ops: Vec<SlideOp>,
}

/// The slide an operation belongs to; `None` for one about several.
fn slide_of(pres: &Presentation, op: &SlideOp) -> Option<SlideId> {
    if let SlideOp::InsertSlide { id, .. } = op {
        return Some(*id);
    }
    match pres.targets(op).first()? {
        SlideTarget::Slide(id) | SlideTarget::ShapeOrder(id) | SlideTarget::Shape(id, _) => {
            Some(*id)
        }
        SlideTarget::Order => None,
    }
}

fn is_design(op: &SlideOp) -> bool {
    matches!(op, SlideOp::SetPages(_) | SlideOp::SetTheme { .. })
}

/// The presentation after everything in the list.
fn after(pres: &Presentation, list: &Suggestions<Presentation>) -> Option<Presentation> {
    let mut out = pres.clone();
    for p in list.iter().flat_map(|s| s.ops()) {
        out.apply(&p.op).ok()?;
    }
    Some(out)
}

/// The same changes with one suggestion for the design and one for each
/// slide. Where the changes cannot be parted so, they are one suggestion.
/// `pres` is the presentation they were made for.
pub fn by_slide(pres: &Presentation, list: Suggestions<Presentation>) -> Suggestions<Presentation> {
    if list.len() < 2 {
        return list;
    }
    let Some(end) = after(pres, &list) else {
        return list;
    };
    let mut groups: Vec<Group> = Vec::new();
    let mut whole: Vec<SlideOp> = Vec::new();
    for (n, s) in list.iter().enumerate() {
        let design = s.ops().iter().any(|p| is_design(&p.op));
        // Within a suggestion, an order goes with what stands before it.
        let mut now = None;
        for p in s.ops() {
            whole.push(p.op.clone());
            let about = match slide_of(pres, &p.op) {
                _ if design => About::Design,
                Some(id) => About::Slide(id),
                None => now.unwrap_or(About::Order(n)),
            };
            now = Some(about);
            let at = groups.iter().position(|g| g.about == about);
            let at = at.unwrap_or_else(|| {
                groups.push(Group {
                    about,
                    labels: Vec::new(),
                    author: s.author().to_owned(),
                    ops: Vec::new(),
                });
                groups.len() - 1
            });
            let group = &mut groups[at];
            group.ops.push(p.op.clone());
            if group.labels.last().is_none_or(|l| l != s.label()) {
                group.labels.push(s.label().to_owned());
            }
        }
    }
    groups.sort_by_key(|g| g.about != About::Design);

    let mut out = Suggestions::new();
    let mut doc = pres.clone();
    let parted = groups.into_iter().all(|g| {
        let label = label(&end, pres, &g);
        let made = out.propose(&mut doc, label, g.author, g.ops.clone());
        made.is_ok() && g.ops.iter().all(|op| doc.apply(op).is_ok())
    });
    if parted && doc == end {
        return out;
    }
    let author = list.iter().next().map_or("", Suggestion::author).to_owned();
    let label = format!("{} changes that belong together", list.len());
    let mut one = Suggestions::new();
    match one.propose(&mut pres.clone(), label, author, whole) {
        Ok(_) => one,
        Err(_) => list,
    }
}

fn label(end: &Presentation, before: &Presentation, g: &Group) -> String {
    // "Add 3 slides" is no name for one of them.
    let new = |id: &SlideId| before.slide(*id).is_none() && end.slide(*id).is_some();
    let is_new = matches!(&g.about, About::Slide(id) if new(id));
    if let [only] = g.labels.as_slice()
        && !is_new
    {
        return only.clone();
    }
    let count = g.labels.len();
    let id = match g.about {
        About::Design => return "The design all slides follow".into(),
        About::Order(_) => return "Move slides".into(),
        About::Slide(id) => id,
    };
    let title = end.slide(id).and_then(|s| s.title());
    let title = title.map(|t| short(&t, 40)).filter(|t| !t.is_empty());
    let title = title.map_or(String::new(), |t| format!(" \u{201c}{t}\u{201d}"));
    match (before.slide_index(id), end.slide_index(id)) {
        (None, Some(i)) => format!("Add slide {}{title}", i + 1),
        (Some(i), _) => format!("Slide {}{title}: {count} changes", i + 1),
        (None, None) => format!("{count} changes to a slide"),
    }
}

/// The slides to show for a suggestion, of those in `pres`.
pub fn slides_of(pres: &Presentation, s: &Suggestion<Presentation>) -> Vec<SlideId> {
    let ops = s.ops().iter().map(|p| &p.op);
    if ops.clone().any(is_design) {
        return pres.slide_ids().iter().copied().take(SHOWN).collect();
    }
    let mut out: Vec<SlideId> = Vec::new();
    for id in ops.filter_map(|op| slide_of(pres, op)) {
        if pres.slide(id).is_some() && !out.contains(&id) && out.len() < SHOWN {
            out.push(id);
        }
    }
    out
}
