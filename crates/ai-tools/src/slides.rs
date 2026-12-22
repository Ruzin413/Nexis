//! Presentation tools: reading slides, and edits that become suggestions.
//!
//! Slides and shapes are addressed by the presentation's own ids. One
//! request works on a copy with its own proposals applied.

use std::collections::HashSet;

use ed_ai_client::{ToolCall, ToolDefinition, ToolExecutor};
use ed_model::doc::{CharFormat, OBJECT, RichText};
use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    LayoutId, PlaceholderKind, Presentation, Shape, ShapeId, ShapeKind, SlideId, SlidePara,
    TextBody, TextLoc, slide_char,
};
use ed_model::suggest::{SuggestError, Suggestions};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::rewrite::{
    apply_edits, checked_text, format_for, fresh_ids, occurrences, replace_found, rewrite, short,
};
use crate::tools::{NoArgs, Proposal, object, parse_args};
use crate::word::FindTextArgs;

/// Most characters of text in one `read_slide` answer.
pub const MAX_SLIDE_CHARS: usize = 20_000;
/// Most paragraphs one shape takes.
pub const MAX_SHAPE_PARAGRAPHS: usize = 100;
const MAX_OUTLINE_SLIDES: usize = 200;
const MAX_MATCHES: usize = 50;
const MAX_LAYOUTS: usize = 60;
const PREVIEW_CHARS: usize = 80;

const NOT_ACCEPTED: &str = "Proposed only: the user has not accepted it yet, and the presentation is unchanged until they do. Later tools in this request see it, marked as proposed.";

/// The tools, in the order they are offered.
pub const SLIDE_TOOL_NAMES: [&str; 7] = [
    "get_outline",
    "read_slide",
    "find",
    "add_slide",
    "set_text",
    "replace_text",
    "delete_slide",
];

/// The tools of one request: a scratch copy of the presentation and the
/// list the proposals go into.
pub struct SlideTools<'a> {
    scratch: Presentation,
    suggestions: &'a mut Suggestions<Presentation>,
    author: String,
    touched: HashSet<SlideId>,
    proposals: Vec<Proposal>,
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
        }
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
        let args: Value = if arguments.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(arguments)
                .map_err(|_| format!("The arguments for {name} were not valid JSON."))?
        };
        match name {
            "get_outline" => {
                let _: NoArgs = parse_args(name, args)?;
                Ok(self.outline())
            }
            "read_slide" => self.read_slide(parse_args(name, args)?),
            "find" => self.find(parse_args(name, args)?),
            "add_slide" => self.add_slide(parse_args(name, args)?),
            "set_text" => self.set_text(parse_args(name, args)?),
            "replace_text" => self.replace_text(parse_args(name, args)?),
            "delete_slide" => self.delete_slide(parse_args(name, args)?),
            _ => Err(format!(
                "There is no tool named '{name}'. The tools are: {}.",
                SLIDE_TOOL_NAMES.join(", ")
            )),
        }
    }

    // -----------------------------------------------------------------------
    // Reading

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
                json!({"id": id.0, "name": short(&l.name, PREVIEW_CHARS), "places": places})
            })
            .collect();
        let mut out = json!({"slides": slides, "layouts": layouts});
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
        let id = SlideId(id);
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
        let pres = &self.scratch;
        let slide = pres.slide(id).ok_or("There is no such slide.")?;
        let mut left = MAX_SLIDE_CHARS;
        let shapes: Vec<Value> = slide
            .shapes
            .iter()
            .take(200)
            .map(|s| shape_json(s, &mut left))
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
            out["speaker_notes"] = json!(notes.chars().take(4_000).collect::<String>());
        }
        if left == 0 {
            out["note"] = json!(
                "The slide holds more text than can be shown. Change words in it with replace_text."
            );
        }
        Ok(out)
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
        op: SlideOp,
        touched: Option<SlideId>,
        details: Value,
    ) -> Result<Value, String> {
        let id = self
            .suggestions
            .propose(
                &mut self.scratch,
                label.clone(),
                self.author.clone(),
                vec![op.clone()],
            )
            .map_err(|error| match error {
                SuggestError::Failed { error, .. } => {
                    format!("The presentation does not allow this: {error}.")
                }
                other => other.to_string(),
            })?;
        if let Err(error) = self.scratch.apply(&op) {
            // Not expected: `propose` just applied the same operation.
            self.suggestions.reject(id);
            return Err(format!("The presentation does not allow this: {error}."));
        }
        self.touched.extend(touched);
        self.proposals.push(Proposal {
            id,
            label: label.clone(),
        });
        let mut out = json!({"proposed": label, "suggestion": id.0, "status": NOT_ACCEPTED});
        if let (Value::Object(out), Value::Object(details)) = (&mut out, details) {
            out.extend(details);
        }
        Ok(out)
    }

    fn add_slide(&mut self, args: AddSlideArgs) -> Result<Value, String> {
        let layout = self.layout(&args.layout)?;
        let count = self.scratch.slide_ids().len();
        let index = match args.after {
            Some(0) => 0,
            Some(id) => self.slide_number(id)?.1,
            None => count,
        };
        let op = self
            .scratch
            .add_slide(layout, index)
            .map_err(|e| format!("The slide cannot be added: {e}."))?;
        let SlideOp::InsertSlide {
            index,
            section,
            mut slide,
            ..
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
        if let Some(title) = &args.title {
            let shape =
                slide.shapes.iter_mut().find(|s| is_title(s)).ok_or(
                    "This layout has no title. Leave title out, or choose another layout.",
                )?;
            fill(shape, &[NewPara::Text(title.clone())])?;
        }
        let mut places = slide.shapes.iter_mut().filter(|s| takes_text(s));
        let room = "This layout has fewer places for text than content has entries. See the places of each layout in get_outline.";
        for text in &args.content {
            fill(places.next().ok_or(room)?, text)?;
        }
        let shapes: Vec<Value> = slide
            .shapes
            .iter()
            .map(|s| json!({"shape": s.id.0, "place": place_name(s)}))
            .collect();
        let name = slide.title().map(|t| short(&t, 40)).unwrap_or_default();
        let label = if name.is_empty() {
            format!("Add slide {}", index + 1)
        } else {
            format!("Add slide {} \u{201c}{name}\u{201d}", index + 1)
        };
        let op = SlideOp::InsertSlide {
            index,
            section,
            id,
            slide,
        };
        self.propose(
            label,
            op,
            Some(id),
            json!({"slide": id.0, "shapes": shapes}),
        )
    }

    /// A layout by id or by name.
    fn layout(&self, wanted: &LayoutArg) -> Result<LayoutId, String> {
        let pres = &self.scratch;
        let found = match wanted {
            LayoutArg::Id(id) => Some(LayoutId(*id)).filter(|id| pres.layouts.contains_key(id)),
            LayoutArg::Name(name) => pres
                .layouts
                .iter()
                .find(|(_, l)| l.name.trim().eq_ignore_ascii_case(name.trim()))
                .map(|(id, _)| *id),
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
        let op = SlideOp::SetText {
            loc,
            body: Some(Box::new(new)),
        };
        self.propose(label, op, Some(loc.slide), json!({}))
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
        self.propose(label, SlideOp::DeleteSlide { id }, None, json!({}))
    }
}

impl ToolExecutor for SlideTools<'_> {
    fn execute(&mut self, call: &ToolCall) -> Result<String, String> {
        self.call(&call.function.name, &call.function.arguments)
            .map(|v| v.to_string())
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
        let (text, level) = match p {
            NewPara::Text(t) => (t, None),
            NewPara::Level(LevelText { text, level }) => (text, *level),
        };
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

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct LevelText {
    text: String,
    level: Option<u8>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum LayoutArg {
    Id(u64),
    Name(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddSlideArgs {
    layout: LayoutArg,
    after: Option<u64>,
    title: Option<String>,
    #[serde(default)]
    content: Vec<Vec<NewPara>>,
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

/// The tool definitions sent with every request about a presentation.
pub fn slide_definitions() -> Vec<ToolDefinition> {
    let edit = " Only proposes the change: the user reviews it and accepts or rejects it.";
    let slide = json!({"type": "integer", "description": "Id of the slide, from get_outline. Not its number."});
    let shape = json!({"type": "integer", "description": "Id of the shape, from read_slide."});
    let row =
        json!({"type": "integer", "minimum": 1, "description": "For a table: the row, from 1."});
    let column =
        json!({"type": "integer", "minimum": 1, "description": "For a table: the column, from 1."});
    let paragraphs = json!({
        "type": "array",
        "maxItems": MAX_SHAPE_PARAGRAPHS,
        "description": "One entry per paragraph or bullet. Plain text, no Markdown and no bullet characters.",
        "items": {
            "type": "object",
            "properties": {
                "text": {"type": "string"},
                "level": {"type": "integer", "minimum": 0, "maximum": 8, "description": "Indent level. Default: as it was, or 0."},
            },
            "required": ["text"],
            "additionalProperties": false,
        },
    });
    vec![
        ToolDefinition::function(
            "get_outline",
            "The slides in order with ids and titles, and the layouts for new slides with their places for text.",
            object(json!({}), &[]),
        ),
        ToolDefinition::function(
            "read_slide",
            "Read one slide: its shapes with ids, texts and tables, and the speaker notes.",
            object(json!({"slide": slide}), &["slide"]),
        ),
        ToolDefinition::function(
            "find",
            format!(
                "Find shapes and table cells that contain some text. Lists at most {MAX_MATCHES}."
            ),
            object(
                json!({
                    "query": {"type": "string", "description": "Text to look for."},
                    "match_case": {"type": "boolean", "description": "Default false."},
                }),
                &["query"],
            ),
        ),
        ToolDefinition::function(
            "add_slide",
            format!("Add a slide from a layout, with its title and text filled in.{edit}"),
            object(
                json!({
                    "layout": {"type": "integer", "description": "Id of a layout from get_outline."},
                    "after": {"type": "integer", "description": "Id of the slide it follows; 0 for the start. Default: the end."},
                    "title": {"type": "string"},
                    "content": {"type": "array", "description": "Text for the layout's other text places, in order: one list of paragraphs per place.", "items": paragraphs},
                }),
                &["layout"],
            ),
        ),
        ToolDefinition::function(
            "set_text",
            format!(
                "Set the whole text of a shape or table cell. Words that stay the same keep their formatting.{edit}"
            ),
            object(
                json!({"slide": slide, "shape": shape, "paragraphs": paragraphs, "row": row, "column": column}),
                &["slide", "shape", "paragraphs"],
            ),
        ),
        ToolDefinition::function(
            "replace_text",
            format!("Replace some words in a shape or table cell.{edit}"),
            object(
                json!({
                    "slide": slide,
                    "shape": shape,
                    "find": {"type": "string", "description": "The exact words to replace. They must occur once, unless all is true."},
                    "text": {"type": "string", "description": "The new words."},
                    "all": {"type": "boolean", "description": "Replace every occurrence. Default false."},
                    "row": row,
                    "column": column,
                }),
                &["slide", "shape", "find", "text"],
            ),
        ),
        ToolDefinition::function(
            "delete_slide",
            format!("Delete a slide.{edit}"),
            object(json!({"slide": slide}), &["slide"]),
        ),
    ]
}
