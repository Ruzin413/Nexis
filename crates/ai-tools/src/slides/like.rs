//! The look of another file for the slides: its master, layouts, background,
//! colors and fonts. The words stay; the app does the copying.

use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::SlideId;
use serde::Deserialize;
use serde_json::{Value, json};

use super::SlideTools;
use crate::rewrite::fresh_ids;

/// What gives slides the look of a file.
#[derive(Clone, Debug, Default)]
pub struct Dressed {
    pub ops: Vec<SlideOp>,
    /// What could not be taken over, in words.
    pub note: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SlideMatch {
    slides: Vec<u64>,
    layout: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LikeArgs {
    file: usize,
    #[serde(default)]
    matches: Vec<SlideMatch>,
}

/// Slides of one call that are named for a layout.
const MOST_SLIDES: usize = 500;

pub(super) fn matches_schema() -> Value {
    json!({
        "type": "array",
        "description": "Only for slides that need another layout of the other file than the one of the same name or kind.",
        "items": {"type": "object", "properties": {
            "slides": {"type": "array", "items": {"type": "integer"}, "description": "Ids of slides here."},
            "layout": {"type": "string", "description": "Name of a layout of the other file."}},
            "required": ["slides", "layout"]},
    })
}

impl SlideTools<'_> {
    pub(super) fn take_layout(&mut self, args: LikeArgs) -> Result<Value, String> {
        let shelf = self.shelf.ok_or("This cannot be done here.")?;
        if !(1..=self.files).contains(&args.file) {
            return Err(format!(
                "There is no file {}. The user gave {}.",
                args.file, self.files
            ));
        }
        let named: usize = args.matches.iter().map(|m| m.slides.len()).sum();
        if named > MOST_SLIDES {
            return Err(format!("Name at most {MOST_SLIDES} slides in matches."));
        }
        let mut copy = self.scratch.clone();
        let next = copy.new_shape_id().0;
        copy.keep_ids_below(fresh_ids(next));
        let Dressed { mut ops, note } = shelf.dress_like(args.file, &mut copy)?;
        // Pictures are no edit: they are there before the operations.
        self.scratch.media = copy.media.clone();
        let mut not_found = Vec::new();
        if !args.matches.is_empty() {
            for op in &ops {
                copy.apply(op).map_err(|e| e.to_string())?;
            }
        }
        for m in &args.matches {
            let wanted = m.layout.trim().to_lowercase();
            let layout = copy.layouts.iter();
            let layout = layout
                .filter(|l| l.1.name.trim().to_lowercase() == wanted)
                .map(|l| *l.0)
                .next();
            let Some(layout) = layout else {
                not_found.push(format!("the layout {}", m.layout.trim()));
                continue;
            };
            for id in &m.slides {
                match copy.moving_ops(SlideId(*id), layout) {
                    Ok(moved) => {
                        for op in moved {
                            copy.apply(&op).map_err(|e| e.to_string())?;
                            ops.push(op);
                        }
                    }
                    Err(_) => not_found.push(format!("slide {id}")),
                }
            }
        }
        if ops.is_empty() {
            return Ok(json!({"note": "It looks so already. No suggestion was made."}));
        }
        let label = "Take over the layout of the other file".to_owned();
        let mut out = self.propose(label, ops, Vec::new(), json!({}))?;
        self.dressed = true;
        let outline = self.outline();
        out["layouts"] = outline["layouts"].clone();
        out["note"] = json!(
            "The slides have this look now, and their text is kept. Do not draw or set colors over it."
        );
        if let Some(note) = note {
            out["tell_the_user"] = json!(note);
        }
        if !not_found.is_empty() {
            out["not_found"] = json!(not_found);
        }
        Ok(out)
    }
}
