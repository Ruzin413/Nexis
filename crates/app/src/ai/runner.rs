//! Requests run on their own thread; the window reads their events from a
//! channel and never waits on the network.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use super::designing::Shown;
use super::eyes::Eyes;
use super::given::Read;
use super::hands::Hands;
use super::pdf::PdfPages;
use super::sheet_hands::SheetWork;
use super::shelf::{Brought, Place, Shelf};
use ed_ai_client::{ApiKey, Config, Error, ModelInfo, Retrying, Usage, list_models};
use ed_ai_tools::{
    PdfRequest, Proposal, Request, Seen, Session, SessionEvent, SessionSummary, SlideEyes,
    SlideHelp, SlidesRequest, TemplateMaker, Wishes, WordRequest, by_slide, describe_call,
    describe_pdf_call, describe_slides_call, describe_word_call, slides_of,
};
use ed_model::doc::Doc;
use ed_model::history::Document;
use ed_model::sheet::Workbook;
use ed_model::slides::{Presentation, SlideId};
use ed_model::suggest::{SuggestionId, Suggestions};
use ed_slides::template::Recipe;
use ed_ui::chat::Drawing;

/// What a request needs, moved to its thread.
pub enum Job {
    Sheet {
        session: Session,
        workbook: Workbook,
        request: Request,
        given: Vec<Arc<Read>>,
    },
    Word {
        session: Session,
        doc: Box<Doc>,
        request: WordRequest,
        /// Files the user gave for this chat.
        given: Vec<Arc<Read>>,
    },
    Slides {
        session: Session,
        pres: Box<Presentation>,
        request: SlidesRequest,
        templates: Place,
    },
    Pdf {
        session: Session,
        pages: PdfPages,
        request: PdfRequest,
    },
    Template {
        session: Session,
        /// The one to change.
        present: Option<Box<Recipe>>,
        request: String,
    },
}

impl Job {
    /// The conversation, to tell it more before it starts.
    pub fn session(&mut self) -> &mut Session {
        match self {
            Job::Sheet { session, .. }
            | Job::Word { session, .. }
            | Job::Slides { session, .. }
            | Job::Pdf { session, .. }
            | Job::Template { session, .. } => session,
        }
    }
}

/// How a request ended.
pub struct Done {
    pub session: Session,
    pub suggestions: Suggested,
    /// How suggestions about slides would look.
    pub pictures: Vec<(SuggestionId, Drawing)>,
    /// What a new design needs, before its suggestion can be accepted.
    pub brought: Option<Brought>,
    pub result: Result<SessionSummary, Error>,
}

/// What a request suggested.
pub enum Suggested {
    Sheet(Suggestions<Workbook>),
    Word(Suggestions<Doc>),
    Slides(Suggestions<Presentation>),
    /// PDF files are only read.
    Nothing,
}

pub enum RunEvent {
    Text(String),
    /// A tool started, in plain words.
    Tool(String),
    Proposed(Proposal),
    /// The model offers to keep this as a rule of the document.
    Remember(String),
    /// The model would like pictures.
    Pictures(Wishes),
    Usage(Usage),
    /// The model with its prices, which were looked up.
    Priced(ModelInfo),
    /// The company that ran a part of it.
    RunBy(String),
    /// The service searched the web.
    Searched(ed_ai_client::Searched),
    /// A piece of the model's thinking.
    Thinking(String),
    /// Turned away for the moment; sent again after a pause.
    Retrying(Retrying),
    /// Little credit is left, so answers are kept short.
    LowCredit,
    /// The slides as the model has them now.
    Drawn(Drawing),
    /// The template as the model has it now.
    Recipe(Box<Recipe>),
    Done(Box<Done>),
}

/// A running request. Dropping it cancels the request.
pub struct RunHandle {
    cancel: Arc<AtomicBool>,
    pub events: Receiver<RunEvent>,
}

impl RunHandle {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for RunHandle {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub fn start(job: Job, config: Config, key: ApiKey) -> RunHandle {
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, events) = channel();
    let flag = Arc::clone(&cancel);
    thread::spawn(move || run(job, &config, &key, &tx, &flag));
    RunHandle { cancel, events }
}

/// The same for a model whose price is not known yet: it is looked up
/// first, as only then the limit of money counts while an answer arrives.
pub fn start_unpriced(job: Job, mut config: Config, key: ApiKey) -> RunHandle {
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, events) = channel();
    let flag = Arc::clone(&cancel);
    thread::spawn(move || {
        // Without an answer the other limits hold, and it is asked for again
        // with the next question.
        if let Ok(list) = list_models(&config, &key) {
            let found = list.into_iter().find(|m| m.id == config.model);
            let model = found.unwrap_or_else(|| ModelInfo::bare(config.model.as_str()));
            if let Some(money) = &mut config.money {
                (money.prompt, money.completion) = (model.prompt_price, model.completion_price);
            }
            let _ = tx.send(RunEvent::Priced(model));
        }
        run(job, &config, &key, &tx, &flag)
    });
    RunHandle { cancel, events }
}

fn run(job: Job, config: &Config, key: &ApiKey, tx: &Sender<RunEvent>, cancel: &AtomicBool) {
    // A closed channel means the window is gone: the cancel flag is set too.
    let send = |event| {
        let _ = tx.send(event);
    };
    let forward = |describe: fn(&str, &str) -> String| {
        move |event| {
            send(match event {
                SessionEvent::Text(t) => RunEvent::Text(t),
                SessionEvent::ToolCall(c) => {
                    RunEvent::Tool(describe(&c.function.name, &c.function.arguments))
                }
                SessionEvent::Proposed(p) => RunEvent::Proposed(p),
                SessionEvent::Remember(rule) => RunEvent::Remember(rule),
                SessionEvent::Pictures(wishes) => RunEvent::Pictures(wishes),
                SessionEvent::Usage(u) => RunEvent::Usage(u),
                SessionEvent::RunBy(company) => RunEvent::RunBy(company),
                SessionEvent::Searched(what) => RunEvent::Searched(what),
                SessionEvent::Thinking(t) => RunEvent::Thinking(t),
                SessionEvent::Retrying(r) => RunEvent::Retrying(r),
                SessionEvent::LowCredit { .. } => RunEvent::LowCredit,
            })
        }
    };
    let done = match job {
        Job::Sheet {
            mut session,
            workbook,
            request,
            given,
        } => {
            let mut list = Suggestions::new();
            let mut hands = SheetWork::with_files(given);
            let before = workbook.clone();
            let result = session.run_with(
                config,
                key,
                workbook,
                &mut list,
                &request,
                Some(&mut hands),
                &mut forward(describe_call),
                cancel,
            );
            let pictures = hands.cards(before, &list);
            Done {
                session,
                suggestions: Suggested::Sheet(list),
                pictures,
                brought: None,
                result,
            }
        }
        Job::Word {
            mut session,
            doc,
            request,
            given,
        } => {
            let mut list = Suggestions::new();
            let mut hands = Hands::with_files(given);
            let before = Doc::clone(&doc);
            let result = session.run_word_with(
                config,
                key,
                *doc,
                &mut list,
                &request,
                Some(&mut hands),
                &mut forward(describe_word_call),
                cancel,
            );
            let pictures = hands.cards(before, &list);
            Done {
                session,
                suggestions: Suggested::Word(list),
                pictures,
                brought: None,
                result,
            }
        }
        Job::Slides {
            mut session,
            pres,
            request,
            templates,
        } => {
            let mut before = (*pres).clone();
            let shelf = Shelf::new(templates);
            let mut eyes = Watched {
                eyes: Eyes::default(),
                tx: tx.clone(),
            };
            let mut list = Suggestions::new();
            let result = session.run_slides_seen(
                config,
                key,
                *pres,
                &mut list,
                &request,
                SlideHelp {
                    eyes: Some(&mut eyes),
                    templates: Some(&shelf),
                },
                &mut forward(describe_slides_call),
                cancel,
            );
            let brought = shelf.into_brought();
            if let Some(b) = &brought {
                before.media.extend(b.media.clone());
            }
            let list = by_slide(&before, list);
            let pictures = pictures(&mut eyes.eyes, before, &list);
            Done {
                session,
                suggestions: Suggested::Slides(list),
                pictures,
                brought,
                result,
            }
        }
        Job::Pdf {
            mut session,
            pages,
            request,
        } => {
            let mut on_event = forward(describe_pdf_call);
            let result = session.run_pdf(config, key, &pages, &request, &mut on_event, cancel);
            Done {
                session,
                suggestions: Suggested::Nothing,
                pictures: Vec::new(),
                brought: None,
                result,
            }
        }
        Job::Template {
            mut session,
            present,
            request,
        } => {
            let mut eyes = Shown {
                eyes: Eyes::default(),
                tx: tx.clone(),
            };
            let present = present.map(|p| *p);
            let mut maker = TemplateMaker::new(&mut eyes, present, config.pictures);
            let mut on_event = forward(describe_slides_call);
            let result =
                session.run_template(config, key, &mut maker, &request, &mut on_event, cancel);
            Done {
                session,
                suggestions: Suggested::Nothing,
                pictures: Vec::new(),
                brought: None,
                result,
            }
        }
    };
    send(RunEvent::Done(Box::new(done)));
}

/// Shows the user what the model works on.
struct Watched {
    eyes: Eyes,
    tx: Sender<RunEvent>,
}

impl SlideEyes for Watched {
    fn look(&mut self, pres: &Presentation, slides: &[SlideId], picture: bool) -> Seen {
        self.eyes.look(pres, slides, picture)
    }

    fn changed(&mut self, pres: &Presentation, slides: &[SlideId]) {
        if let Some(drawing) = self.eyes.drawing(pres, slides) {
            let _ = self.tx.send(RunEvent::Drawn(drawing));
        }
    }
}

/// How each suggestion looks once all are accepted.
fn pictures(
    eyes: &mut Eyes,
    mut pres: Presentation,
    list: &Suggestions<Presentation>,
) -> Vec<(SuggestionId, Drawing)> {
    for p in list.iter().flat_map(|s| s.ops()) {
        // It worked for the request, on the same content.
        let _ = pres.apply(&p.op);
    }
    let drawn = list.iter().filter_map(|s| {
        let slides = slides_of(&pres, s);
        Some((s.id(), eyes.drawing(&pres, &slides)?))
    });
    drawn.collect()
}

/// Fetches the model list on its own thread.
pub fn fetch_models(config: Config, key: ApiKey) -> Receiver<Result<Vec<ModelInfo>, Error>> {
    let (tx, rx) = channel();
    thread::spawn(move || {
        let _ = tx.send(list_models(&config, &key));
    });
    rx
}
