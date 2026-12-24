//! One conversation in the chat panel: what it shows, the request running,
//! and the suggestions it made. Works without a window.

use std::time::{Duration, Instant};

use ed_ai_client::{Error, Message, Provider, Retrying, Role, Usage};
use ed_ai_tools::{
    PdfRequest, Request, Selection, Session, SlidesRequest, WordRequest, WordSelection,
    request_text,
};
use ed_grid::Book;
use ed_model::doc::Doc;
use ed_model::slides::{Presentation, ShapeId, SlideId};
use ed_ui::Kind;
use ed_ui::chat::{ChatState, Drawing, Entry};
use gpui::SharedString;

use super::pages::PageReview;
use super::pdf::PdfPages;
use super::review::Review;
use super::runner::{Done, Job, RunEvent, Suggested};
use super::settings::{dollars, explain};
use super::shelf::Place;
use super::word::{group_digits, kind_of_prompt};

/// Longest chat title, in characters.
const TITLE_CHARS: usize = 60;

/// A session about the kind of file `kind` is, going on from `messages`.
fn session_for(kind: Kind, messages: Vec<Message>) -> Session {
    match kind {
        Kind::Excel => Session::resume("", messages),
        Kind::Word => Session::for_word("", messages),
        Kind::Presentation => Session::for_slides("", messages),
        Kind::Pdf => Session::for_pdf("", messages),
    }
}

/// Texts are shared with the panel, so showing a long chat again copies
/// none of them; only what still grows is copied.
enum Item {
    User(SharedString),
    Assistant(SharedString),
    /// The answer that arrives.
    Arriving(String),
    /// The model's thinking that arrives.
    Thinking(String),
    Thought {
        text: SharedString,
        secs: u64,
    },
    Note(SharedString),
    Error(SharedString),
    /// The model refused tools: it cannot edit files.
    Refused(SharedString),
    /// Services that keep what is sent are not allowed, and it needs one.
    NeedsSharing(SharedString),
    CutOff(SharedString),
    Card(u64),
    /// The slides while the model works on them; it goes when it ends.
    Drawing(Drawing),
    /// A rule the model offers, and what the user said to it.
    Remember(SharedString, Option<bool>),
    /// What the service searched the web for, and the pages it used.
    Searched(ed_ai_client::Searched),
}

/// What the user says to go on with an answer that was cut off.
pub const CONTINUE: &str = "Continue where you stopped.";

struct Running {
    text: String,
    /// Index of the user's item for this request.
    from: usize,
    activity: Option<String>,
    /// The answer or thinking that arrives, if the last piece was one.
    open: Option<usize>,
    /// Since when the model has said nothing else.
    since: Instant,
    began: Instant,
    /// Turned away for the moment, and when it is sent again.
    retry: Option<(Retrying, Instant)>,
    /// The session's messages before the request, to go back to if it fails.
    before: Vec<Message>,
    batch: usize,
    usage: Usage,
    /// The companies that ran it, where the service tells.
    run_by: Vec<String>,
    stopping: bool,
}

/// Messages to add to the store after a request that finished.
pub struct Saved {
    /// For a new chat.
    pub title: String,
    /// The last one is the answer; usage belongs to it.
    pub messages: Vec<Message>,
    pub usage: Usage,
}

pub struct Conversation {
    pub kind: Kind,
    /// The chat in the store, once something was saved.
    pub chat_id: Option<i64>,
    /// `None` while a request has it.
    session: Option<Session>,
    items: Vec<Item>,
    /// The suggestions; only the one for `kind` is used.
    pub review: Review,
    pub word_review: PageReview<Doc>,
    pub slides_review: PageReview<Presentation>,
    /// The card whose change the user looks at in the document.
    pub looked_at: Option<u64>,
    running: Option<Running>,
    /// The model went in circles: the next request asks for a short answer.
    shorter: bool,
    /// The text of a failed request and its item, to send again.
    retry: Option<(String, usize)>,
    /// The service id and model the last request went to.
    pub used: Option<(String, String)>,
}

impl Conversation {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            chat_id: None,
            session: Some(session_for(kind, Vec::new())),
            items: Vec::new(),
            review: Review::default(),
            word_review: PageReview::default(),
            slides_review: PageReview::default(),
            looked_at: None,
            running: None,
            retry: None,
            shorter: false,
            used: None,
        }
    }

    /// Notes in the chat that requests now go to another service or
    /// model, if they do, and remembers it. Call before sending.
    pub fn use_service(&mut self, provider: &str, model: &str, label: &str) {
        let now = (provider.to_owned(), model.to_owned());
        if let Some(before) = &self.used
            && *before != now
            && !self.items.is_empty()
        {
            self.items.push(Item::Note(
                format!(
                    "Switched to {label}. The conversation so far goes there with the next message."
                )
                .into(),
            ));
        }
        self.used = Some(now);
    }

    /// Adds a quiet line, such as which service a reopened chat used.
    pub fn note(&mut self, text: impl Into<String>) {
        self.items.push(Item::Note(text.into().into()));
    }

    /// Which page a saved conversation belongs to, from its system prompt.
    pub fn kind_of(messages: &[Message]) -> Kind {
        messages
            .first()
            .filter(|m| m.role == Role::System)
            .and_then(|m| m.content.as_deref())
            .map_or(Kind::Excel, kind_of_prompt)
    }

    /// A saved conversation, ready to continue. `cost` is what it cost so
    /// far; `used` the service id and model of its last answer.
    pub fn restore(
        chat_id: i64,
        messages: Vec<Message>,
        cost: f64,
        used: Option<(String, String)>,
    ) -> Self {
        let kind = Self::kind_of(&messages);
        let mut items = Vec::new();
        for m in &messages {
            let text = m.content.as_deref().unwrap_or("");
            match m.role {
                Role::User => items.push(Item::User(request_text(text).to_owned().into())),
                Role::Assistant if !text.trim().is_empty() => {
                    items.push(Item::Assistant(text.to_owned().into()))
                }
                _ => {}
            }
        }
        if cost > 0.0 {
            items.push(Item::Note(
                format!("Cost of this chat so far: {}", dollars(cost)).into(),
            ));
        }
        Self {
            kind,
            chat_id: Some(chat_id),
            session: Some(session_for(kind, messages)),
            items,
            review: Review::default(),
            word_review: PageReview::default(),
            slides_review: PageReview::default(),
            looked_at: None,
            running: None,
            retry: None,
            shorter: false,
            used,
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// The text of the failed request, if it can be sent again.
    pub fn retry_text(&self) -> Option<String> {
        self.retry.as_ref().map(|(text, _)| text.clone())
    }

    /// The session for a new request about a file of `kind`.
    fn take_session(&mut self, kind: Kind, author: &str) -> Result<Session, String> {
        if kind != self.kind {
            return Err("This chat belongs to another page.".into());
        }
        let session = self.session.take_if(|_| self.running.is_none());
        let Some(mut session) = session else {
            return Err("Wait for the answer, or stop it first.".into());
        };
        session.set_author(author);
        session.set_shorter(std::mem::take(&mut self.shorter));
        Ok(session)
    }

    fn start(&mut self, text: &str, retry: bool, session: &Session, batch: usize) {
        let from = self.start_items(text, retry);
        self.running = Some(Running {
            text: text.to_owned(),
            from,
            activity: None,
            open: None,
            since: Instant::now(),
            began: Instant::now(),
            retry: None,
            before: session.messages().to_vec(),
            batch,
            usage: Usage::default(),
            run_by: Vec::new(),
            stopping: false,
        });
    }

    /// Starts a request about the spreadsheet. `retry` sends the failed
    /// request again in place.
    pub fn begin_sheet(
        &mut self,
        text: &str,
        retry: bool,
        book: &Book,
        selection: Option<Selection>,
        author: &str,
    ) -> Result<Job, String> {
        let session = self.take_session(Kind::Excel, author)?;
        let workbook = book.workbook().clone();
        let batch = self
            .review
            .open_batch(workbook.clone(), book.structure_version());
        self.start(text, retry, &session, batch);
        Ok(Job::Sheet {
            session,
            workbook,
            request: Request {
                text: text.to_owned(),
                selection,
                now: None,
            },
            given: Vec::new(),
        })
    }

    /// Starts a request about the Word document, as
    /// [`Conversation::begin_sheet`] does for a spreadsheet.
    pub fn begin_word(
        &mut self,
        text: &str,
        retry: bool,
        doc: &Doc,
        selection: Option<WordSelection>,
        author: &str,
    ) -> Result<Job, String> {
        let session = self.take_session(Kind::Word, author)?;
        let batch = self.word_review.open_batch(doc.clone());
        self.start(text, retry, &session, batch);
        Ok(Job::Word {
            session,
            doc: Box::new(doc.clone()),
            request: WordRequest {
                text: text.to_owned(),
                selection,
            },
            given: Vec::new(),
        })
    }

    /// Starts a request about the presentation. `slide` is the one shown,
    /// `shapes` those selected on it.
    pub fn begin_slides(
        &mut self,
        text: &str,
        retry: bool,
        pres: &Presentation,
        slide: Option<SlideId>,
        shapes: Vec<ShapeId>,
        author: &str,
    ) -> Result<Job, String> {
        let session = self.take_session(Kind::Presentation, author)?;
        let batch = self.slides_review.open_batch(pres.clone());
        self.start(text, retry, &session, batch);
        Ok(Job::Slides {
            session,
            pres: Box::new(pres.clone()),
            request: SlidesRequest {
                text: text.to_owned(),
                slide,
                shapes,
            },
            templates: Place::default(),
        })
    }

    /// Starts a request about the PDF file shown.
    pub fn begin_pdf(
        &mut self,
        retry: bool,
        pages: PdfPages,
        request: PdfRequest,
    ) -> Result<Job, String> {
        let session = self.take_session(Kind::Pdf, "")?;
        self.start(&request.text, retry, &session, 0);
        Ok(Job::Pdf {
            session,
            pages,
            request,
        })
    }

    /// Adds the user's message, or for a retry clears what the failed
    /// attempt left after it. Returns the message's index.
    fn start_items(&mut self, text: &str, retry: bool) -> usize {
        match self.retry.take() {
            Some((_, from)) if retry && from < self.items.len() => {
                self.items.truncate(from + 1);
                from
            }
            _ => {
                self.items.push(Item::User(text.to_owned().into()));
                self.items.len() - 1
            }
        }
    }

    /// The user pressed Stop; the request ends shortly.
    pub fn stopping(&mut self) {
        if let Some(r) = &mut self.running {
            r.stopping = true;
        }
    }

    /// An event from the running request, other than `Done`.
    pub fn on_event(&mut self, event: RunEvent) {
        if self.running.is_none() {
            return;
        }
        let open = match (&event, self.open_item()) {
            (RunEvent::Text(_), Some(Item::Arriving(t)))
            | (RunEvent::Thinking(_), Some(Item::Thinking(t))) => Some(t),
            _ => None,
        };
        if let (Some(open), RunEvent::Text(more) | RunEvent::Thinking(more)) = (open, &event) {
            open.push_str(more);
            return;
        }
        // Usage comes at the end of a round, and says nothing new.
        if let RunEvent::Usage(u) = &event {
            if let Some(r) = &mut self.running {
                r.usage.add(u);
            }
            return;
        }
        if let RunEvent::RunBy(company) = &event {
            if let Some(r) = &mut self.running
                && !r.run_by.contains(company)
            {
                r.run_by.push(company.clone());
            }
            return;
        }
        self.close_open(matches!(event, RunEvent::Retrying(_)));
        let Some(r) = &mut self.running else {
            return;
        };
        r.retry = None;
        match event {
            RunEvent::Text(text) => {
                r.open = Some(self.items.len());
                self.items.push(Item::Arriving(text));
            }
            RunEvent::Thinking(text) => {
                if !text.trim().is_empty() {
                    r.activity = None;
                    r.open = Some(self.items.len());
                    self.items.push(Item::Thinking(text));
                }
                return;
            }
            RunEvent::Tool(what) => r.activity = Some(what),
            RunEvent::Proposed(p) => {
                let card = match self.kind {
                    Kind::Excel => self.review.add(r.batch, p.id, &p.label),
                    Kind::Word => self.word_review.add(r.batch, p.id, &p.label),
                    // They are put together by slide when the answer ends.
                    Kind::Presentation | Kind::Pdf => return,
                };
                self.items.push(Item::Card(card));
            }
            RunEvent::Searched(what) => self.items.push(Item::Searched(what)),
            RunEvent::Remember(rule) => {
                self.items.push(Item::Remember(rule.into(), None));
            }
            // Only in the gallery.
            RunEvent::Recipe(_) => {}
            RunEvent::Drawn(drawing) => {
                let from = r.from.min(self.items.len());
                let is_drawing = |i: &Item| matches!(i, Item::Drawing(_));
                match self.items[from..].iter_mut().find(|i| is_drawing(i)) {
                    Some(old) => *old = Item::Drawing(drawing),
                    None => self.items.push(Item::Drawing(drawing)),
                }
            }
            RunEvent::Retrying(retry) => r.retry = Some((retry, Instant::now() + retry.wait)),
            RunEvent::LowCredit => self.items.push(Item::Note(
                "Little credit is left, so the answers to this request are kept short.".into(),
            )),
            // The card with the question comes below the chat.
            RunEvent::Pictures(_) | RunEvent::Priced(_) => {}
            RunEvent::Usage(_) | RunEvent::RunBy(_) | RunEvent::Done(_) => {}
        }
        r.since = Instant::now();
    }

    /// The answer or thinking that arrives.
    fn open_item(&mut self) -> Option<&mut Item> {
        let at = self.running.as_ref()?.open?;
        self.items.get_mut(at)
    }

    /// Something else follows the answer or thinking that arrived. `drop`
    /// takes thinking away: the request is sent again.
    fn close_open(&mut self, drop: bool) {
        let Some(r) = &mut self.running else {
            return;
        };
        let Some(at) = r.open.take() else {
            return;
        };
        let secs = r.since.elapsed().as_secs();
        let Some(item) = self.items.get_mut(at) else {
            return;
        };
        match item {
            Item::Thinking(_) if drop => {
                self.items.remove(at);
            }
            Item::Thinking(text) => {
                let text = std::mem::take(text).into();
                *item = Item::Thought { text, secs };
            }
            Item::Arriving(text) => *item = Item::Assistant(std::mem::take(text).into()),
            _ => {}
        }
    }

    /// What the panel counts for the running request: seconds of silence or
    /// thinking, or seconds until it is sent again. When it changes, the
    /// panel shows another number.
    pub fn clock(&self) -> Option<u64> {
        let r = self.running.as_ref()?;
        Some(match &r.retry {
            Some((_, at)) => seconds_until(*at),
            None => r.since.elapsed().as_secs(),
        })
    }

    /// The request ended. Returns what to save when it succeeded.
    /// `service` is where it went, to name it in errors. Suggestions about
    /// a document or slides must then be checked against it as it is now.
    pub fn finish(&mut self, done: Done, book: &Book, service: &Provider) -> Option<Saved> {
        self.close_open(false);
        let running = self.running.take()?;
        let first_save = self.chat_id.is_none();
        let streamed = self.items[running.from..]
            .iter()
            .any(|i| matches!(i, Item::Assistant(_)));
        let Done {
            session,
            suggestions,
            pictures,
            result,
            ..
        } = done;
        self.items.retain(|i| !matches!(i, Item::Drawing(_)));
        let batch = running.batch;
        let cards = match suggestions {
            Suggested::Sheet(list) => self.review.fill(batch, list, book),
            Suggested::Word(list) => self.word_review.fill(batch, list),
            Suggested::Slides(list) => self.slides_review.fill(batch, list),
            Suggested::Nothing => Vec::new(),
        };
        for (id, picture) in pictures {
            match self.kind {
                Kind::Excel => self.review.set_picture(batch, id, picture),
                Kind::Word => self.word_review.set_picture(batch, id, picture),
                _ => self.slides_review.set_picture(batch, id, picture),
            }
        }
        self.items.extend(cards.into_iter().map(Item::Card));
        // So many steps that Nexis ended it: what was done is kept, and the
        // user can go on.
        let steps = match &result {
            Err(Error::TooManyRounds { limit }) => Some(format!(
                "Nexis stopped here because the answer took {limit} steps, the most for one question. What was suggested so far stands above: accept what you like, then go on."
            )),
            Err(e @ Error::MoneyLimit { .. }) => Some(explain(e, service)),
            _ => None,
        };
        let saved = match &result {
            Err(_) if steps.is_some() => {
                let start = if first_save { 0 } else { running.before.len() };
                let messages = session.messages()[start.min(session.messages().len())..].to_vec();
                self.session = Some(session);
                Some((String::new(), running.usage, messages, false))
            }
            Ok(summary) => {
                let start = if first_save { 0 } else { running.before.len() };
                let messages = session.messages()[start.min(session.messages().len())..].to_vec();
                self.session = Some(session);
                Some((
                    summary.text.clone(),
                    summary.usage,
                    messages,
                    summary.cut_off,
                ))
            }
            Err(_) => {
                self.session = Some(session_for(self.kind, running.before.clone()));
                None
            }
        };
        match result {
            Ok(_) => {
                let (answer, usage, messages, cut_off) = saved?;
                let empty = answer.trim().is_empty();
                if !streamed && !empty {
                    self.items.push(Item::Assistant(answer.into()));
                }
                self.items.push(Item::Note(
                    took_line(&usage, running.began.elapsed(), &running.run_by).into(),
                ));
                if cut_off {
                    self.items.push(Item::CutOff(if empty {
                        "The model reached the longest answer it may give before it wrote any of it.".into()
                    } else {
                        "The answer stops here because it reached the longest one the model may give.".into()
                    }));
                }
                Some(Saved {
                    title: title(&running.text),
                    messages,
                    usage,
                })
            }
            Err(Error::TooManyRounds { .. } | Error::MoneyLimit { .. }) => {
                let (_, usage, messages, _) = saved?;
                self.items.push(Item::Note(
                    took_line(&usage, running.began.elapsed(), &running.run_by).into(),
                ));
                self.items
                    .push(Item::CutOff(steps.unwrap_or_default().into()));
                Some(Saved {
                    title: title(&running.text),
                    messages,
                    usage,
                })
            }
            Err(Error::Stuck) => {
                let mut why = explain(&Error::Stuck, service);
                if !self.items[running.from..]
                    .iter()
                    .any(|i| matches!(i, Item::Card(_)))
                {
                    why.push_str(" Nothing was changed.");
                }
                self.items
                    .push(Item::Note(cost_line(&running.usage).into()));
                self.items.push(Item::Error(why.into()));
                self.retry = Some((running.text, running.from));
                self.shorter = true;
                None
            }
            Err(Error::Cancelled) => {
                let mut note =
                    "Stopped. Some providers still charge for what was already generated."
                        .to_owned();
                if running.usage.total_tokens > 0 {
                    note = format!("{note} {}", cost_line(&running.usage));
                }
                self.items.push(Item::Note(note.into()));
                None
            }
            Err(Error::ToolsRefused { .. }) => {
                let why = format!(
                    "This model cannot edit files: {} refused a request that offered it tools. Choose another model.",
                    service.name
                );
                self.items.push(Item::Refused(why.into()));
                self.retry = Some((running.text, running.from));
                None
            }
            Err(e @ Error::DataPolicy) => {
                self.items
                    .push(Item::NeedsSharing(explain(&e, service).into()));
                self.retry = Some((running.text, running.from));
                None
            }
            Err(e) => {
                self.items.push(Item::Error(explain(&e, service).into()));
                self.retry = Some((running.text, running.from));
                None
            }
        }
    }

    /// The request's thread ended without a result.
    pub fn abandon(&mut self, message: &str) {
        self.close_open(false);
        let Some(r) = self.running.take() else {
            return;
        };
        self.items.retain(|i| !matches!(i, Item::Drawing(_)));
        self.session = Some(session_for(self.kind, r.before));
        self.items.push(Item::Error(message.to_owned().into()));
        self.retry = Some((r.text, r.from));
    }

    /// The user's answer to an offer to remember a rule. Returns the rule to
    /// keep.
    pub fn remember(&mut self, id: u64, yes: bool) -> Option<String> {
        match self.items.get_mut(id as usize) {
            Some(Item::Remember(rule, kept @ None)) => {
                *kept = Some(yes);
                yes.then(|| rule.to_string())
            }
            _ => None,
        }
    }

    /// Adds a line of plain words, such as why accepting failed.
    pub fn note_error(&mut self, text: impl Into<String>) {
        self.items.push(Item::Error(text.into().into()));
    }

    /// Cards that wait for the user.
    fn to_review(&self) -> usize {
        match self.kind {
            Kind::Excel => self.review.open_cards().len(),
            Kind::Word => self.word_review.open_cards().len(),
            Kind::Presentation => self.slides_review.open_cards().len(),
            Kind::Pdf => 0,
        }
    }

    /// A card, followed by the proposed text where the card's rows are too
    /// narrow to read it.
    fn card_entries(&self, id: u64) -> Vec<Entry> {
        let (card, preview) = match self.kind {
            Kind::Excel => (self.review.card(id), None),
            Kind::Word => (self.word_review.card(id), self.word_review.preview(id)),
            Kind::Presentation => {
                let card = self.slides_review.card(id);
                // A picture shows the text already.
                let pictured = card.as_ref().is_some_and(|c| c.picture.is_some());
                let preview = self.slides_review.preview(id).filter(|_| !pictured);
                (card, preview)
            }
            Kind::Pdf => (None, None),
        };
        card.map(Entry::Card)
            .into_iter()
            .chain(preview.map(|t| Entry::Note(format!("Proposed text:\n{t}").into())))
            .collect()
    }

    /// What the panel shows. `model` is the chosen model's name.
    pub fn view(&self, model: &str) -> ChatState {
        let entries = self
            .items
            .iter()
            .enumerate()
            .flat_map(|(at, item)| {
                let entry = match item {
                    Item::User(t) => Entry::User(t.clone()),
                    Item::Assistant(t) => Entry::Assistant(t.clone()),
                    Item::Arriving(t) => Entry::Assistant(t.clone().into()),
                    Item::Thinking(t) => Entry::Thinking {
                        text: t.clone().into(),
                        secs: self.clock().unwrap_or(0),
                        now: true,
                    },
                    Item::Thought { text, secs } => Entry::Thinking {
                        text: text.clone(),
                        secs: *secs,
                        now: false,
                    },
                    Item::Note(t) => Entry::Note(t.clone()),
                    Item::Error(t) => Entry::Error(t.clone()),
                    Item::Refused(t) => Entry::Refused(t.clone()),
                    Item::NeedsSharing(t) => Entry::NeedsSharing(t.clone()),
                    Item::CutOff(t) => Entry::CutOff(t.clone()),
                    Item::Drawing(d) => Entry::Drawing(d.clone()),
                    Item::Searched(s) => Entry::Searched {
                        words: s.words.iter().map(|w| w.clone().into()).collect(),
                        pages: s
                            .pages
                            .iter()
                            .map(|p| (p.title.clone().into(), p.url.clone().into()))
                            .collect(),
                    },
                    Item::Remember(rule, kept) => Entry::Remember {
                        id: at as u64,
                        rule: rule.clone(),
                        kept: *kept,
                    },
                    Item::Card(id) => return self.card_entries(*id),
                };
                vec![entry]
            })
            .collect();
        ChatState {
            entries,
            running: self.running.is_some(),
            activity: self.running.as_ref().and_then(|r| {
                if r.stopping {
                    Some("Stopping".into())
                } else if let Some((retry, at)) = &r.retry {
                    Some(retry_line(retry, seconds_until(*at)).into())
                } else if r.open.is_some() {
                    None
                } else {
                    // Until the first words.
                    let what = r.activity.as_deref().unwrap_or("Thinking");
                    Some(match r.since.elapsed().as_secs() {
                        0..3 => what.to_owned().into(),
                        secs => format!("{what} \u{b7} {secs} s").into(),
                    })
                }
            }),
            can_retry: self.retry.is_some(),
            pending: self.to_review(),
            looked_at: self.looked_at,
            model: model.to_owned().into(),
            ..ChatState::default()
        }
    }
}

/// Whole seconds until then, counting the last one to its end.
fn seconds_until(at: Instant) -> u64 {
    let left = at.saturating_duration_since(Instant::now());
    left.as_millis().div_ceil(1000) as u64
}

fn retry_line(retry: &Retrying, secs: u64) -> String {
    let why = match retry.status {
        429 => "Too many requests for the moment",
        _ => "The model is not available for the moment",
    };
    let turn = format!("({} of {})", retry.attempt, retry.of);
    match secs {
        0 => format!("{why}. Trying again {turn}"),
        _ => format!("{why}. Trying again in {secs} s {turn}"),
    }
}

/// The cost line with the time the answer took and who ran the model.
fn took_line(usage: &Usage, took: Duration, run_by: &[String]) -> String {
    let secs = took.as_secs_f64().round() as u64;
    let time = match secs {
        0..60 => format!("{} s", secs.max(1)),
        _ => format!("{} min {} s", secs / 60, secs % 60),
    };
    let line = format!("{} \u{b7} {time}", cost_line(usage));
    match run_by {
        [] => line,
        companies => format!("{line} \u{b7} run by {}", companies.join(", ")),
    }
}

/// "Cost: $0.0042 · 1,234 tokens", or "1,234 tokens" from a service that
/// does not report its cost.
pub fn cost_line(usage: &Usage) -> String {
    let tokens = format!("{} tokens", group_digits(usage.total_tokens));
    if usage.cost_reported {
        format!("Cost: {} \u{b7} {tokens}", dollars(usage.cost.max(0.0)))
    } else {
        tokens
    }
}

/// The first line of the first request, shortened.
fn title(text: &str) -> String {
    let line = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("Chat")
        .trim();
    let mut out: String = line.chars().take(TITLE_CHARS).collect();
    if line.chars().nth(TITLE_CHARS).is_some() {
        out.push('\u{2026}');
    }
    out
}
