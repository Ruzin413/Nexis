//! A template from one sentence, for the gallery: which service makes it,
//! and what the model sees of what it made.

use std::sync::mpsc::Sender;

use ed_ai_client::Provider;
use ed_ai_tools::maker::shown_of;
use ed_ai_tools::{Seen, Session, SlideEyes, TemplateEyes};
use ed_model::slides::Presentation;
use ed_slides::template::Recipe;

use super::eyes::Eyes;
use super::runner::{Job, RunEvent, RunHandle};
use super::settings;

/// Draws a template for the model and shows it to the user as it is.
pub(super) struct Shown {
    pub eyes: Eyes,
    pub tx: Sender<RunEvent>,
}

impl TemplateEyes for Shown {
    fn made(&mut self, recipe: &Recipe, pres: &Presentation, picture: bool) -> Seen {
        // The window may be gone; the request ends then by itself.
        let _ = self.tx.send(RunEvent::Recipe(Box::new(recipe.clone())));
        self.eyes.look(pres, shown_of(pres), picture)
    }
}

/// What the model is asked to do.
pub(super) fn job(request: &str, present: Option<Recipe>) -> Job {
    Job::Template {
        session: Session::for_template(),
        present: present.map(Box::new),
        request: request.to_owned(),
    }
}

/// A template being made.
pub struct Making {
    run: RunHandle,
    provider: Provider,
    /// What the model does, or what it said in the end.
    pub says: String,
    pub cost: f64,
}

/// What came of it since the last look.
pub enum Came {
    Nothing,
    /// As it is now.
    Recipe(Box<Recipe>),
    /// The model is done, or why it could not be.
    Ended(Result<(), String>),
}

impl Making {
    pub fn new(run: RunHandle, provider: Provider) -> Making {
        Making {
            run,
            provider,
            says: "Thinking about it".into(),
            cost: 0.0,
        }
    }

    pub fn stop(&self) {
        self.run.cancel();
    }

    /// The next thing that came; whether what it says changed.
    pub fn next(&mut self) -> Option<Came> {
        let event = match self.run.events.try_recv() {
            Ok(event) => event,
            Err(std::sync::mpsc::TryRecvError::Empty) => return None,
            Err(_) => return Some(Came::Ended(Err("It stopped unexpectedly.".into()))),
        };
        Some(match event {
            RunEvent::Recipe(recipe) => Came::Recipe(recipe),
            RunEvent::Tool(what) => {
                self.says = what;
                Came::Nothing
            }
            RunEvent::Usage(usage) => {
                self.cost += usage.cost;
                Came::Nothing
            }
            RunEvent::Done(done) => Came::Ended(match done.result {
                Ok(summary) => {
                    self.says = summary.text.trim().to_owned();
                    Ok(())
                }
                Err(e) => Err(settings::explain(&e, &self.provider)),
            }),
            _ => Came::Nothing,
        })
    }
}
