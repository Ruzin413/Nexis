//! The design of a document: theme, cover, charts, diagrams, pages and the
//! looks of tables. The model says what and with which contents; the app
//! does it on a copy with the functions of its ribbon and hands back the
//! operations, which are proposed like any other change.

use ed_ai_client::ToolDefinition;
use ed_model::doc::{BlockId, Container, Doc};
use ed_model::doc_ops::DocOp;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Call, MAX_EDIT_BLOCKS, WordTools};
use crate::files::{TAKE_LAYOUT, take_layout};
use crate::rewrite::fresh_ids;

/// Looks at the document in one request; each is paid for in every round.
const MAX_LOOKS: usize = 4;
/// Pages shown at once.
const MAX_PAGES: usize = 4;
const MAX_ITEMS: usize = 40;

pub(super) const DESIGN_TOOLS: [&str; 5] = [
    "design_document",
    "insert_object",
    "set_page",
    "design_table",
    "look",
];

/// Asks for the tools above.
pub(super) const MORE: &str = "design_tools";

/// Whether a request is about more than words.
fn asks_for_looks(request: &str) -> bool {
    const SIGNS: [&str; 34] = [
        "design",
        "look",
        "cover",
        "theme",
        "chart",
        " graph",
        "diagram",
        "contents",
        "report",
        "page",
        "margin",
        "landscape",
        "column",
        "watermark",
        "caption",
        "icon",
        "layout",
        "beautif",
        "nice",
        "professional",
        "template",
        "brochure",
        "newsletter",
        "poster",
        "invitation",
        "डिजाइन",
        "आवरण",
        "चार्ट",
        "रेखाचित्र",
        "पृष्ठ",
        "प्रतिवेदन",
        "राम्रो",
        "निमन्त्रणा",
        "सूचना",
    ];
    // With a space in front: no paragraph is a graph.
    let request = request.to_lowercase();
    SIGNS.iter().any(|s| request.contains(s))
}

/// The names the app has for its looks, told to the model.
#[derive(Clone, Debug, Default)]
pub struct Looks {
    pub themes: Vec<String>,
    pub style_sets: Vec<String>,
    pub covers: Vec<String>,
    pub tables: Vec<String>,
    pub diagrams: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DesignTask {
    pub theme: Option<String>,
    pub style_set: Option<String>,
    /// The name of a cover, or "none" to take it out.
    pub cover: Option<String>,
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub author: Option<String>,
    pub company: Option<String>,
    pub date: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectKind {
    #[serde(alias = "table_of_contents", alias = "toc")]
    Contents,
    Chart,
    Diagram,
    Icon,
    #[serde(alias = "break")]
    PageBreak,
    SectionBreak,
    Caption,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Line {
    pub text: String,
    /// 0 is the outermost.
    pub level: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Numbers {
    pub name: String,
    pub values: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectTask {
    pub kind: ObjectKind,
    /// The block it comes after.
    pub after: u64,
    /// The words of a caption or the title of the contents.
    #[serde(default)]
    pub text: String,
    /// Of a chart: col, bar, line or pie; of a diagram its name.
    #[serde(default, rename = "type")]
    pub look: String,
    #[serde(default)]
    pub names: Vec<String>,
    #[serde(default)]
    pub series: Vec<Numbers>,
    #[serde(default)]
    pub items: Vec<Line>,
    #[serde(default)]
    pub icon: String,
    /// Of a chart, in millimetres.
    #[serde(default)]
    pub height: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PageTask {
    /// The section with this block; all without it.
    pub block: Option<u64>,
    pub paper: Option<String>,
    pub landscape: Option<bool>,
    /// Top, bottom, left and right in millimetres.
    pub margins: Option<[f64; 4]>,
    pub columns: Option<u8>,
    /// Where the page number stands: left, center or right of the footer,
    /// or none.
    pub page_numbers: Option<String>,
    /// Empty takes it out.
    pub watermark: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableTask {
    pub table: u64,
    pub design: Option<String>,
    pub total_row: Option<bool>,
    pub first_column: Option<bool>,
}

/// Paragraphs here that get a style of the other file.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Match {
    pub blocks: Vec<u64>,
    pub style: String,
}

/// The look of a file the user gave, for this document.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LayoutTask {
    /// Its number, from 1.
    pub file: usize,
    pub matches: Vec<Match>,
}

/// One thing for the app to do on a copy.
#[derive(Clone, Debug, PartialEq)]
pub enum WordTask {
    Design(DesignTask),
    Object(ObjectTask),
    Page(PageTask),
    Table(TableTask),
    Layout(LayoutTask),
}

/// What was done: the operations, and what did not fit, in words.
#[derive(Clone, Debug, Default)]
pub struct Worked {
    pub ops: Vec<DocOp>,
    pub notes: Vec<String>,
}

/// Some pages as the app sees them.
#[derive(Clone, Debug, Default)]
pub struct PagesSeen {
    /// Pages of the whole document.
    pub count: usize,
    /// What is wrong, in words that name the page; of the whole document.
    pub problems: Vec<String>,
    /// The pages asked for in one picture.
    pub picture: Option<Vec<u8>>,
}

/// The app's own functions, working on a copy. Errors are for the model.
pub trait WordHands {
    fn looks(&self) -> Looks;
    fn work(&mut self, doc: &Doc, task: &WordTask) -> Result<Worked, String>;
    fn look(&mut self, doc: &Doc, pages: &[usize], picture: bool) -> Result<PagesSeen, String>;
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LookArgs {
    #[serde(default)]
    pages: Vec<usize>,
}

/// The tools with the names the app has for its looks.
pub(super) fn definitions(looks: &Looks) -> Vec<ToolDefinition> {
    let text = json!({"type": "string"});
    let id = json!({"type": "integer"});
    let texts = json!({"type": "array", "items": {"type": "string"}});
    let one_of = |names: &[String]| json!({"type": "string", "enum": names});
    let mut covers = looks.covers.clone();
    covers.push("none".into());
    let mut types: Vec<String> = ["col", "bar", "line", "pie"].map(String::from).into();
    types.extend(looks.diagrams.iter().cloned());
    vec![
        ToolDefinition::function(
            "design_document",
            "Colors and fonts of the whole document, the look of its titles, and a cover page with these texts, all in one call.",
            json!({"type": "object", "properties": {
                "theme": one_of(&looks.themes), "style_set": one_of(&looks.style_sets),
                "cover": one_of(&covers), "title": text, "subtitle": text, "author": text,
                "company": text, "date": text}}),
        ),
        ToolDefinition::function(
            "insert_object",
            "Put something after a block. contents: a table of contents from the headings; it stays right by itself, and a short one needs no page of its own. chart: text is its title, type col, bar, line or pie, names, series. diagram: type is its name, items. icon: one word for it. caption: text, for the picture or table that the block is.",
            json!({"type": "object", "properties": {
                "kind": {"type": "string", "enum": ["contents", "chart", "diagram", "icon", "page_break", "section_break", "caption"]},
                "after": id, "text": text,
                "type": {"type": "string", "enum": types},
                "names": texts,
                "series": {"type": "array", "items": {"type": "object", "properties": {
                    "name": text, "values": {"type": "array", "items": {"type": "number"}}}}},
                "items": {"type": "array", "items": {"type": "object", "properties": {
                    "text": text, "level": {"type": "integer"}}}},
                "icon": text, "height": {"type": "number", "description": "Of a chart in mm. Default: 80, or less when it fits the page then."}}, "required": ["kind", "after"]}),
        ),
        ToolDefinition::function(
            "set_page",
            "Paper, margins, columns, page numbers and watermark, of all or of the section with a block.",
            json!({"type": "object", "properties": {
                "block": id,
                "paper": {"type": "string", "enum": ["a3", "a4", "a5", "letter", "legal"]},
                "landscape": {"type": "boolean"},
                "margins": {"type": "array", "items": {"type": "number"}, "description": "Top, bottom, left, right in mm."},
                "columns": {"type": "integer"},
                "page_numbers": {"type": "string", "enum": ["left", "center", "right", "none"]},
                "watermark": text}}),
        ),
        ToolDefinition::function(
            "design_table",
            "Give a table a look.",
            json!({"type": "object", "properties": {
                "table": id, "design": one_of(&looks.tables),
                "total_row": {"type": "boolean"}, "first_column": {"type": "boolean"}},
                "required": ["table"]}),
        ),
        ToolDefinition::function(
            "look",
            "See pages with your proposals, and what is wrong in the whole document. Default: the first ones.",
            json!({"type": "object", "properties": {
                "pages": {"type": "array", "items": {"type": "integer"}}}}),
        ),
    ]
}

pub(super) fn layout_definition(files: usize) -> ToolDefinition {
    take_layout(
        files,
        "Theme, styles, paper and margins, header and footer without their words, lists and tables come from it; headings and text here get the styles of the same name, and headings that are only bold or large are found.",
        json!({
            "type": "array",
            "description": "Only when names do not tell which paragraph here is what there: blocks of this document and the style of the other file they get, such as its Title, Date or Signature.",
            "items": {"type": "object", "properties": {
                "blocks": {"type": "array", "items": {"type": "integer"}},
                "style": {"type": "string"}}, "required": ["blocks", "style"]},
        }),
    )
}

fn short(text: &str) -> String {
    text.chars().take(40).collect()
}

impl WordTask {
    /// What the card says.
    fn label(&self) -> String {
        match self {
            WordTask::Design(t) => {
                let cover = t.cover.as_deref().filter(|c| *c != "none");
                let parts = [
                    t.theme.as_ref().map(|n| format!("theme {n}")),
                    t.style_set.as_ref().map(|n| format!("titles {n}")),
                    cover.map(|n| format!("cover page {n}")),
                ];
                let parts: Vec<String> = parts.into_iter().flatten().collect();
                match parts.is_empty() {
                    true => "Design the document".into(),
                    false => format!("Design the document: {}", parts.join(", ")),
                }
            }
            WordTask::Object(t) => match t.kind {
                ObjectKind::Contents => "Insert a table of contents".into(),
                ObjectKind::Chart => "Insert a chart".into(),
                ObjectKind::Diagram => format!("Insert a diagram: {}", short(&t.look)),
                ObjectKind::Icon => format!("Insert an icon: {}", short(&t.icon)),
                ObjectKind::PageBreak => "Insert a page break".into(),
                ObjectKind::SectionBreak => "Insert a section break".into(),
                ObjectKind::Caption => format!("Insert a caption: {}", short(&t.text)),
            },
            WordTask::Page(_) => "Set up the pages".into(),
            WordTask::Table(_) => "Give a table a look".into(),
            WordTask::Layout(_) => "Take over the layout of the other file".into(),
        }
    }

    /// What is missing or beyond all measure, before the app gets it.
    fn check(&self) -> Result<(), String> {
        match self {
            WordTask::Design(t) if *t == DesignTask::default() => {
                Err("Give at least one of theme, style_set and cover.".into())
            }
            WordTask::Page(t) if (PageTask { block: None, ..t.clone() }) == PageTask::default() => {
                Err("Give at least one of paper, landscape, margins, columns, page_numbers and watermark.".into())
            }
            WordTask::Page(t) if t.margins.is_some_and(|m| m.iter().any(|m| !(0.0..=150.0).contains(m))) => {
                Err("margins are millimetres: top, bottom, left, right, each 0 to 150.".into())
            }
            WordTask::Page(t) if t.columns.is_some_and(|c| !(1..=4).contains(&c)) => {
                Err("columns is 1 to 4.".into())
            }
            WordTask::Object(t) => t.check(),
            WordTask::Layout(t) if t.matches.iter().map(|m| m.blocks.len()).sum::<usize>() > MAX_EDIT_BLOCKS => {
                Err(format!("Name at most {MAX_EDIT_BLOCKS} blocks in matches. Those that are left keep their style, which gets the new look."))
            }
            _ => Ok(()),
        }
    }
}

impl ObjectTask {
    fn check(&self) -> Result<(), String> {
        let few = |n: usize| (1..=MAX_ITEMS).contains(&n);
        match self.kind {
            ObjectKind::Chart if self.height.is_some_and(|h| !(30.0..=220.0).contains(&h)) => {
                return Err("The height of a chart is 30 to 220 mm.".into());
            }
            ObjectKind::Chart => {
                let numbers = |s: &Numbers| {
                    s.values.len() == self.names.len() && s.values.iter().all(|v| v.is_finite())
                };
                if !few(self.names.len())
                    || !(1..=8).contains(&self.series.len())
                    || !self.series.iter().all(numbers)
                {
                    return Err(r#"A chart needs names and series with one value for each name, such as {"kind": "chart", "after": 7, "type": "col", "names": ["Q1", "Q2"], "series": [{"name": "Sales", "values": [20, 24]}]}."#.into());
                }
            }
            ObjectKind::Diagram => {
                let empty = |l: &Line| l.text.trim().is_empty();
                if !few(self.items.len()) || self.items.iter().any(empty) {
                    return Err(r#"A diagram needs its items, such as {"kind": "diagram", "after": 7, "type": "process", "items": [{"text": "Ask"}, {"text": "Build"}]}."#.into());
                }
            }
            ObjectKind::Icon if self.icon.trim().is_empty() => {
                return Err("Say in icon what it shows, in one word.".into());
            }
            ObjectKind::Caption if self.text.trim().is_empty() => {
                return Err("Give the caption its text.".into());
            }
            _ => {}
        }
        Ok(())
    }
}

impl<'a> WordTools<'a> {
    /// Lends the functions of the app; `sees` when the model can see
    /// pictures.
    pub fn with_hands(mut self, hands: &'a mut dyn WordHands, sees: bool) -> Self {
        (self.hands, self.sees) = (Some(hands), sees);
        self
    }

    /// So many files were given for this chat.
    pub fn with_files(mut self, files: usize) -> Self {
        self.files = files;
        self
    }

    pub(crate) fn has_files(&self) -> bool {
        self.files > 0 && self.hands.is_some()
    }

    /// The tools of this request.
    pub fn definitions(&self) -> Vec<ToolDefinition> {
        let mut all = super::word_definitions();
        if self.has_files() {
            all.push(layout_definition(self.files));
        }
        if let Some(hands) = &self.hands {
            match self.design {
                true => all.extend(definitions(&hands.looks())),
                false => all.push(ToolDefinition::function(
                    MORE,
                    "Get the tools for the theme, titles and cover page, contents, charts, diagrams, icons, captions, breaks, paper and margins, page numbers, watermark, looks of tables, and to look at the pages.",
                    json!({"type": "object", "properties": {}}),
                )),
            }
        }
        all
    }

    /// The request speaks of the look of the document: the tools for it go
    /// along from the start. Others would pay for them in every round.
    pub fn about(mut self, request: &str) -> Self {
        self.design = asks_for_looks(request);
        self
    }

    pub(super) fn send_more(&mut self) -> Vec<ToolDefinition> {
        if !std::mem::take(&mut self.design_wanted) || self.design {
            return Vec::new();
        }
        self.design = true;
        self.hands
            .as_ref()
            .map(|h| definitions(&h.looks()))
            .unwrap_or_default()
    }

    pub(super) fn design_call(&mut self, call: Call<'_>) -> Result<Value, String> {
        let task = match call.name {
            "design_document" => WordTask::Design(call.args()?),
            "insert_object" => WordTask::Object(call.args()?),
            "set_page" => WordTask::Page(call.args()?),
            "design_table" => WordTask::Table(call.args()?),
            TAKE_LAYOUT => WordTask::Layout(call.args()?),
            _ => return self.look(call.args()?),
        };
        task.check()?;
        let named = match &task {
            WordTask::Object(t) => Some(t.after),
            WordTask::Page(t) => t.block,
            WordTask::Table(t) => Some(t.table),
            WordTask::Design(_) => None,
            WordTask::Layout(t) if !(1..=self.files).contains(&t.file) => {
                return Err(format!(
                    "There is no file {}. The user gave {}.",
                    t.file, self.files
                ));
            }
            WordTask::Layout(_) => None,
        };
        if let Some(id) = named.filter(|id| self.scratch.block(BlockId(*id)).is_none()) {
            return Err(format!(
                "There is no block with id {id}. Use ids from the latest message or tool result."
            ));
        }
        let hands = self.hands.as_mut().ok_or("This cannot be done here.")?;
        // Ids of this proposal's own, clear of any the user makes meanwhile.
        let mut copy = self.scratch.clone();
        let next = copy.new_block_id().0;
        copy.keep_ids_below(fresh_ids(next));
        let done = hands.work(&copy, &task)?;
        if done.ops.is_empty() {
            let why = match done.notes.is_empty() {
                true => "It is so already.".to_owned(),
                false => done.notes.join(" "),
            };
            return Ok(json!({"note": format!("{why} No suggestion was made.")}));
        }
        let new: Vec<BlockId> = done
            .ops
            .iter()
            .filter_map(|op| match op {
                // Not the texts of shapes.
                DocOp::InsertBlocks {
                    parent: Container::Body,
                    blocks,
                    ..
                } => Some(blocks.top.clone()),
                _ => None,
            })
            .flatten()
            .collect();
        let mut details = json!({});
        if !new.is_empty() {
            details["blocks"] = new.iter().take(20).map(|b| json!(b.0)).collect();
        }
        if !done.notes.is_empty() {
            details["notes"] = json!(done.notes);
        }
        let touched = named.map(BlockId).into_iter().chain(new).collect();
        self.propose(task.label(), done.ops, touched, details)
    }

    fn look(&mut self, args: LookArgs) -> Result<Value, String> {
        if self.looks >= MAX_LOOKS {
            return Err(format!(
                "You have looked {MAX_LOOKS} times, which is enough. Tell the user what you made."
            ));
        }
        let hands = self
            .hands
            .as_mut()
            .ok_or("Pages cannot be looked at here.")?;
        let pages: Vec<usize> = match args.pages.is_empty() {
            true => (1..=MAX_PAGES).collect(),
            false => args.pages.into_iter().take(MAX_PAGES).collect(),
        };
        let seen = hands.look(&self.scratch, &pages, self.sees)?;
        self.looks += 1;
        let mut out = json!({"pages": seen.count, "looks_left": MAX_LOOKS - self.looks});
        out["problems"] = match seen.problems.is_empty() {
            true => json!("none found"),
            false => json!(seen.problems),
        };
        if let Some(picture) = seen.picture.filter(|_| self.sees) {
            let shown: Vec<usize> = pages
                .into_iter()
                .filter(|p| (1..=seen.count).contains(p))
                .collect();
            out["picture"] = json!({"shows_pages": shown});
            self.pictures.push(picture);
        }
        Ok(out)
    }
}
