//! Presentation tools: reading slides, and edits that become suggestions.
//!
//! Slides and shapes are addressed by the presentation's own ids. One
//! request works on a copy with its own proposals applied.

mod draw;
mod group;
mod layouts;
mod like;
mod look;
mod pages;
mod path;
mod shapes;
mod templates;
mod words;

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use ed_ai_client::{ToolCall, ToolDefinition, ToolExecutor};
use ed_model::doc::{CharFormat, OBJECT, RichText};
use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Layout, LayoutId, PlaceholderKind, Presentation, Shape, ShapeId, ShapeKind, SlideId, SlidePara,
    TextBody, TextLoc, slide_char,
};
use ed_model::suggest::{SuggestError, Suggestions};
use ed_slides::slot::is_empty_place;
use ed_slides::template::{self, Block};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::args::{Call, plain, tool_name};
use crate::content::SMALL_CHARS;
use crate::files::{TAKE_LAYOUT, take_layout};
use crate::prompt::FileView;
use crate::rewrite::{
    SHOWN_CHARS, apply_edits, checked_text, format_for, fresh_ids, occurrences, replace_found,
    rewrite, short,
};
use crate::tools::{NoArgs, Proposal};
use crate::word::{FindTextArgs, MAX_CHANGES, listed};

pub use group::{by_slide, slides_of};
pub use like::Dressed;
pub use look::{MAX_SHOWN, Seen, SlideEyes};
pub use templates::{TemplateAbout, TemplateShelf};

/// Most characters of text in one `read_slide` answer.
pub const MAX_SLIDE_CHARS: usize = 20_000;
/// Most paragraphs one shape takes.
pub const MAX_SHAPE_PARAGRAPHS: usize = 100;
/// Most slides one `add_slide` call makes.
pub const MAX_NEW_SLIDES: usize = 60;
/// A presentation with more shapes is not sent whole.
const SMALL_SHAPES: usize = 300;
const MAX_OUTLINE_SLIDES: usize = 200;
const MAX_MATCHES: usize = 50;
const MAX_LAYOUTS: usize = 60;
const PREVIEW_CHARS: usize = 80;

const NOT_ACCEPTED: &str = "Proposed only: the user has not accepted it yet, and the presentation is unchanged until they do. Later tools in this request see it, marked as proposed.";

/// The tools, in the order they are offered.
pub const SLIDE_TOOL_NAMES: [&str; 21] = [
    "get_outline",
    "read_slide",
    "find",
    "add_slide",
    "set_text",
    "replace_text",
    "delete_slide",
    "add_shapes",
    "change_shapes",
    "format_text",
    "edit_slides",
    "move_slides",
    "set_theme",
    "draw",
    "set_background",
    "design_layouts",
    "look",
    "list_templates",
    "use_template",
    "save_template",
    "design_tools",
];

/// The tools of one request: a scratch copy of the presentation and the
/// list the proposals go into.
pub struct SlideTools<'a> {
    scratch: Presentation,
    suggestions: &'a mut Suggestions<Presentation>,
    author: String,
    touched: HashSet<SlideId>,
    proposals: Vec<Proposal>,
    /// What shows slides, and whether the model can see pictures.
    eyes: Option<&'a mut dyn SlideEyes>,
    sees: bool,
    looks: usize,
    shelf: Option<&'a dyn TemplateShelf>,
    /// How many files the user gave.
    files: usize,
    /// Whether the tools for a design were sent, and whether they should.
    design: bool,
    design_wanted: bool,
    /// Pages the model drew on, the latest last.
    worked_on: Vec<pages::Page>,
    /// Slides that were given advice on their looks, which comes once.
    advised: HashSet<SlideId>,
    /// What came last in the place of a slide that was replaced.
    replaced: HashMap<SlideId, SlideId>,
    /// The presentation was new and empty, and the words of the request.
    fresh: Option<String>,
    /// A template was used.
    dressed: bool,
    /// Places the user is asked about with the picture card.
    asked: HashSet<ShapeId>,
    /// Pictures for the answer to the call that made them.
    pictures: Vec<Vec<u8>>,
}

impl<'a> SlideTools<'a> {
    /// `pres` is the copy to work on; the caller's is never touched.
    pub fn new(
        pres: Presentation,
        suggestions: &'a mut Suggestions<Presentation>,
        author: impl Into<String>,
    ) -> Self {
        Self {
            scratch: pres,
            suggestions,
            author: author.into(),
            touched: HashSet::new(),
            proposals: Vec::new(),
            eyes: None,
            sees: false,
            looks: 0,
            shelf: None,
            files: 0,
            design: false,
            design_wanted: false,
            worked_on: Vec::new(),
            advised: HashSet::new(),
            replaced: HashMap::new(),
            fresh: None,
            dressed: false,
            asked: HashSet::new(),
            pictures: Vec::new(),
        }
    }

    /// Sends the tools for a design from the start.
    pub fn for_design(mut self) -> Self {
        (self.design, self.design_wanted) = (true, true);
        self
    }

    /// The tools to send with a request.
    pub fn definitions(&self) -> Vec<ToolDefinition> {
        let all = described().iter();
        let now = all.filter(|d| self.offered(d) && (self.design || !d.design));
        let needless = |d: &&Described| self.design && d.name == "design_tools";
        let mut all: Vec<ToolDefinition> = now.filter(|d| !needless(d)).map(definition).collect();
        if self.has_files() {
            all.push(self.layout_definition());
        }
        all
    }

    /// Whether the app can do what a tool is for.
    fn offered(&self, d: &Described) -> bool {
        match d.name.as_str() {
            "look" => self.eyes.is_some(),
            "list_templates" | "use_template" | "save_template" => self.shelf.is_some(),
            _ => true,
        }
    }

    /// So many files were given for this chat.
    pub fn with_files(mut self, files: usize) -> Self {
        self.files = files;
        self
    }

    pub(crate) fn has_files(&self) -> bool {
        self.files > 0 && self.shelf.is_some()
    }

    fn layout_definition(&self) -> ToolDefinition {
        take_layout(
            self.files,
            "Master, layouts, background, colors and fonts come from it, and every slide goes to the layout of the same name or kind.",
            like::matches_schema(),
        )
    }

    /// Lets the model find, use and keep templates.
    pub fn with_templates(mut self, shelf: &'a dyn TemplateShelf) -> Self {
        self.shelf = Some(shelf);
        self
    }

    /// What the user asks for: a new presentation without a design is told
    /// which templates fit it.
    pub fn about(mut self, request: &str) -> Self {
        if self.blank_slide().is_some() && self.is_plain() {
            self.fresh = Some(request.to_owned());
        }
        self
    }

    /// The user is asked for a picture for this place; until it comes the
    /// place is not a fault.
    pub(crate) fn picture_asked(&mut self, shape: Option<u64>) {
        self.asked.extend(shape.map(ShapeId));
    }

    /// Lets the model look at slides; `sees` when it can see pictures.
    pub fn with_eyes(mut self, eyes: &'a mut dyn SlideEyes, sees: bool) -> Self {
        (self.eyes, self.sees) = (Some(eyes), sees);
        self
    }

    /// The copy with this request's proposals applied.
    pub fn scratch(&self) -> &Presentation {
        &self.scratch
    }

    /// Suggestions made so far in this request, oldest first.
    pub fn proposals(&self) -> &[Proposal] {
        &self.proposals
    }

    /// Runs one tool. Errors are messages for the model.
    pub fn call(&mut self, name: &str, arguments: &str) -> Result<Value, String> {
        if self.has_files() && tool_name(name, &[TAKE_LAYOUT]) == TAKE_LAYOUT {
            let known = vec![self.layout_definition()];
            let call = Call::read(name, arguments, &[TAKE_LAYOUT], known)?;
            return self.take_layout(call.args()?);
        }
        let call = Call::read(name, arguments, &SLIDE_TOOL_NAMES, slide_definitions())?;
        let design = described().iter().find(|d| d.name == call.name);
        self.design_wanted |= design.is_some_and(|d| d.design);
        match call.name {
            "design_tools" => {
                let _: NoArgs = call.args()?;
                self.design_wanted = true;
                Ok(json!({"ready": "The tools for a design are there now."}))
            }
            "get_outline" => {
                let _: NoArgs = call.args()?;
                Ok(self.outline())
            }
            "read_slide" => self.read_slide(call.args()?),
            "find" => self.find(call.args()?),
            "add_slide" => self.add_slides(call.args()?),
            "set_text" => self.set_texts(call.args()?),
            "replace_text" => self.replace_texts(call.args()?),
            "delete_slide" => self.delete_slide(call.args()?),
            "add_shapes" => self.add_shapes(call.args()?),
            "change_shapes" => self.change_shapes(call.args()?),
            "format_text" => self.format_shapes(call.args()?),
            "edit_slides" => self.edit_slides(call.args()?),
            "move_slides" => self.move_slides(call.args()?),
            "set_theme" => self.set_theme(call.args()?),
            "draw" => self.draw(call.args()?),
            "set_background" => self.set_background(call.args()?),
            "design_layouts" => self.design_layouts(call.args()?),
            "look" => self.look(call.args()?),
            "list_templates" => self.list_templates(call.args()?),
            "use_template" => self.use_template(call.args()?),
            "save_template" => self.save_template(call.args()?),
            _ => Err(call.unknown(&SLIDE_TOOL_NAMES)),
        }
    }

    // -----------------------------------------------------------------------
    // Reading

    /// What the model is shown first: a small presentation whole, of a larger
    /// one the outline and the slide shown.
    pub(crate) fn first_view(&self, current: Option<SlideId>) -> FileView {
        let pres = &self.scratch;
        let ids = pres.slide_ids();
        let mut outline = self.outline();
        let shapes = ids.iter().filter_map(|id| pres.slide(*id));
        let shapes = shapes.map(|s| s.shapes.len() + 1).sum::<usize>();
        let mut left = SMALL_CHARS + 1;
        if shapes <= SMALL_SHAPES {
            let slides = ids.iter().enumerate();
            let slides = slides.filter_map(|(i, id)| self.slide_json(*id, i + 1, &mut left));
            let slides: Vec<Value> = slides.collect();
            if left > 0 {
                outline["slides"] = Value::Array(slides);
                if let Some(fitting) = self.no_design() {
                    outline["no_design_yet"] = fitting;
                }
                return FileView::Whole(outline);
            }
        }
        let mut left = SMALL_CHARS;
        if let Some(id) = current
            && let Some(index) = pres.slide_index(id)
            && let Some(slide) = self.slide_json(id, index + 1, &mut left)
        {
            outline["slide_shown"] = slide;
        }
        FileView::Outline(outline)
    }

    /// The slides with their titles, and the layouts a new slide can take.
    pub fn outline(&self) -> Value {
        let pres = &self.scratch;
        let ids = pres.slide_ids();
        let slides: Vec<Value> = ids
            .iter()
            .enumerate()
            .take(MAX_OUTLINE_SLIDES)
            .filter_map(|(i, id)| {
                let s = pres.slide(*id)?;
                let mut out = json!({
                    "id": id.0,
                    "number": i + 1,
                    "title": short(&s.title().unwrap_or_default(), PREVIEW_CHARS),
                    "shapes": s.shapes.len(),
                });
                if s.hidden {
                    out["hidden"] = json!(true);
                }
                if self.touched.contains(id) {
                    out["proposed"] = json!(true);
                }
                Some(out)
            })
            .collect();
        let layouts: Vec<Value> = pres
            .masters
            .values()
            .flat_map(|m| &m.layouts)
            .filter_map(|id| Some((id, pres.layouts.get(id)?)))
            .take(MAX_LAYOUTS)
            .map(|(id, l)| {
                let places: Vec<&str> = l.shapes.iter().filter_map(place_name).collect();
                let name = short(&l.name, PREVIEW_CHARS);
                let mut out = json!({"id": id.0, "name": name, "places": places});
                let drawings = self.drawings(pages::Page::Layout(*id));
                if !drawings.is_empty() {
                    out["drawings"] = json!(drawings);
                }
                out
            })
            .collect();
        let mut out = json!({"slides": slides, "layouts": layouts});
        let master = pages::find_page(pres, &LayoutArg::Name("master".into()));
        let drawings = master.map_or(Vec::new(), |m| self.drawings(m));
        if !drawings.is_empty() {
            out["master_drawings"] = json!(drawings);
        }
        if !pres.media.is_empty() {
            let pictures: Vec<&String> = pres.media.keys().take(MAX_LAYOUTS).collect();
            out["pictures"] = json!(pictures);
        }
        if ids.len() > MAX_OUTLINE_SLIDES {
            out["more_slides"] = json!(ids.len() - MAX_OUTLINE_SLIDES);
        }
        if !self.proposals.is_empty() {
            let labels: Vec<&str> = self.proposals.iter().map(|p| p.label.as_str()).collect();
            out["proposed_in_this_request"] = json!(labels);
            out["note"] = json!(
                "Proposals are shown as if accepted and marked as proposed; the user has not accepted them yet."
            );
        }
        out
    }

    /// Where the user is, as data for the model.
    pub fn place_json(&self, current: Option<SlideId>, shapes: &[ShapeId]) -> Value {
        let Some((id, index)) = current.and_then(|id| Some((id, self.scratch.slide_index(id)?)))
        else {
            return Value::Null;
        };
        let mut out = json!({"slide": id.0, "number": index + 1});
        let shapes: Vec<u64> = shapes
            .iter()
            .filter(|s| self.scratch.shape(id, **s).is_some())
            .take(50)
            .map(|s| s.0)
            .collect();
        if !shapes.is_empty() {
            out["selected_shapes"] = json!(shapes);
        }
        out
    }

    fn slide_number(&self, id: u64) -> Result<(SlideId, usize), String> {
        let ids = self.scratch.slide_ids();
        // Ids are far above the numbers in what models see, so a small one
        // that is no id is a number.
        let number = usize::try_from(id).unwrap_or(0);
        let id = match ids.iter().any(|i| i.0 <= ids.len() as u64) {
            false if (1..=ids.len()).contains(&number) => ids[number - 1],
            _ => SlideId(id),
        };
        self.scratch
            .slide_index(id)
            .map(|i| (id, i + 1))
            .ok_or_else(|| {
                format!(
                    "There is no slide with id {}. Use the ids from get_outline, not slide numbers.",
                    id.0
                )
            })
    }

    fn read_slide(&self, args: SlideArgs) -> Result<Value, String> {
        let (id, number) = self.slide_number(args.slide)?;
        let mut left = MAX_SLIDE_CHARS;
        let mut out = self
            .slide_json(id, number, &mut left)
            .ok_or("There is no such slide.")?;
        for shape in out["shapes"].as_array_mut().into_iter().flatten() {
            let shape_id = shape["shape"].as_u64().unwrap_or_default();
            if let Some(area) = self.area_json(id, ShapeId(shape_id)) {
                shape["area"] = area;
            }
            if let Some(t) = self.scratch.shape_transform(id, ShapeId(shape_id)) {
                shape["box"] = pages::box_json(&self.scratch, &t);
            }
        }
        if left == 0 {
            out["note"] = json!(
                "The slide holds more text than can be shown. Change words in it with replace_text."
            );
        }
        Ok(out)
    }

    /// A slide with its shapes and notes; `left` is the room for text.
    fn slide_json(&self, id: SlideId, number: usize, left: &mut usize) -> Option<Value> {
        let pres = &self.scratch;
        let slide = pres.slide(id)?;
        let shapes: Vec<Value> = slide
            .shapes
            .iter()
            .take(200)
            .map(|s| shape_json(s, left))
            .collect();
        let mut out = json!({
            "id": id.0,
            "number": number,
            "layout": pres.layouts.get(&slide.layout).map(|l| l.name.as_str()),
            "shapes": shapes,
        });
        if slide.hidden {
            out["hidden"] = json!(true);
        }
        if self.touched.contains(&id) {
            out["proposed"] = json!(true);
        }
        if let Some(notes) = slide.notes.as_deref().filter(|n| !n.trim().is_empty()) {
            let notes: String = notes.chars().take(4_000.min(*left)).collect();
            *left = left.saturating_sub(notes.chars().count());
            out["speaker_notes"] = json!(notes);
        }
        Some(out)
    }

    fn find(&self, args: FindTextArgs) -> Result<Value, String> {
        let query = args.query.trim();
        if query.is_empty() {
            return Err("query is empty. Give the words to look for.".into());
        }
        let fold = |t: &str| {
            if args.match_case {
                t.to_owned()
            } else {
                t.to_lowercase()
            }
        };
        let wanted = fold(query);
        let mut matches = Vec::new();
        let mut total = 0usize;
        for (i, id) in self.scratch.slide_ids().iter().enumerate() {
            for shape in self.scratch.slide(*id).iter().flat_map(|s| &s.shapes) {
                for (cell, body) in bodies(shape) {
                    let text = body.to_plain();
                    if occurrences(&fold(&text), &wanted).is_empty() {
                        continue;
                    }
                    total += 1;
                    if matches.len() < MAX_MATCHES {
                        let mut m = json!({"slide": id.0, "number": i + 1, "shape": shape.id.0, "text": short(&text, 200)});
                        if let Some((r, c)) = cell {
                            m["row"] = json!(r + 1);
                            m["column"] = json!(c + 1);
                        }
                        matches.push(m);
                    }
                }
            }
        }
        let mut out = json!({"matches": matches, "places": total});
        if total > MAX_MATCHES {
            out["note"] = json!(format!("Only the first {MAX_MATCHES} are listed."));
        }
        Ok(out)
    }

    // -----------------------------------------------------------------------
    // Editing: each call becomes one suggestion

    fn propose(
        &mut self,
        label: String,
        ops: Vec<SlideOp>,
        touched: Vec<SlideId>,
        details: Value,
    ) -> Result<Value, String> {
        let id = self
            .suggestions
            .propose(
                &mut self.scratch,
                label.clone(),
                self.author.clone(),
                ops.clone(),
            )
            .map_err(|error| match error {
                SuggestError::Failed { error, .. } => {
                    format!("The presentation does not allow this: {error}.")
                }
                other => other.to_string(),
            })?;
        let mut inverses = Vec::with_capacity(ops.len());
        for op in &ops {
            match self.scratch.apply(op) {
                Ok(inverse) => inverses.push(inverse),
                Err(error) => {
                    // Not expected: `propose` just applied the same operations.
                    for inverse in inverses.iter().rev() {
                        let _ = self.scratch.apply(inverse);
                    }
                    self.suggestions.reject(id);
                    return Err(format!("The presentation does not allow this: {error}."));
                }
            }
        }
        if let Some(eyes) = &mut self.eyes {
            let some = match touched.is_empty() {
                true => self.scratch.slide_ids(),
                false => touched.as_slice(),
            };
            eyes.changed(&self.scratch, &some[..some.len().min(4)]);
        }
        for id in touched {
            self.see(pages::Page::Slide(id, 0));
            self.touched.insert(id);
        }
        self.proposals.push(Proposal {
            id,
            label: label.clone(),
        });
        // In full once: it goes along with every round from then on.
        let status = match self.proposals.len() {
            1 => NOT_ACCEPTED,
            _ => "Proposed only.",
        };
        let mut out = json!({"proposed": label, "suggestion": id.0, "status": status});
        if let (Value::Object(out), Value::Object(details)) = (&mut out, details) {
            out.extend(details);
        }
        Ok(out)
    }

    fn add_slides(&mut self, mut args: AddSlidesArgs) -> Result<Value, String> {
        join_halves(&mut args.slides);
        let count = args.slides.len();
        if count == 0 || count > MAX_NEW_SLIDES {
            return Err(format!("Give 1 to {MAX_NEW_SLIDES} slides."));
        }
        let first = match args.after {
            Some(0) => 0,
            Some(id) => self.slide_number(id)?.1,
            None => self.scratch.slide_ids().len(),
        };
        // Nobody misses the empty slide a new presentation starts with.
        let blank = self.blank_slide();
        let blank = blank.filter(|b| args.slides.iter().all(|s| s.replace != Some(b.0)));
        let gone = usize::from(blank.is_some() && first > 0);
        let mut ops = Vec::new();
        let mut made = Vec::new();
        let mut titles = Vec::new();
        // The slides as they come to stand, for those that replace others.
        let mut order = self.scratch.slide_ids().to_vec();
        let mut replaced = self.replaced.clone();
        let mut next = first;
        let mut failed = Vec::new();
        let mut noted = Vec::new();
        for (i, mut new) in args.slides.into_iter().enumerate() {
            // Models that fill every field write 0 where nothing is replaced.
            new.replace = new.replace.filter(|id| *id != 0);
            // Several slides for one: the first takes its place and the
            // others follow, also when that was done in an earlier call.
            let given = new.replace.map(SlideId);
            let last = given.and_then(|id| newest(&replaced, id));
            let behind = last.and_then(|l| order.iter().position(|o| *o == l));
            let old = match (given, behind) {
                (Some(id), None) => match self.slide_number(id.0) {
                    Ok((id, _)) => Some(id),
                    Err(e) => {
                        failed.push((i + 1, e));
                        continue;
                    }
                },
                _ => None,
            };
            let (index, at) = match (old, behind) {
                (Some(old), _) => {
                    let place = order.iter().position(|o| *o == old);
                    (place.unwrap_or(next), self.slide_number(old.0)?.1 - 1)
                }
                (None, Some(place)) => (place + 1, first),
                (None, None) => (next, first),
            };
            let nothing = new.show.is_none()
                && new.content.is_empty()
                && new.title.as_deref().is_none_or(|t| t.trim().is_empty());
            // Only the notes of a slide there is.
            if nothing && let (Some(notes), Some(id)) = (&new.notes, old.or(behind.and(last))) {
                match slide_text(notes) {
                    Ok(notes) => noted.push((id, notes)),
                    Err(e) => failed.push((i + 1, e)),
                }
                continue;
            }
            if nothing && (new.notes.is_some() || new.replace.is_some()) {
                let why = match given.or(old).filter(|id| Some(*id) == self.only_blank()) {
                    Some(id) => format!(
                        "The first slide {} is still empty. Send its title and one line of content in the same entry as replace.",
                        id.0
                    ),
                    None => "It has no title, content or show. Send all fields of a slide, also those that were right before.".to_owned(),
                };
                failed.push((i + 1, why));
                continue;
            }
            // What is not said again stays as it was.
            if let Some(was) = old.and_then(|id| self.scratch.slide(id)) {
                if new.title.as_deref().is_none_or(|t| t.trim().is_empty()) {
                    new.title = was.title().filter(|t| !t.trim().is_empty());
                    new.kept = new.title.is_some();
                }
                if new.notes.is_none() {
                    new.notes.clone_from(&was.notes);
                }
            }
            // A deck of one slide needs no title page.
            new.opens = index == 0 && (count > 1 || order.len() > 1);
            let built = match new.show.is_some() {
                true => self.block_slide(new, index, at),
                false => self.new_slide(new, index, at),
            };
            // One that is wrong does not take the others with it.
            let (op, id, title, shapes, notes) = match built {
                Ok(built) => built,
                Err(e) => {
                    failed.push((i + 1, e));
                    continue;
                }
            };
            ops.push(op);
            order.insert(index, id);
            match old {
                Some(old) => {
                    ops.push(SlideOp::DeleteSlide { id: old });
                    order.retain(|o| *o != old);
                    // What was said of the old one need not be said again.
                    if self.advised.remove(&old) {
                        self.advised.insert(id);
                    }
                }
                None if index <= next => next += 1,
                None => {}
            }
            if let Some(given) = old.or(given) {
                replaced.insert(given, id);
            }
            let mut about = json!({"slide": id.0, "number": index + 1 - gone, "shapes": shapes});
            if !notes.is_empty() {
                about["notes"] = json!(notes);
            }
            made.push(about);
            titles.push((id, title));
        }
        let why = |(n, e): &(usize, String)| match count {
            1 => e.clone(),
            _ => format!("Slide {n} of the list: {e}"),
        };
        let failed: Vec<String> = failed.iter().map(why).collect();
        let count = made.len();
        let noted = match noted.is_empty() {
            true => None,
            false => Some(self.set_notes(noted)?),
        };
        if count == 0 {
            let Some(mut noted) = noted else {
                return Err(failed.join("\n"));
            };
            if !failed.is_empty() {
                noted["not_made"] = json!(failed);
            }
            return Ok(noted);
        }
        ops.extend(blank.map(|id| SlideOp::DeleteSlide { id }));
        let first = first - gone;
        let remade = replaced.len() > self.replaced.len();
        let ids = titles.iter().map(|(id, _)| *id).collect();
        let (label, details) = match titles.as_slice() {
            [(_, title)] => {
                let number = &made[0]["number"];
                let what = if remade { "Make anew" } else { "Add" };
                let label = match title.is_empty() {
                    true => format!("{what} slide {number}"),
                    false => format!("{what} slide {number} \u{201c}{title}\u{201d}"),
                };
                (label, made.remove(0))
            }
            _ if remade => (format!("Add {count} slides"), json!({"slides": made})),
            _ => (
                format!("Add {count} slides, {} to {}", first + 1, first + count),
                json!({"slides": made}),
            ),
        };
        let new: Vec<SlideId> = ids;
        let undressed = self.no_design();
        let mut out = self.propose(label, ops, new.clone(), details)?;
        self.replaced = replaced;
        if !failed.is_empty() {
            out["not_made"] = json!(failed);
            out["note"] = json!(
                "The other slides are proposed. Send only what was not made again, whole, with after for its place."
            );
        }
        if let Some(noted) = noted {
            out["notes_changed"] = noted["notes_changed"].clone();
        }
        if let Some(fitting) = undressed {
            out["no_design_yet"] = fitting;
        }
        // What a look would say, so that none is needed for it.
        self.say_problems(&new, &mut out);
        Ok(out)
    }

    /// New speaker notes for slides there are, as one suggestion.
    fn set_notes(&mut self, notes: Vec<(SlideId, String)>) -> Result<Value, String> {
        let ids: Vec<SlideId> = notes.iter().map(|(id, _)| *id).collect();
        let number = |id: &SlideId| self.scratch.slide_index(*id).map(|i| i + 1);
        let numbers: Vec<usize> = ids.iter().filter_map(number).collect();
        let names: Vec<String> = numbers.iter().map(usize::to_string).collect();
        let label = format!("Change the notes of slide {}", names.join(", "));
        let ops = notes.into_iter().map(|(slide, notes)| SlideOp::SetNotes {
            slide,
            notes: Some(notes).filter(|n| !n.trim().is_empty()),
        });
        let ops = ops.collect();
        self.propose(label, ops, ids, json!({"notes_changed": numbers}))
    }

    /// The first slide, while nothing is on it.
    fn only_blank(&self) -> Option<SlideId> {
        let first = *self.scratch.slide_ids().first()?;
        let slide = self.scratch.slide(first)?;
        let empty = |s: &Shape| s.text().is_none_or(|t| t.to_plain().trim().is_empty());
        slide.shapes.iter().all(empty).then_some(first)
    }

    /// A new deck opens with a title page: a first slide that has only a
    /// title and one line gets the layout for it, however it came there.
    /// `pres` is as after the operations before, and so it is afterwards.
    fn open_deck(&self, pres: &mut Presentation) -> Vec<SlideOp> {
        let line = |s: &Shape| {
            let text = s.text().map(TextBody::to_plain).unwrap_or_default();
            s.placeholder.is_some() && text.trim().lines().count() == 1
        };
        let opens = |pres: &Presentation| {
            let id = *pres.slide_ids().first()?;
            let slide = pres.slide(id)?;
            let names: Vec<&str> = slide.shapes.iter().filter_map(place_name).collect();
            let plain = matches!(names[..], ["title", "content" | "text"]);
            (plain && slide.shapes.iter().all(line)).then_some(id)
        };
        let new = self.fresh.is_some() && pres.slide_ids().len() > 1;
        let (Some(id), Some(layout)) = (opens(pres).filter(|_| new), self.opening_layout()) else {
            return Vec::new();
        };
        let next = pres.new_shape_id().0;
        pres.keep_ids_below(fresh_ids(next));
        let ops = pres.layout_ops(id, layout).unwrap_or_default();
        let mut trial = pres.clone();
        match ops.iter().all(|op| trial.apply(op).is_ok()) {
            true => {
                *pres = trial;
                ops
            }
            // It stays as it was, which is no fault.
            false => Vec::new(),
        }
    }

    /// The layout for the slide a presentation opens with.
    fn opening_layout(&self) -> Option<LayoutId> {
        let pres = &self.scratch;
        let mut all = pres.masters.values().flat_map(|m| &m.layouts);
        let fits = |id: &&LayoutId| {
            let shapes = pres.layouts.get(id).into_iter().flat_map(|l| &l.shapes);
            let names: Vec<&str> = shapes.filter_map(place_name).collect();
            names == ["title", "subtitle"]
        };
        all.find(fits).copied()
    }

    /// A new slide to go to `index`, with its title and places. `at` is
    /// where the slides of this call begin.
    fn new_slide(&mut self, new: NewSlide, index: usize, at: usize) -> Result<NewSlideOp, String> {
        // A title with a line below it opens a presentation.
        let line = is_line(&new.content);
        let opening = (new.opens && line).then(|| self.opening_layout());
        let layout = match &new.layout {
            Some(layout) => self.layout(layout)?,
            None => match opening.flatten() {
                Some(layout) => layout,
                None => self.usual_layout()?,
            },
        };
        let op = self
            .scratch
            .add_slide(layout, at)
            .map_err(|e| format!("The slide cannot be added: {e}."))?;
        let SlideOp::InsertSlide {
            section, mut slide, ..
        } = op
        else {
            return Err("The slide cannot be added.".into());
        };
        // Ids of this proposal's own, clear of any the user makes meanwhile.
        let id = SlideId(fresh_ids(self.scratch.new_slide_id().0));
        for (i, s) in slide.shapes.iter_mut().enumerate() {
            s.id = ShapeId(id.0 + 1 + i as u64);
        }

        let is_title = |s: &Shape| {
            s.placeholder
                .as_ref()
                .is_some_and(|p| p.kind.master_kind() == PlaceholderKind::Title)
        };
        if let Some(title) = &new.title {
            match slide.shapes.iter_mut().find(|s| is_title(s)) {
                Some(shape) => fill(shape, &[NewPara::Text(title.clone())])?,
                None if new.kept => {}
                None => {
                    return Err(
                        "This layout has no title. Leave title out, or choose another layout."
                            .into(),
                    );
                }
            }
        }
        let places = slide.shapes.iter().filter(|s| takes_text(s)).count();
        let content = by_place(new.content, places)?;
        for (shape, text) in slide
            .shapes
            .iter_mut()
            .filter(|s| takes_text(s))
            .zip(&content)
        {
            fill(shape, text)?;
        }
        if let Some(notes) = new.notes.filter(|n| !n.trim().is_empty()) {
            slide.notes = Some(slide_text(&notes)?);
        }
        let shapes = slide.shapes.iter();
        let shapes = shapes.map(|s| json!({"shape": s.id.0, "place": place_name(s)}));
        let shapes = shapes.collect();
        let title = slide.title().map(|t| short(&t, 40)).unwrap_or_default();
        let op = SlideOp::InsertSlide {
            index,
            section,
            id,
            slide,
        };
        Ok((op, id, title, shapes, Vec::new()))
    }

    /// The only slide, when nothing was put on it yet.
    fn blank_slide(&self) -> Option<SlideId> {
        let [id] = self.scratch.slide_ids() else {
            return None;
        };
        let slide = self.scratch.slide(*id)?;
        let empty = |s: &Shape| {
            let written = s.text().is_some_and(|t| !t.to_plain().trim().is_empty());
            s.placeholder.is_some() && !written && matches!(s.kind, ShapeKind::Auto(_))
        };
        let blank = slide.shapes.iter().all(empty) && slide.notes.is_none();
        (blank && !slide.shapes.is_empty()).then_some(*id)
    }

    /// A slide whose contents Nexis lays out, in the design there is.
    fn block_slide(
        &mut self,
        new: NewSlide,
        index: usize,
        at: usize,
    ) -> Result<NewSlideOp, String> {
        let mut show: Block = serde_json::from_value(new.show.unwrap_or_default())
            .map_err(|e| format!("show cannot be read: {e}. {SHOW_HELP}"))?;
        // Taken as it is, it would be an empty slide.
        if let Some(example) = show.lacks() {
            return Err(format!(
                "show has a kind but no contents. Give them in the same object, such as {example}."
            ));
        }
        let bare = show.tidy();
        let texts = by_place(new.content, 1)?;
        let mut lines = Vec::new();
        for p in texts.into_iter().flatten() {
            let (text, level) = p.parts();
            let tabs = "\t".repeat(usize::from(level.unwrap_or(0).min(8)));
            lines.push(format!("{tabs}{}", slide_text(text)?));
        }
        let mut copy = self.scratch.clone();
        // Ids of this proposal's own, clear of any the user makes meanwhile.
        let next = copy.new_slide_id().0;
        copy.keep_ids_below(fresh_ids(next));
        let after = at.checked_sub(1).and_then(|i| copy.slide_ids().get(i));
        let after = after.copied();
        let wanted = template::Slide {
            title: slide_text(&new.title.unwrap_or_default())?,
            text: lines.join("\n"),
            show: Some(show),
            notes: slide_text(&new.notes.unwrap_or_default())?,
            ..template::Slide::default()
        };
        let (op, mut notes) = template::new_slide(&mut copy, after, &wanted)
            .map_err(|e| format!("The slide cannot be made: {e}."))?;
        notes.extend(bare);
        let SlideOp::InsertSlide {
            section, id, slide, ..
        } = op
        else {
            return Err("The slide cannot be made.".into());
        };
        let title = slide.title().map(|t| short(&t, 40)).unwrap_or_default();
        let places = slide.shapes.iter().filter_map(|s| {
            let untitled = place_name(s) == Some("title") && title.trim().is_empty();
            let place = match is_empty_place(s) {
                true => "picture",
                false if untitled => "title",
                false => return None,
            };
            Some(json!({"shape": s.id.0, "place": place}))
        });
        let places = places.collect();
        let op = SlideOp::InsertSlide {
            index,
            section,
            id,
            slide,
        };
        Ok((op, id, title, places, notes))
    }

    /// The first layout with a title and one place for text, which most
    /// slides use.
    fn usual_layout(&self) -> Result<LayoutId, String> {
        let pres = &self.scratch;
        let all = || pres.masters.values().flat_map(|m| &m.layouts);
        let fits = |id: &&LayoutId| {
            let names = pres.layouts.get(id).into_iter().flat_map(|l| &l.shapes);
            let names: Vec<&str> = names.filter_map(place_name).collect();
            matches!(names[..], ["title", "content" | "text"])
        };
        let found = all().find(fits).or_else(|| all().next()).copied();
        found.ok_or_else(|| "This presentation has no layouts for new slides.".to_owned())
    }

    fn layout(&self, wanted: &LayoutArg) -> Result<LayoutId, String> {
        find_layout(&self.scratch, wanted)
    }

    /// The text body named by the arguments; an empty one for a shape that
    /// can hold text and has none.
    fn body(&self, at: &TextPlace) -> Result<(TextLoc, TextBody, usize), String> {
        let (slide, number) = self.slide_number(at.slide)?;
        let id = ShapeId(at.shape);
        let shape = self.scratch.shape(slide, id).ok_or_else(|| {
            format!(
                "Slide {number} has no shape with id {}. Use the ids from read_slide.",
                id.0
            )
        })?;
        match (&shape.kind, at.row, at.column) {
            (ShapeKind::Table(t), Some(r), Some(c)) => {
                let cell = r
                    .checked_sub(1)
                    .zip(c.checked_sub(1))
                    .and_then(|(r, c)| Some((r, c, t.cell(r, c)?)));
                let (r, c, cell) = cell.ok_or_else(|| {
                    format!(
                        "The table has {} rows and {} columns, counted from 1.",
                        t.rows.len(),
                        t.columns.len()
                    )
                })?;
                if cell.h_merge || cell.v_merge {
                    return Err(
                        "That cell is covered by a merged cell. Use the first cell of the merge."
                            .into(),
                    );
                }
                Ok((TextLoc::cell(slide, id, r, c), cell.text.clone(), number))
            }
            (ShapeKind::Table(_), ..) => {
                Err("This shape is a table: give row and column too, counted from 1.".into())
            }
            (_, Some(_), _) | (_, _, Some(_)) => {
                Err("This shape is not a table: leave row and column out.".into())
            }
            (ShapeKind::Auto(a), None, None) if !a.connector => Ok((
                TextLoc::shape(slide, id),
                a.text.clone().unwrap_or_default(),
                number,
            )),
            _ => Err("This shape cannot hold text.".into()),
        }
    }

    fn propose_text(
        &mut self,
        loc: TextLoc,
        old: &TextBody,
        new: TextBody,
        number: usize,
    ) -> Result<Value, String> {
        if *old == new {
            return Err("The text already reads so. Nothing was proposed.".into());
        }
        let before = short(&old.to_plain(), 30);
        let name = self
            .scratch
            .shape(loc.slide, loc.shape)
            .map_or("text", |s| {
                place_name(s).unwrap_or(if loc.cell.is_some() { "table" } else { "text" })
            });
        let label = if before.is_empty() {
            format!("Write {name} on slide {number}")
        } else {
            format!("Change {name} on slide {number}")
        };
        let now = json!({"reads_now": short(&new.to_plain(), SHOWN_CHARS)});
        let op = SlideOp::SetText {
            loc,
            body: Some(Box::new(new)),
        };
        self.propose(label, vec![op], vec![loc.slide], now)
    }

    /// Runs `change` for each item of a list, as in the Word tools.
    fn each<T>(
        &mut self,
        list: Vec<T>,
        mut change: impl FnMut(&mut Self, T) -> Result<Value, String>,
    ) -> Result<Value, String> {
        if list.is_empty() || list.len() > MAX_CHANGES {
            return Err(format!("Give 1 to {MAX_CHANGES} changes."));
        }
        let mut done = Vec::new();
        let mut failed = Vec::new();
        for (i, item) in list.into_iter().enumerate() {
            match change(self, item) {
                Ok(v) => done.push(v),
                Err(why) => failed.push((i + 1, why)),
            }
        }
        listed(done, failed)
    }

    fn set_texts(&mut self, args: SetTextsArgs) -> Result<Value, String> {
        self.each(args.changes, Self::set_text)
    }

    fn replace_texts(&mut self, args: ReplacesArgs) -> Result<Value, String> {
        self.each(args.changes, Self::replace_text)
    }

    fn set_text(&mut self, args: SetTextArgs) -> Result<Value, String> {
        let place = TextPlace {
            slide: args.slide,
            shape: args.shape,
            row: args.row,
            column: args.column,
        };
        let (loc, old, number) = self.body(&place)?;
        let new = with_paragraphs(&old, &args.paragraphs)?;
        self.propose_text(loc, &old, new, number)
    }

    fn replace_text(&mut self, args: ReplaceArgs) -> Result<Value, String> {
        let place = TextPlace {
            slide: args.slide,
            shape: args.shape,
            row: args.row,
            column: args.column,
        };
        let (loc, old, number) = self.body(&place)?;
        let text = slide_text(&args.text)?;
        if text.contains('\n') && !args.find.contains('\n') {
            return Err(
                "text cannot hold new line breaks. Use set_text to change the paragraphs.".into(),
            );
        }
        let counts: Vec<usize> = old
            .paragraphs
            .iter()
            .map(|p| occurrences(&p.text.text, &args.find).len())
            .collect();
        if counts.iter().sum::<usize>() > 1 && !args.all {
            return Err(format!(
                "\u{201c}{}\u{201d} occurs {} times there. Give more of the words around it, or set all to true.",
                short(&args.find, 60),
                counts.iter().sum::<usize>()
            ));
        }
        if counts.iter().all(|n| *n == 0) {
            // For its message, which says what to do.
            replace_found("", &args.find, &text, false)?;
        }
        let mut new = old.clone();
        for (p, n) in new.paragraphs.iter_mut().zip(&counts) {
            if *n > 0 {
                let edits = replace_found(&p.text.text, &args.find, &text, true)?;
                p.text = apply_edits(&p.text, &edits);
            }
        }
        self.propose_text(loc, &old, new, number)
    }

    fn delete_slide(&mut self, args: SlideArgs) -> Result<Value, String> {
        let (id, number) = self.slide_number(args.slide)?;
        if self.scratch.slide_ids().len() < 2 {
            return Err("This is the only slide. A presentation keeps at least one.".into());
        }
        let title = self
            .scratch
            .slide(id)
            .and_then(|s| s.title())
            .map(|t| short(&t, 40))
            .filter(|t| !t.is_empty());
        let label = match title {
            Some(t) => format!("Delete slide {number} \u{201c}{t}\u{201d}"),
            None => format!("Delete slide {number}"),
        };
        let mut ops = vec![SlideOp::DeleteSlide { id }];
        let mut copy = self.scratch.clone();
        if copy.apply(&ops[0]).is_ok() {
            ops.extend(self.open_deck(&mut copy));
        }
        self.propose(label, ops, Vec::new(), json!({}))
    }
}

/// Models write `{"replace": 43}` and what is to stand there as two entries.
/// They are one when the second is a title with at most a line.
fn join_halves(slides: &mut Vec<NewSlide>) {
    let mut i = 0;
    while i + 1 < slides.len() {
        let (one, two) = (&slides[i], &slides[i + 1]);
        let says = |s: &NewSlide| s.title.as_deref().is_some_and(|t| !t.trim().is_empty());
        let bare = one.replace.is_some_and(|id| id != 0)
            && !says(one)
            && one.content.is_empty()
            && one.show.is_none()
            && one.notes.is_none();
        let title = says(two)
            && two.show.is_none()
            && two.replace.is_none_or(|id| id == 0)
            && is_line(&two.content);
        if bare && title {
            let first = slides.remove(i);
            slides[i].replace = first.replace;
            slides[i].layout = slides[i].layout.take().or(first.layout);
        }
        i += 1;
    }
}

/// At most one line in one place.
fn is_line(content: &[PlaceText]) -> bool {
    match content {
        [] | [PlaceText::Para(_)] => true,
        [PlaceText::Place(p)] => p.len() < 2,
        _ => false,
    }
}

/// A layout by id or by name.
fn find_layout(pres: &Presentation, wanted: &LayoutArg) -> Result<LayoutId, String> {
    let found = match wanted {
        LayoutArg::Id(id) => Some(LayoutId(*id)).filter(|id| pres.layouts.contains_key(id)),
        LayoutArg::Name(name) => {
            let named = |(_, l): &(&LayoutId, &Layout)| plain(&l.name) == plain(name);
            let by_name = pres.layouts.iter().find(named).map(|(id, _)| *id);
            let id = || name.trim().parse().ok().map(LayoutId);
            by_name.or_else(|| id().filter(|id| pres.layouts.contains_key(id)))
        }
    };
    found.ok_or_else(|| {
        let all: Vec<String> = pres
            .layouts
            .iter()
            .take(MAX_LAYOUTS)
            .map(|(id, l)| format!("{} ({})", id.0, l.name))
            .collect();
        format!(
            "There is no such layout. The layouts are: {}.",
            all.join(", ")
        )
    })
}

impl ToolExecutor for SlideTools<'_> {
    fn execute(&mut self, call: &ToolCall) -> Result<String, String> {
        self.call(&call.function.name, &call.function.arguments)
            .map(|v| v.to_string())
    }

    fn pictures(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.pictures)
    }

    fn more_tools(&mut self) -> Vec<ToolDefinition> {
        if self.design || !self.design_wanted {
            return Vec::new();
        }
        self.design = true;
        let new = described().iter().filter(|d| d.design && self.offered(d));
        new.map(definition).collect()
    }
}

/// The text bodies of a shape: its own, or its table's cells (0-based).
fn bodies(shape: &Shape) -> Vec<(Option<(usize, usize)>, &TextBody)> {
    match &shape.kind {
        ShapeKind::Auto(a) => a.text.iter().map(|t| (None, t)).collect(),
        ShapeKind::Table(t) => t
            .rows
            .iter()
            .enumerate()
            .flat_map(|(r, row)| {
                row.cells
                    .iter()
                    .enumerate()
                    .map(move |(c, cell)| (Some((r, c)), &cell.text))
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// What a placeholder is for, in words; `None` for other shapes and for
/// dates, footers and numbers.
fn place_name(shape: &Shape) -> Option<&'static str> {
    let kind = &shape.placeholder.as_ref()?.kind;
    if kind.is_footer() {
        return None;
    }
    Some(match kind {
        PlaceholderKind::Title | PlaceholderKind::CenteredTitle => "title",
        PlaceholderKind::Subtitle => "subtitle",
        PlaceholderKind::Body => "text",
        PlaceholderKind::Object => "content",
        PlaceholderKind::Picture => "picture",
        PlaceholderKind::Chart => "chart",
        PlaceholderKind::Table => "table",
        _ => "other",
    })
}

/// Whether `add_slide` puts content text into this placeholder.
fn takes_text(shape: &Shape) -> bool {
    matches!(place_name(shape), Some("subtitle" | "text" | "content"))
}

fn paras_json(body: &TextBody, left: &mut usize) -> Value {
    let mut out = Vec::new();
    for p in &body.paragraphs {
        if *left == 0 {
            break;
        }
        let text: String = p.text.text.chars().take(*left).collect();
        *left = left.saturating_sub(text.chars().count().max(1));
        out.push(match p.format.level {
            Some(level) if level > 0 => json!({"text": text, "level": level}),
            _ => json!(text),
        });
    }
    Value::Array(out)
}

fn shape_json(shape: &Shape, left: &mut usize) -> Value {
    let mut out = Map::new();
    out.insert("shape".into(), json!(shape.id.0));
    out.insert("name".into(), json!(short(&shape.name, PREVIEW_CHARS)));
    if let Some(place) = place_name(shape) {
        out.insert("place".into(), json!(place));
    }
    match &shape.kind {
        ShapeKind::Auto(a) => {
            if let Some(t) = &a.text {
                out.insert("paragraphs".into(), paras_json(t, left));
            }
        }
        ShapeKind::Table(t) => {
            let mut rows: Vec<Value> = Vec::new();
            for r in &t.rows {
                if *left == 0 {
                    break;
                }
                rows.push(r.cells.iter().map(|c| paras_json(&c.text, left)).collect());
            }
            out.insert("table_rows".into(), json!(rows));
        }
        ShapeKind::Picture(_) => {
            out.insert(
                "picture".into(),
                json!(short(&shape.description, PREVIEW_CHARS)),
            );
        }
        ShapeKind::Opaque(o) => {
            out.insert("object".into(), json!(o.kind));
        }
    }
    Value::Object(out)
}

fn slide_text(text: &str) -> Result<String, String> {
    let text = checked_text(text)?;
    match text.chars().find(|c| !slide_char(*c)) {
        Some(_) => Err("A slide cannot hold page breaks. Leave them out.".into()),
        None => Ok(text),
    }
}

/// What stands now where a slide was replaced, maybe several times.
fn newest(replaced: &HashMap<SlideId, SlideId>, id: SlideId) -> Option<SlideId> {
    let mut last = *replaced.get(&id)?;
    for _ in 0..replaced.len() {
        match replaced.get(&last) {
            Some(next) => last = *next,
            None => break,
        }
    }
    Some(last)
}

/// The content of a new slide as one list of paragraphs for each of the
/// `places` of its layout.
fn by_place(content: Vec<PlaceText>, places: usize) -> Result<Vec<Vec<NewPara>>, String> {
    let single = |p: &PlaceText| matches!(p, PlaceText::Para(_));
    if content.iter().any(single) {
        // Points without a list around them belong to the only place.
        if places != 1 || !content.iter().all(single) {
            return Err(format!(
                "content must be one list of paragraphs for each of the {places} text places of this layout: [[\"first point\", \"second point\"], ...]."
            ));
        }
        let all = content.into_iter().map(|p| match p {
            PlaceText::Para(p) => vec![p],
            PlaceText::Place(all) => all,
        });
        return Ok(vec![all.flatten().collect()]);
    }
    if places == 1 && content.len() > 1 {
        // Two lists for one place: it is meant to hold both.
        let all = content.into_iter().map(|p| match p {
            PlaceText::Para(p) => vec![p],
            PlaceText::Place(all) => all,
        });
        return Ok(vec![all.flatten().collect()]);
    }
    if content.len() > places {
        return Err(format!(
            "This layout has {places} places for text and content has {} entries: one entry is one place, with all its paragraphs. Join them, or choose another layout; get_outline lists their places.",
            content.len()
        ));
    }
    let lists = content.into_iter().map(|p| match p {
        PlaceText::Place(all) => all,
        PlaceText::Para(p) => vec![p],
    });
    Ok(lists.collect())
}

/// Puts text in an empty placeholder of a new slide.
fn fill(shape: &mut Shape, paragraphs: &[NewPara]) -> Result<(), String> {
    if let ShapeKind::Auto(a) = &mut shape.kind {
        let old = a.text.clone().unwrap_or_default();
        a.text = Some(with_paragraphs(&old, paragraphs)?);
    }
    Ok(())
}

/// `old` with these paragraphs instead. Paragraphs that stay the same are
/// kept whole; the others take their formatting, word by word, from the
/// paragraph in their place, or the last one before it.
fn with_paragraphs(old: &TextBody, new: &[NewPara]) -> Result<TextBody, String> {
    let mut wanted: Vec<(String, Option<u8>)> = Vec::new();
    for p in new {
        let (text, level) = p.parts();
        if level.is_some_and(|l| l > 8) {
            return Err("level goes from 0 to 8.".into());
        }
        wanted.push((slide_text(text)?, level));
    }
    if wanted.is_empty() {
        wanted.push((String::new(), None));
    }
    if wanted.len() > MAX_SHAPE_PARAGRAPHS {
        return Err(format!(
            "A shape takes at most {MAX_SHAPE_PARAGRAPHS} paragraphs here. Use more slides."
        ));
    }
    let a = &old.paragraphs;
    let same = |i: usize, j: usize| a[i].text.text == wanted[j].0;
    // Which old paragraph each new one continues.
    let (n, m) = (a.len(), wanted.len());
    let w = m + 1;
    let mut table = vec![0u32; (n + 1) * w];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[i * w + j] = if same(i, j) {
                table[(i + 1) * w + j + 1] + 1
            } else {
                table[(i + 1) * w + j].max(table[i * w + j + 1])
            };
        }
    }
    let mut from: Vec<Option<usize>> = vec![None; m];
    let mut dropped = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        let (i0, j0) = (i, j);
        while (i < n || j < m) && !(i < n && j < m && same(i, j)) {
            if j == m || (i < n && table[(i + 1) * w + j] >= table[i * w + j + 1]) {
                i += 1;
            } else {
                j += 1;
            }
        }
        for (k, slot) in from[j0..j].iter_mut().enumerate() {
            *slot = Some(i0 + k).filter(|x| *x < i);
        }
        dropped.extend((i0 + (j - j0)).min(i)..i);
        if i < n && j < m {
            from[j] = Some(i);
            i += 1;
            j += 1;
        }
    }
    if dropped.iter().any(|i| a[*i].text.text.contains(OBJECT)) {
        return Err("One of the paragraphs holds an object, shown as the character U+FFFC. Keep that paragraph, or use replace_text.".into());
    }
    let mut paragraphs: Vec<SlidePara> = Vec::with_capacity(m);
    let mut last = 0;
    for ((text, level), from) in wanted.into_iter().zip(from) {
        let mut p = match from {
            Some(i) => {
                last = i;
                let edits = rewrite(&a[i].text.text, &text)?;
                let mut p = a[i].clone();
                p.text = if p.text.is_empty() {
                    // An empty paragraph's look is in its mark.
                    RichText::plain(&text, p.end.clone())
                } else {
                    apply_edits(&p.text, &edits)
                };
                p
            }
            None => {
                if text.contains(OBJECT) {
                    return Err("New text cannot hold the object character U+FFFC.".into());
                }
                let base = a.get(last).cloned().unwrap_or_default();
                let format: CharFormat = if base.text.is_empty() {
                    base.end.clone()
                } else {
                    format_for(&base.text, &(0..0))
                };
                SlidePara {
                    text: RichText::plain(&text, format),
                    ..base
                }
            }
        };
        if let Some(level) = level {
            p.format.level = Some(level).filter(|l| *l > 0 || p.format.level.is_some());
        }
        paragraphs.push(p);
    }
    Ok(TextBody {
        paragraphs,
        ..old.clone()
    })
}

// ---------------------------------------------------------------------------
// Arguments and schemas

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SlideArgs {
    slide: u64,
}

struct TextPlace {
    slide: u64,
    shape: u64,
    row: Option<usize>,
    column: Option<usize>,
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum NewPara {
    Text(String),
    Level(LevelText),
}

impl NewPara {
    /// The text and its level, which tabs in front say too.
    fn parts(&self) -> (&str, Option<u8>) {
        match self {
            NewPara::Level(LevelText { text, level }) => (text, *level),
            NewPara::Text(text) => {
                let bare = text.trim_start_matches('\t');
                let tabs = text.len() - bare.len();
                let level = u8::try_from(tabs).unwrap_or(u8::MAX);
                (bare, (level > 0).then_some(level))
            }
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct LevelText {
    text: String,
    level: Option<u8>,
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum LayoutArg {
    Id(u64),
    Name(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddSlidesArgs {
    slides: Vec<NewSlide>,
    after: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewSlide {
    layout: Option<LayoutArg>,
    title: Option<String>,
    #[serde(default)]
    content: Vec<PlaceText>,
    notes: Option<String>,
    /// A [`Block`], read once the call is known to be about it.
    show: Option<Value>,
    /// The slide this one takes the place of.
    replace: Option<u64>,
    /// The title is the one of the slide it replaces.
    #[serde(skip)]
    kept: bool,
    /// The first of several, at the front.
    #[serde(skip)]
    opens: bool,
}

/// The operation for a new slide, its id and title, its places, and what
/// was made smaller or left out.
type NewSlideOp = (SlideOp, SlideId, String, Vec<Value>, Vec<String>);

/// What `show` of `add_slide` takes. Longer than others, for with it Nexis
/// does the design.
const SHOW_HELP: &str = "By kind: cards, steps, list, circle: items [{head, text, icon}]; timeline: items [{date, head, text}]; numbers: items [{value, text}]; table: rows, the header first; chart: type (col, bar, line, pie), names, series [{name, values}], source; plan: periods, tasks [{name, bars [{text, from, to}]}]; quote: text, by; picture: text.";

/// The text for one place of a layout, or one paragraph where the list of a
/// place was left out.
#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum PlaceText {
    Place(Vec<NewPara>),
    Para(NewPara),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetTextsArgs {
    changes: Vec<SetTextArgs>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplacesArgs {
    changes: Vec<ReplaceArgs>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetTextArgs {
    slide: u64,
    shape: u64,
    paragraphs: Vec<NewPara>,
    row: Option<usize>,
    column: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplaceArgs {
    slide: u64,
    shape: u64,
    find: String,
    text: String,
    #[serde(default)]
    all: bool,
    row: Option<usize>,
    column: Option<usize>,
}

/// One tool as `tools.json` describes it. What is said there goes out with
/// every round and is paid for each time: the instruction says the rest,
/// and answers to wrong calls say how to do it right.
#[derive(Deserialize)]
struct Described {
    name: String,
    description: String,
    parameters: Value,
    /// Sent only once a design is asked for.
    #[serde(default)]
    design: bool,
}

fn described() -> &'static [Described] {
    static ALL: LazyLock<Vec<Described>> = LazyLock::new(|| {
        // A test reads it.
        serde_json::from_str(include_str!("slides/tools.json")).unwrap_or_default()
    });
    &ALL
}

fn definition(d: &Described) -> ToolDefinition {
    ToolDefinition::function(&d.name, &d.description, d.parameters.clone())
}

/// Every tool for a presentation. A request gets those it needs, see
/// [`SlideTools::definitions`].
pub fn slide_definitions() -> Vec<ToolDefinition> {
    described().iter().map(definition).collect()
}

/// Whether a request is about the design, so that its tools go along at
/// once. Otherwise the model asks for them.
pub(crate) fn asks_for_design(request: &str) -> bool {
    let text = request.to_lowercase();
    let words = [
        "design",
        "draw",
        "background",
        "ornament",
        "new template",
        "\u{921}\u{93f}\u{91c}\u{93e}\u{907}\u{928}",
        "\u{92c}\u{941}\u{91f}\u{94d}\u{91f}\u{93e}",
        "\u{92a}\u{943}\u{937}\u{94d}\u{920}\u{92d}\u{942}\u{92e}\u{93f}",
    ];
    words.iter().any(|w| text.contains(w))
}
