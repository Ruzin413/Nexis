//! One conversation in the chat panel: what it shows, the request running,
//! and the suggestions it made. Works without a window.

use ed_ai_client::{Error, Message, Provider, Role, Usage};
use ed_ai_tools::{
    PdfRequest, Request, Selection, Session, SlidesRequest, WordRequest, WordSelection,
    request_text,
};
use ed_grid::Book;
use ed_model::doc::Doc;
use ed_model::slides::{Presentation, ShapeId, SlideId};
use ed_ui::Kind;
use ed_ui::chat::{ChatState, Entry};

use super::pages::PageReview;
use super::pdf::PdfPages;
use super::review::Review;
use super::runner::{Done, Job, RunEvent, Suggested};
use super::settings::{dollars, explain};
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

enum Item {
    User(String),
    Assistant(String),
    Note(String),
    Error(String),
    /// The model refused tools: it cannot edit files.
    Refused(String),
    Card(u64),
}

struct Running {
    text: String,
    /// Index of the user's item for this request.
    from: usize,
    activity: Option<String>,
    /// The answer item that streamed text goes into.
    open_text: Option<usize>,
    /// The session's messages before the request, to go back to if it fails.
    before: Vec<Message>,
    batch: usize,
    usage: Usage,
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
    running: Option<Running>,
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
            running: None,
            retry: None,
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
            self.items.push(Item::Note(format!(
                "Switched to {label}. The conversation so far goes there with the next message."
            )));
        }
        self.used = Some(now);
    }

    /// Adds a quiet line, such as which service a reopened chat used.
    pub fn note(&mut self, text: impl Into<String>) {
        self.items.push(Item::Note(text.into()));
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
                Role::User => items.push(Item::User(request_text(text).to_owned())),
                Role::Assistant if !text.trim().is_empty() => {
                    items.push(Item::Assistant(text.to_owned()))
                }
                _ => {}
            }
        }
        if cost > 0.0 {
            items.push(Item::Note(format!(
                "Cost of this chat so far: {}",
                dollars(cost)
            )));
        }
        Self {
            kind,
            chat_id: Some(chat_id),
            session: Some(session_for(kind, messages)),
            items,
            review: Review::default(),
            word_review: PageReview::default(),
            slides_review: PageReview::default(),
            running: None,
            retry: None,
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
        Ok(session)
    }

    fn start(&mut self, text: &str, retry: bool, session: &Session, batch: usize) {
        let from = self.start_items(text, retry);
        self.running = Some(Running {
            text: text.to_owned(),
            from,
            activity: None,
            open_text: None,
            before: session.messages().to_vec(),
            batch,
            usage: Usage::default(),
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
                self.items.push(Item::User(text.to_owned()));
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
        let Some(r) = &mut self.running else {
            return;
        };
        match event {
            RunEvent::Text(text) => match r.open_text {
                Some(i) => {
                    if let Some(Item::Assistant(t)) = self.items.get_mut(i) {
                        t.push_str(&text);
                    }
                }
                None => {
                    self.items.push(Item::Assistant(text));
                    r.open_text = Some(self.items.len() - 1);
                }
            },
            RunEvent::Tool(what) => {
                r.activity = Some(what);
                r.open_text = None;
            }
            RunEvent::Proposed(p) => {
                let card = match self.kind {
                    Kind::Excel => self.review.add(r.batch, p.id, &p.label),
                    Kind::Word => self.word_review.add(r.batch, p.id, &p.label),
                    Kind::Presentation => self.slides_review.add(r.batch, p.id, &p.label),
                    Kind::Pdf => return,
                };
                self.items.push(Item::Card(card));
                r.open_text = None;
            }
            RunEvent::Usage(u) => r.usage.add(&u),
            RunEvent::Done(_) => {}
        }
    }

    /// The request ended. Returns what to save when it succeeded.
    /// `service` is where it went, to name it in errors. Suggestions about
    /// a document or slides must then be checked against it as it is now.
    pub fn finish(&mut self, done: Done, book: &Book, service: &Provider) -> Option<Saved> {
        let running = self.running.take()?;
        let first_save = self.chat_id.is_none();
        let streamed = running.open_text.is_some()
            || self.items[running.from..]
                .iter()
                .any(|i| matches!(i, Item::Assistant(_)));
        let Done {
            session,
            suggestions,
            result,
        } = done;
        let batch = running.batch;
        let cards = match suggestions {
            Suggested::Sheet(list) => self.review.fill(batch, list, book),
            Suggested::Word(list) => self.word_review.fill(batch, list),
            Suggested::Slides(list) => self.slides_review.fill(batch, list),
            Suggested::Nothing => Vec::new(),
        };
        self.items.extend(cards.into_iter().map(Item::Card));
        let saved = match &result {
            Ok(summary) => {
                let start = if first_save { 0 } else { running.before.len() };
                let messages = session.messages()[start.min(session.messages().len())..].to_vec();
                self.session = Some(session);
                Some((summary.text.clone(), summary.usage, messages))
            }
            Err(_) => {
                self.session = Some(session_for(self.kind, running.before.clone()));
                None
            }
        };
        match result {
            Ok(_) => {
                let (answer, usage, messages) = saved?;
                if !streamed && !answer.trim().is_empty() {
                    self.items.push(Item::Assistant(answer));
                }
                self.items.push(Item::Note(cost_line(&usage)));
                Some(Saved {
                    title: title(&running.text),
                    messages,
                    usage,
                })
            }
            Err(Error::Cancelled) => {
                let mut note =
                    "Stopped. Some providers still charge for what was already generated."
                        .to_owned();
                if running.usage.total_tokens > 0 {
                    note = format!("{note} {}", cost_line(&running.usage));
                }
                self.items.push(Item::Note(note));
                None
            }
            Err(Error::ToolsRefused { .. }) => {
                self.items.push(Item::Refused(format!(
                    "This model cannot edit files: {} refused a request that offered it tools. Choose another model.",
                    service.name
                )));
                self.retry = Some((running.text, running.from));
                None
            }
            Err(e) => {
                self.items.push(Item::Error(explain(&e, service)));
                self.retry = Some((running.text, running.from));
                None
            }
        }
    }

    /// The request's thread ended without a result.
    pub fn abandon(&mut self, message: &str) {
        let Some(r) = self.running.take() else {
            return;
        };
        self.session = Some(session_for(self.kind, r.before));
        self.items.push(Item::Error(message.to_owned()));
        self.retry = Some((r.text, r.from));
    }

    /// Adds a line of plain words, such as why accepting failed.
    pub fn note_error(&mut self, text: impl Into<String>) {
        self.items.push(Item::Error(text.into()));
    }

    /// Cards that can be accepted now.
    fn acceptable(&self) -> usize {
        match self.kind {
            Kind::Excel => self.review.acceptable(),
            Kind::Word => self.word_review.acceptable(),
            Kind::Presentation => self.slides_review.acceptable(),
            Kind::Pdf => 0,
        }
    }

    /// A card, followed by the proposed text where the card's rows are too
    /// narrow to read it.
    fn card_entries(&self, id: u64) -> Vec<Entry> {
        let (card, preview) = match self.kind {
            Kind::Excel => (self.review.card(id), None),
            Kind::Word => (self.word_review.card(id), self.word_review.preview(id)),
            Kind::Presentation => (self.slides_review.card(id), self.slides_review.preview(id)),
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
            .flat_map(|item| {
                let entry = match item {
                    Item::User(t) => Entry::User(t.clone().into()),
                    Item::Assistant(t) => Entry::Assistant(t.clone().into()),
                    Item::Note(t) => Entry::Note(t.clone().into()),
                    Item::Error(t) => Entry::Error(t.clone().into()),
                    Item::Refused(t) => Entry::Refused(t.clone().into()),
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
                } else {
                    r.activity.clone().map(Into::into)
                }
            }),
            can_retry: self.retry.is_some(),
            pending: self.acceptable(),
            model: model.to_owned().into(),
            switch: Vec::new(),
            offer: None,
        }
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
