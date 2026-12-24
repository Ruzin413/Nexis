//! One chat about a workbook, connected to [`ed_ai_client::run`].

use std::cell::RefCell;
use std::sync::atomic::AtomicBool;
use std::time::{SystemTime, UNIX_EPOCH};

use ed_ai_client::{
    ApiKey, Config, Error, Message, Role, ToolCall, ToolDefinition, ToolExecutor, Usage,
};
use ed_formula::DateTime;
use ed_model::doc::{BlockId, Doc};
use ed_model::sheet::{CellRef, Workbook};
use ed_model::slides::{Presentation, ShapeId, SlideId};
use ed_model::suggest::Suggestions;

use crate::address::{Range, range_name};
use crate::args::tool_name;
use crate::files::{GivenFile, files_message};
use crate::maker::{TEMPLATE_PROMPT, TemplateMaker};
use crate::pdf::{PDF_SYSTEM_PROMPT, PdfRequest, PdfSource, PdfTools, pdf_definitions, place_json};
use crate::prompt::{
    DocumentRule, SLIDES_SYSTEM_PROMPT, SYSTEM_PROMPT, WORD_SYSTEM_PROMPT, pdf_message,
    rules_message, slides_message, web_message, without_file, word_message, workbook_message,
};
use crate::slides::{SlideEyes, SlideTools, TemplateShelf, asks_for_design};
use crate::tools::{Proposal, SheetHands, Tools};
use crate::wishes::{self, WishPlace, Wishes};
use crate::word::{WordHands, WordSelection, WordTools};

/// Longest result of a tool, in bytes, that later requests still see.
const MAX_OLD_RESULT: usize = 600;

/// The cells the user has selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub sheet: usize,
    pub first: CellRef,
    pub last: CellRef,
}

/// One request from the user.
#[derive(Clone, Debug)]
pub struct Request {
    pub text: String,
    pub selection: Option<Selection>,
    /// The time TODAY and NOW give in proposed formulas. `None` uses UTC.
    pub now: Option<DateTime>,
}

impl Request {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            selection: None,
            now: None,
        }
    }
}

/// One request about a Word document.
#[derive(Clone, Debug)]
pub struct WordRequest {
    pub text: String,
    pub selection: Option<WordSelection>,
}

/// One request about a presentation.
#[derive(Clone, Debug)]
pub struct SlidesRequest {
    pub text: String,
    /// The slide shown, and the shapes selected on it.
    pub slide: Option<SlideId>,
    pub shapes: Vec<ShapeId>,
}

/// What the app does for a request about a presentation. Without a part of
/// it the model does not get the tools for that.
#[derive(Default)]
pub struct SlideHelp<'h> {
    /// Draws and checks slides, so that the model can look at them.
    pub eyes: Option<&'h mut dyn SlideEyes>,
    pub templates: Option<&'h dyn TemplateShelf>,
}

/// What happens during a request, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum SessionEvent {
    /// A piece of the model's answer.
    Text(String),
    /// The model asked for a tool, which runs next. See
    /// [`crate::describe_call`] for a description to show.
    ToolCall(ToolCall),
    /// The model would like pictures. The user says where they come from.
    Pictures(Wishes),
    /// The model offers to keep this as a rule of the document. The user
    /// decides.
    Remember(String),
    /// A suggestion was added to the list. It is not applied.
    Proposed(Proposal),
    /// A piece of the model's thinking, which is not part of the answer.
    Thinking(String),
    /// The request was turned away for the moment and is sent again soon.
    Retrying(ed_ai_client::Retrying),
    /// Little credit is left: answers are at most this many tokens long.
    LowCredit { max_tokens: u32 },
    /// Tokens and cost of one model response.
    Usage(Usage),
    /// The company that ran one model response, when the service tells.
    RunBy(String),
    /// The service searched the web: the words and the pages used.
    Searched(ed_ai_client::Searched),
}

/// The result of a finished request.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionSummary {
    pub text: String,
    pub usage: Usage,
    pub tool_rounds: u32,
    /// The answer reached its length limit and stops in the middle.
    pub cut_off: bool,
    /// Suggestions made by this request, oldest first.
    pub proposed: Vec<Proposal>,
}

/// A conversation about one file. Earlier requests and answers are kept
/// and sent again with each new request.
pub struct Session {
    messages: Vec<Message>,
    author: String,
    /// Sent with every request, and never kept with the conversation.
    rules: Vec<DocumentRule>,
    /// Files the user gave for this chat, treated the same way.
    files: Vec<GivenFile>,
    /// The last answer went in circles.
    shorter: bool,
}

impl Session {
    /// `author` is recorded on every suggestion, such as "AI (model name)".
    pub fn new(author: impl Into<String>) -> Self {
        Self {
            messages: vec![Message::system(SYSTEM_PROMPT)],
            author: author.into(),
            rules: Vec::new(),
            files: Vec::new(),
            shorter: false,
        }
    }

    /// A conversation about a Word document, for [`Session::run_word`].
    pub fn for_word(author: impl Into<String>, earlier: Vec<Message>) -> Self {
        Self::with_prompt(WORD_SYSTEM_PROMPT, author, earlier)
    }

    /// A conversation about a presentation, for [`Session::run_slides`].
    pub fn for_slides(author: impl Into<String>, earlier: Vec<Message>) -> Self {
        Self::with_prompt(SLIDES_SYSTEM_PROMPT, author, earlier)
    }

    /// A conversation about a PDF file, for [`Session::run_pdf`].
    pub fn for_pdf(author: impl Into<String>, earlier: Vec<Message>) -> Self {
        Self::with_prompt(PDF_SYSTEM_PROMPT, author, earlier)
    }

    /// `earlier` may hold the system prompt it was saved with, which is
    /// replaced: the app may have learned to do more since.
    fn with_prompt(prompt: &str, author: impl Into<String>, earlier: Vec<Message>) -> Self {
        let mut messages = vec![Message::system(prompt)];
        messages.extend(
            earlier
                .into_iter()
                .filter(|m| m.role != ed_ai_client::Role::System),
        );
        Self {
            messages,
            author: author.into(),
            rules: Vec::new(),
            files: Vec::new(),
            shorter: false,
        }
    }

    /// Continues a conversation saved earlier: `messages` as
    /// [`Session::messages`] gave them. The system prompt is put back first
    /// if it is missing.
    pub fn resume(author: impl Into<String>, messages: Vec<Message>) -> Self {
        let mut messages = messages;
        let has_system = messages
            .first()
            .is_some_and(|m| m.role == ed_ai_client::Role::System);
        if !has_system {
            messages.insert(0, Message::system(SYSTEM_PROMPT));
        }
        Self {
            messages,
            author: author.into(),
            rules: Vec::new(),
            files: Vec::new(),
            shorter: false,
        }
    }

    /// The user's rules for the document, for all requests from now on.
    pub fn set_rules(&mut self, rules: Vec<DocumentRule>) {
        self.rules = rules;
    }

    /// The files the user gave for this chat, for all requests from now on.
    pub fn set_files(&mut self, files: Vec<GivenFile>) {
        self.files = files;
    }

    /// Whether the next request asks for a short answer, after one that went
    /// in circles.
    pub fn set_shorter(&mut self, on: bool) {
        self.shorter = on;
    }

    /// Who is recorded on suggestions.
    pub fn set_author(&mut self, author: impl Into<String>) {
        self.author = author.into();
    }

    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    /// Runs one request. `workbook` is a copy of the user's workbook; the
    /// request works on it and never changes the user's. Proposals go into
    /// `suggestions`, against which they can later be accepted into the
    /// user's workbook. Suggestions made before an error or a cancel stay in
    /// the list, and were already reported through `on_event`.
    #[allow(clippy::too_many_arguments)]
    pub fn run(
        &mut self,
        config: &Config,
        key: &ApiKey,
        workbook: Workbook,
        suggestions: &mut Suggestions<Workbook>,
        request: &Request,
        on_event: &mut dyn FnMut(SessionEvent),
        cancel: &AtomicBool,
    ) -> Result<SessionSummary, Error> {
        self.run_with(
            config,
            key,
            workbook,
            suggestions,
            request,
            None,
            on_event,
            cancel,
        )
    }

    /// The same with the functions of the app for tables, dashboards and
    /// the like.
    #[allow(clippy::too_many_arguments)]
    pub fn run_with(
        &mut self,
        config: &Config,
        key: &ApiKey,
        workbook: Workbook,
        suggestions: &mut Suggestions<Workbook>,
        request: &Request,
        hands: Option<&mut dyn SheetHands>,
        on_event: &mut dyn FnMut(SessionEvent),
        cancel: &AtomicBool,
    ) -> Result<SessionSummary, Error> {
        let selection = request
            .selection
            .filter(|s| s.sheet < workbook.sheets.len());
        let selected = selection.map(|s| Range {
            sheet: s.sheet,
            first: s.first,
            last: s.last,
        });
        let name = selected.map(|s| range_name(&workbook, &s));
        let default_sheet = selection.map_or(0, |s| s.sheet);
        let now = request.now.unwrap_or_else(utc_now);
        let mut tools = Tools::new(workbook, suggestions, &self.author, default_sheet, now);
        if let Some(hands) = hands {
            tools = tools
                .with_hands(hands, config.pictures)
                .with_files(self.files.len())
                .about(&request.text);
        }
        let definitions = tools.tools();
        self.ask(workbook_message(
            &tools.first_view(selected.as_ref()),
            name.as_deref(),
            &request.text,
        ));

        self.exchange(config, key, &definitions, &mut tools, on_event, cancel)
    }

    /// Runs one request about `doc`, a copy of the user's document, as
    /// [`Session::run`] does for a workbook.
    #[allow(clippy::too_many_arguments)]
    pub fn run_word(
        &mut self,
        config: &Config,
        key: &ApiKey,
        doc: Doc,
        suggestions: &mut Suggestions<Doc>,
        request: &WordRequest,
        on_event: &mut dyn FnMut(SessionEvent),
        cancel: &AtomicBool,
    ) -> Result<SessionSummary, Error> {
        self.run_word_with(
            config,
            key,
            doc,
            suggestions,
            request,
            None,
            on_event,
            cancel,
        )
    }

    /// The same with the functions of the app for the design of a document.
    #[allow(clippy::too_many_arguments)]
    pub fn run_word_with(
        &mut self,
        config: &Config,
        key: &ApiKey,
        doc: Doc,
        suggestions: &mut Suggestions<Doc>,
        request: &WordRequest,
        hands: Option<&mut dyn WordHands>,
        on_event: &mut dyn FnMut(SessionEvent),
        cancel: &AtomicBool,
    ) -> Result<SessionSummary, Error> {
        let mut tools = WordTools::new(doc, suggestions, &self.author);
        if let Some(hands) = hands {
            tools = tools
                .with_hands(hands, config.pictures)
                .with_files(self.files.len())
                .about(&request.text);
        }
        let definitions = tools.definitions();
        let (file, selection) = tools.first_view(request.selection.as_ref());
        self.ask(word_message(&file, &selection, &request.text));
        self.exchange(config, key, &definitions, &mut tools, on_event, cancel)
    }

    /// Runs one request about `pres`, a copy of the user's presentation, as
    /// [`Session::run`] does for a workbook.
    #[allow(clippy::too_many_arguments)]
    pub fn run_slides(
        &mut self,
        config: &Config,
        key: &ApiKey,
        pres: Presentation,
        suggestions: &mut Suggestions<Presentation>,
        request: &SlidesRequest,
        on_event: &mut dyn FnMut(SessionEvent),
        cancel: &AtomicBool,
    ) -> Result<SessionSummary, Error> {
        self.run_slides_seen(
            config,
            key,
            pres,
            suggestions,
            request,
            SlideHelp::default(),
            on_event,
            cancel,
        )
    }

    /// The same with what the app can do for the model.
    #[allow(clippy::too_many_arguments)]
    pub fn run_slides_seen(
        &mut self,
        config: &Config,
        key: &ApiKey,
        pres: Presentation,
        suggestions: &mut Suggestions<Presentation>,
        request: &SlidesRequest,
        help: SlideHelp<'_>,
        on_event: &mut dyn FnMut(SessionEvent),
        cancel: &AtomicBool,
    ) -> Result<SessionSummary, Error> {
        let mut tools = SlideTools::new(pres, suggestions, &self.author);
        if let Some(eyes) = help.eyes {
            tools = tools.with_eyes(eyes, config.pictures);
        }
        if let Some(shelf) = help.templates {
            tools = tools.with_templates(shelf).with_files(self.files.len());
        }
        if asks_for_design(&request.text) {
            tools = tools.for_design();
        }
        tools = tools.about(&request.text);
        let definitions = tools.definitions();
        self.ask(slides_message(
            &tools.first_view(request.slide),
            &tools.place_json(request.slide, &request.shapes),
            &request.text,
        ));
        self.exchange(config, key, &definitions, &mut tools, on_event, cancel)
    }

    /// A request for a template, for [`Session::run_template`].
    pub fn for_template() -> Self {
        Self::with_prompt(TEMPLATE_PROMPT, "AI", Vec::new())
    }

    /// Lets the model make a template from `request`, or change the one the
    /// maker has. What came of it is in the maker, also after an error.
    pub fn run_template(
        &mut self,
        config: &Config,
        key: &ApiKey,
        maker: &mut TemplateMaker<'_>,
        request: &str,
        on_event: &mut dyn FnMut(SessionEvent),
        cancel: &AtomicBool,
    ) -> Result<SessionSummary, Error> {
        self.ask(maker.message(request));
        let tools = TemplateMaker::definitions();
        self.exchange(config, key, &tools, maker, on_event, cancel)
    }

    /// Runs one request about a PDF file. It is only read, so nothing is
    /// suggested.
    pub fn run_pdf(
        &mut self,
        config: &Config,
        key: &ApiKey,
        source: &dyn PdfSource,
        request: &PdfRequest,
        on_event: &mut dyn FnMut(SessionEvent),
        cancel: &AtomicBool,
    ) -> Result<SessionSummary, Error> {
        let mut tools = PdfTools::new(source);
        self.ask(pdf_message(
            &tools.first_view(request.page),
            &place_json(request),
            &request.text,
        ));
        self.exchange(
            config,
            key,
            &pdf_definitions(),
            &mut tools,
            on_event,
            cancel,
        )
    }

    /// Adds the message of a new request. What earlier ones showed and read
    /// of the file is dropped: it may have changed since, and it would be
    /// paid for again in every round.
    fn ask(&mut self, message: String) {
        for m in &mut self.messages {
            let Some(content) = &mut m.content else {
                continue;
            };
            match m.role {
                Role::User => {
                    if let Some(shorter) = without_file(content) {
                        *content = shorter;
                    }
                }
                Role::Tool if content.len() > MAX_OLD_RESULT => {
                    *content = "Left out: this was read for an earlier request, and the file may have changed since. Read it again if you need it.".into();
                }
                _ => {}
            }
        }
        self.messages.push(Message::user(message));
    }

    /// Sends the conversation and runs tools until the model answers.
    fn exchange(
        &mut self,
        config: &Config,
        key: &ApiKey,
        definitions: &[ToolDefinition],
        tools: &mut dyn Toolbox,
        on_event: &mut dyn FnMut(SessionEvent),
        cancel: &AtomicBool,
    ) -> Result<SessionSummary, Error> {
        let mut definitions = definitions.to_vec();
        if tools.has_document() {
            definitions.push(remember_definition());
        }
        if tools.takes_pictures() {
            definitions.push(wishes::definition());
        }
        let takes_layouts = tools.takes_layouts();
        let events = RefCell::new(on_event);
        let mut executor = Executor {
            tools: &mut *tools,
            events: &events,
        };
        let mut forward = |event: ed_ai_client::Event| {
            let event = match event {
                ed_ai_client::Event::Text(text) => SessionEvent::Text(text),
                ed_ai_client::Event::Usage(usage) => SessionEvent::Usage(usage),
                ed_ai_client::Event::RunBy(company) => SessionEvent::RunBy(company),
                ed_ai_client::Event::Searched(what) => SessionEvent::Searched(what),
                ed_ai_client::Event::Thinking(text) => SessionEvent::Thinking(text),
                ed_ai_client::Event::Retrying(retry) => SessionEvent::Retrying(retry),
                ed_ai_client::Event::LowCredit { max_tokens } => {
                    SessionEvent::LowCredit { max_tokens }
                }
            };
            (events.borrow_mut())(event);
        };
        // After our own instruction, before the conversation.
        let mut extra = Vec::new();
        if self.shorter && !self.messages.is_empty() {
            extra.push(Message::system(SHORTER));
        }
        if let Some(prompt) = self.messages.first() {
            let searches = config.web.is_some_and(|w| w.most > 0)
                && ed_ai_client::web_offer(&config.provider).is_ok();
            if searches {
                let prompt = prompt.content.as_deref().unwrap_or_default();
                let now = utc_now();
                let today = format!("{}-{:02}-{:02}", now.year, now.month, now.day);
                extra.push(Message::system(web_message(prompt, &today)));
            }
            if !self.files.is_empty() {
                extra.push(Message::system(files_message(&self.files, takes_layouts)));
            }
            // Last, as they win.
            if !self.rules.is_empty() {
                extra.push(Message::system(rules_message(&self.rules)));
            }
        }
        let count = extra.len();
        self.messages.splice(count.min(1)..count.min(1), extra);
        let summary = ed_ai_client::run(
            config,
            key,
            &mut self.messages,
            &definitions,
            &mut executor,
            &mut forward,
            cancel,
        );
        if count > 0 {
            self.messages.drain(1..=count);
        }
        let summary = summary?;
        Ok(SessionSummary {
            text: summary.text,
            usage: summary.usage,
            tool_rounds: summary.tool_rounds,
            cut_off: summary.cut_off,
            proposed: tools.made().to_vec(),
        })
    }
}

/// The tools of one request, whatever kind of file they work on.
trait Toolbox: ToolExecutor {
    /// Suggestions made so far, oldest first.
    fn made(&self) -> &[Proposal];
    /// Whether it is about a document, which has rules of the user.
    fn has_document(&self) -> bool {
        true
    }
    /// Whether it can take over the look of a given file.
    fn takes_layouts(&self) -> bool {
        false
    }
    /// Whether pictures can go into the file.
    fn takes_pictures(&self) -> bool {
        true
    }
    /// How wide a place for a picture is, by its height; `None` when it is
    /// not in the file.
    fn there(&self, place: &WishPlace) -> Option<f64>;
    /// The user is asked for a picture for this place.
    fn asked(&mut self, _: &WishPlace) {}
}

impl Toolbox for Tools<'_> {
    fn made(&self) -> &[Proposal] {
        self.proposals()
    }
    fn takes_layouts(&self) -> bool {
        self.has_files()
    }
    fn there(&self, place: &WishPlace) -> Option<f64> {
        let cell = |c: &str| crate::address::parse_cell(c, self.scratch(), 0).is_ok();
        matches!(place, WishPlace::Cell(c) if cell(c)).then_some(USUAL_RATIO)
    }
}

impl Toolbox for WordTools<'_> {
    fn made(&self) -> &[Proposal] {
        self.proposals()
    }
    fn takes_layouts(&self) -> bool {
        self.has_files()
    }
    fn there(&self, place: &WishPlace) -> Option<f64> {
        let doc = self.scratch();
        let block = matches!(place, WishPlace::Block(b) if doc.block(BlockId(*b)).is_some());
        block.then_some(USUAL_RATIO)
    }
}

impl Toolbox for SlideTools<'_> {
    fn made(&self) -> &[Proposal] {
        self.proposals()
    }
    fn takes_layouts(&self) -> bool {
        self.has_files()
    }
    fn asked(&mut self, place: &WishPlace) {
        if let WishPlace::Slide { shape, .. } = place {
            self.picture_asked(*shape);
        }
    }
    fn there(&self, place: &WishPlace) -> Option<f64> {
        let WishPlace::Slide { slide, shape } = place else {
            return None;
        };
        let (pres, slide) = (self.scratch(), SlideId(*slide));
        pres.slide(slide)?;
        let Some(shape) = shape.map(ShapeId) else {
            return Some(USUAL_RATIO);
        };
        pres.shape(slide, shape)?;
        let at = pres.placed_transform(slide, shape);
        let at = at.or_else(|| pres.shape_transform(slide, shape));
        let at = at.filter(|t| t.width > 0 && t.height > 0);
        Some(at.map_or(USUAL_RATIO, |t| t.width as f64 / t.height as f64))
    }
}

impl Toolbox for PdfTools<'_> {
    fn made(&self) -> &[Proposal] {
        &[]
    }
    fn takes_pictures(&self) -> bool {
        false
    }
    fn there(&self, _: &WishPlace) -> Option<f64> {
        None
    }
}

impl Toolbox for TemplateMaker<'_> {
    fn made(&self) -> &[Proposal] {
        &[]
    }
    fn has_document(&self) -> bool {
        false
    }
    fn takes_pictures(&self) -> bool {
        false
    }
    fn there(&self, _: &WishPlace) -> Option<f64> {
        None
    }
}

struct Executor<'t, 'e, 'f> {
    tools: &'t mut dyn Toolbox,
    events: &'e RefCell<&'f mut dyn FnMut(SessionEvent)>,
}

/// Of a picture whose place does not say.
const USUAL_RATIO: f64 = 1.5;

/// Said after an answer that went in circles.
const SHORTER: &str = "Your last answer to this went in circles and was stopped. Think briefly, do one step at a time, and keep the arguments of each tool call short.";

const REMEMBER: &str = "remember_rule";
/// Longest rule the model may offer, in characters.
const LONGEST_RULE: usize = 500;

fn remember_definition() -> ToolDefinition {
    ToolDefinition::function(
        REMEMBER,
        "Offer to keep a lasting wish of the user as a rule of this document. The user decides.",
        serde_json::json!({
            "type": "object",
            "properties": {"rule": {"type": "string"}},
            "required": ["rule"],
        }),
    )
}

impl Executor<'_, '_, '_> {
    fn remember(&mut self, call: &ToolCall) -> Result<String, String> {
        let args: serde_json::Value =
            serde_json::from_str(&call.function.arguments).unwrap_or_default();
        let rule = args["rule"].as_str().unwrap_or_default().trim();
        if rule.is_empty() || rule.chars().count() > LONGEST_RULE {
            return Err(format!(
                "Give in rule one short sentence, at most {LONGEST_RULE} characters."
            ));
        }
        (self.events.borrow_mut())(SessionEvent::Remember(rule.to_owned()));
        Ok("{\"asked\":\"The user sees the offer and decides. Go on.\"}".to_owned())
    }
}

impl ToolExecutor for Executor<'_, '_, '_> {
    fn execute(&mut self, call: &ToolCall) -> Result<String, String> {
        if tool_name(&call.function.name, &[REMEMBER]) == REMEMBER {
            return self.remember(call);
        }
        let wants = tool_name(&call.function.name, &[wishes::WANT]) == wishes::WANT;
        if wants && self.tools.takes_pictures() {
            let tools = &*self.tools;
            let wishes = wishes::read(call, &|p| tools.there(p))?;
            let count = wishes.pictures.len();
            for p in &wishes.pictures {
                self.tools.asked(&p.place);
            }
            (self.events.borrow_mut())(SessionEvent::Pictures(wishes));
            return Ok(format!(
                "{{\"asked\":\"The user is asked where the {count} pictures come from. They come in by themselves; do not wait, and do not add others in their place.\"}}"
            ));
        }
        (self.events.borrow_mut())(SessionEvent::ToolCall(call.clone()));
        let before = self.tools.made().len();
        let result = self.tools.execute(call);
        for proposal in &self.tools.made()[before..] {
            (self.events.borrow_mut())(SessionEvent::Proposed(proposal.clone()));
        }
        result
    }

    fn pictures(&mut self) -> Vec<Vec<u8>> {
        self.tools.pictures()
    }

    fn more_tools(&mut self) -> Vec<ToolDefinition> {
        self.tools.more_tools()
    }
}

/// The current time in UTC.
pub fn utc_now() -> DateTime {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    from_unix_seconds(secs)
}

fn from_unix_seconds(secs: u64) -> DateTime {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
    DateTime {
        year,
        month,
        day,
        hour: (rem / 3600) as u32,
        minute: (rem % 3600 / 60) as u32,
        second: (rem % 60) as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_seconds_to_dates() {
        let cases = [
            (0, (1970, 1, 1, 0, 0, 0)),
            (951_868_799, (2000, 2, 29, 23, 59, 59)),
            (1_797_413_405, (2026, 12, 16, 9, 30, 5)),
            (4_107_542_400, (2100, 3, 1, 0, 0, 0)),
        ];
        for (secs, (year, month, day, hour, minute, second)) in cases {
            let expected = DateTime {
                year,
                month,
                day,
                hour,
                minute,
                second,
            };
            assert_eq!(from_unix_seconds(secs), expected, "{secs}");
        }
    }
}
