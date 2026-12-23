//! Requests run on their own thread; the window reads their events from a
//! channel and never waits on the network.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use super::pdf::PdfPages;
use ed_ai_client::{ApiKey, Config, Error, ModelInfo, Retrying, Usage, list_models};
use ed_ai_tools::{
    PdfRequest, Proposal, Request, Session, SessionEvent, SessionSummary, SlidesRequest,
    WordRequest, describe_call, describe_pdf_call, describe_slides_call, describe_word_call,
};
use ed_model::doc::Doc;
use ed_model::sheet::Workbook;
use ed_model::slides::Presentation;
use ed_model::suggest::Suggestions;

/// What a request needs, moved to its thread.
pub enum Job {
    Sheet {
        session: Session,
        workbook: Workbook,
        request: Request,
    },
    Word {
        session: Session,
        doc: Box<Doc>,
        request: WordRequest,
    },
    Slides {
        session: Session,
        pres: Box<Presentation>,
        request: SlidesRequest,
    },
    Pdf {
        session: Session,
        pages: PdfPages,
        request: PdfRequest,
    },
}

/// How a request ended.
pub struct Done {
    pub session: Session,
    pub suggestions: Suggested,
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
    Usage(Usage),
    /// The company that ran a part of it.
    RunBy(String),
    /// A piece of the model's thinking.
    Thinking(String),
    /// Turned away for the moment; sent again after a pause.
    Retrying(Retrying),
    /// Little credit is left, so answers are kept short.
    LowCredit,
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
                SessionEvent::Usage(u) => RunEvent::Usage(u),
                SessionEvent::RunBy(company) => RunEvent::RunBy(company),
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
        } => {
            let mut list = Suggestions::new();
            let result = session.run(
                config,
                key,
                workbook,
                &mut list,
                &request,
                &mut forward(describe_call),
                cancel,
            );
            Done {
                session,
                suggestions: Suggested::Sheet(list),
                result,
            }
        }
        Job::Word {
            mut session,
            doc,
            request,
        } => {
            let mut list = Suggestions::new();
            let result = session.run_word(
                config,
                key,
                *doc,
                &mut list,
                &request,
                &mut forward(describe_word_call),
                cancel,
            );
            Done {
                session,
                suggestions: Suggested::Word(list),
                result,
            }
        }
        Job::Slides {
            mut session,
            pres,
            request,
        } => {
            let mut list = Suggestions::new();
            let result = session.run_slides(
                config,
                key,
                *pres,
                &mut list,
                &request,
                &mut forward(describe_slides_call),
                cancel,
            );
            Done {
                session,
                suggestions: Suggested::Slides(list),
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
                result,
            }
        }
    };
    send(RunEvent::Done(Box::new(done)));
}

/// Fetches the model list on its own thread.
pub fn fetch_models(config: Config, key: ApiKey) -> Receiver<Result<Vec<ModelInfo>, Error>> {
    let (tx, rx) = channel();
    thread::spawn(move || {
        let _ = tx.send(list_models(&config, &key));
    });
    rx
}
