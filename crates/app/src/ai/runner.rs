//! Requests run on their own thread; the window reads their events from a
//! channel and never waits on the network.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use ed_ai_client::{
    ApiKey, Config, Error, Event, Message, ModelInfo, RunSummary, ToolCall, Usage, list_models,
};
use ed_ai_tools::{Proposal, Request, Session, SessionEvent, SessionSummary, describe_call};
use ed_model::sheet::Workbook;
use ed_model::suggest::Suggestions;

/// What a request needs, moved to its thread.
pub enum Job {
    Sheet {
        session: Session,
        workbook: Workbook,
        request: Request,
    },
    Word {
        messages: Vec<Message>,
    },
}

pub enum Done {
    Sheet {
        session: Session,
        suggestions: Suggestions<Workbook>,
        result: Result<SessionSummary, Error>,
    },
    Word {
        result: Result<RunSummary, Error>,
    },
}

pub enum RunEvent {
    Text(String),
    /// A tool started, in plain words.
    Tool(String),
    Proposed(Proposal),
    Usage(Usage),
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
    let done = match job {
        Job::Sheet {
            mut session,
            workbook,
            request,
        } => {
            let mut suggestions = Suggestions::new();
            let result = session.run(
                config,
                key,
                workbook,
                &mut suggestions,
                &request,
                &mut |event| {
                    send(match event {
                        SessionEvent::Text(t) => RunEvent::Text(t),
                        SessionEvent::ToolCall(c) => {
                            RunEvent::Tool(describe_call(&c.function.name, &c.function.arguments))
                        }
                        SessionEvent::Proposed(p) => RunEvent::Proposed(p),
                        SessionEvent::Usage(u) => RunEvent::Usage(u),
                    })
                },
                cancel,
            );
            Done::Sheet {
                session,
                suggestions,
                result,
            }
        }
        Job::Word { mut messages } => {
            let mut no_tools = |_: &ToolCall| Err("There are no tools.".to_owned());
            let result = ed_ai_client::run(
                config,
                key,
                &mut messages,
                &[],
                &mut no_tools,
                &mut |event| {
                    send(match event {
                        Event::Text(t) => RunEvent::Text(t),
                        Event::Usage(u) => RunEvent::Usage(u),
                    })
                },
                cancel,
            );
            Done::Word { result }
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
