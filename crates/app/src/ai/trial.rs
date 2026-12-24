//! For testing without a window: asks a model about a presentation or, with
//! OUT.docx, OUT.xlsx or OUT.potx, accepts what it proposes and saves it. Instead of a model it can play back tool
//! calls from a file.
//!
//! `nexis FILE --fake-ai=account:NAME --ask=TEXT --model=ID --answer=OUT.pptx`
//! talks to the real OpenRouter. TEXT may be the path of a text file, or of
//! a JSON file `[["draw", {...}], ...]`, which is played back without a
//! network. Beside OUT.pptx it leaves what the model saw, and what was said.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use ed_ai_client::{ApiKey, Config, Error, Money, Provider, list_models, serde_json};
use ed_ai_tools::{
    Seen, Session, SessionEvent, SessionSummary, SlideEyes, SlideHelp, SlideTools, SlidesRequest,
    describe_slides_call,
};
use ed_model::history::History;
use ed_model::slides::{Presentation, SlideId};
use ed_model::suggest::Suggestions;
use serde_json::{Value, json};

use super::eyes::Eyes;
use super::shelf::{Place, Shelf};
use crate::files::slides_file;

/// One trial stops when it has cost more than this, in dollars.
const MOST_COST: f64 = 0.006;

/// What one trial needs, from the command line.
pub struct Trial {
    pub file: Option<PathBuf>,
    /// The name of the key in the credential store.
    pub account: Option<String>,
    pub ask: String,
    pub model: String,
    pub out: PathBuf,
}

/// Keeps every picture beside the result.
struct Kept {
    eyes: Eyes,
    out: PathBuf,
    count: usize,
}

impl SlideEyes for Kept {
    fn look(&mut self, pres: &Presentation, slides: &[SlideId], picture: bool) -> Seen {
        // The check that goes with every new slide needs no picture.
        if !picture {
            return self.eyes.look(pres, slides, false);
        }
        let seen = self.eyes.look(pres, slides, true);
        self.count += 1;
        if let Some(bytes) = &seen.picture {
            let _ = std::fs::write(beside(&self.out, &format!("look{}.png", self.count)), bytes);
        }
        Seen {
            picture: seen.picture.filter(|_| picture),
            ..seen
        }
    }
}

pub(super) fn beside(out: &Path, what: &str) -> PathBuf {
    out.with_extension(what)
}

impl Trial {
    pub fn run(&self) -> Result<(), String> {
        let text = match std::fs::read_to_string(&self.ask) {
            Ok(text) => text,
            Err(_) => self.ask.clone(),
        };
        if self.out.extension().is_some_and(|e| e == "docx") {
            return super::trial_word::run(self, &text);
        }
        if self.out.extension().is_some_and(|e| e == "potx") {
            return super::trial_template::run(self, &text);
        }
        if self.out.extension().is_some_and(|e| e == "xlsx") {
            return super::trial_sheet::run(self, &text);
        }
        let (mut pres, mut file) = match &self.file {
            Some(path) => {
                let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                slides_file::read_pptx(&bytes)?
            }
            None => slides_file::blank(),
        };
        let mut eyes = Kept {
            eyes: Eyes::default(),
            out: self.out.clone(),
            count: 0,
        };
        // Own templates of a trial lie beside its result, not with the user's.
        let shelf = Shelf::new(Place {
            folder: beside(&self.out, "templates"),
            base: file.base(),
            given: Vec::new(),
        });
        let mut list = Suggestions::new();
        let calls = Some(&self.ask).filter(|a| a.ends_with(".json"));
        let said = match (calls, &self.account) {
            (Some(_), _) => play(&pres, &text, &mut list, &mut eyes, &shelf)?,
            (None, Some(account)) => {
                self.talk(account, &pres, &text, &mut list, (&mut eyes, &shelf))?
            }
            (None, None) => return Err("--answer needs --fake-ai=account:NAME".into()),
        };
        let said = serde_json::to_string_pretty(&said).map_err(|e| e.to_string())?;
        std::fs::write(beside(&self.out, "talk.json"), said).map_err(|e| e.to_string())?;
        if let Some(brought) = shelf.into_brought() {
            pres.media.extend(brought.media);
            file.set_base(brought.file);
        }
        list.accept_all(&mut pres, &mut History::new())
            .map_err(|e| format!("the suggestions cannot be accepted: {e}"))?;
        // The slides as they are now, whatever the model looked at last.
        for (i, ids) in pres.slide_ids().to_vec().chunks(6).enumerate() {
            let seen = eyes.eyes.look(&pres, ids, true);
            if let Some(picture) = seen.picture {
                let name = beside(&self.out, &format!("end{}.png", i + 1));
                std::fs::write(name, picture).map_err(|e| e.to_string())?;
            }
            for (id, problems) in ids.iter().zip(seen.problems) {
                for p in problems {
                    println!("slide {}: {p}", id.0);
                }
            }
        }
        let bytes = file.snapshot(&pres).encode()?;
        std::fs::write(&self.out, bytes).map_err(|e| e.to_string())
    }

    /// The real service with the model and the limits of a trial.
    pub(super) fn connect(&self, account: &str) -> Result<(Config, ApiKey), String> {
        let provider = Provider::openrouter();
        let host = provider.host().ok_or("no host")?;
        let key = ApiKey::load(account, &host).map_err(|e| e.to_string())?;
        let key = key.ok_or("There is no key under this name.")?;
        let mut config = Config {
            deny_data_collection: false,
            ..Config::for_provider(provider, self.model.as_str())
        };
        let models = list_models(&config, &key).map_err(|e| e.to_string())?;
        let model = models.iter().find(|m| m.id == self.model);
        config.pictures = model.and_then(|m| m.pictures) == Some(true);
        // As in the window: a limit for each answer, and one of money that
        // counts while the answer arrives.
        let own = model.and_then(|m| m.max_output).unwrap_or(u64::MAX);
        config.max_output_tokens = u64::from(config.max_output_tokens).min(own) as u32;
        config.money = Some(Money {
            limit: MOST_COST,
            prompt: model.and_then(|m| m.prompt_price),
            completion: model.and_then(|m| m.completion_price),
        });
        println!("{} sees pictures: {}", self.model, config.pictures);
        Ok((config, key))
    }

    fn talk(
        &self,
        account: &str,
        pres: &Presentation,
        text: &str,
        list: &mut Suggestions<Presentation>,
        (eyes, shelf): (&mut Kept, &Shelf),
    ) -> Result<Value, String> {
        let (config, key) = self.connect(account)?;
        let request = SlidesRequest {
            text: text.to_owned(),
            slide: pres.slide_ids().first().copied(),
            shapes: Vec::new(),
        };
        let mut told = Told::new(describe_slides_call);
        let mut session = Session::for_slides(format!("AI ({})", self.model), Vec::new());
        let result = session.run_slides_seen(
            &config,
            &key,
            pres.clone(),
            list,
            &request,
            SlideHelp {
                eyes: Some(eyes),
                templates: Some(shelf),
            },
            &mut |event| told.event(event),
            &AtomicBool::new(false),
        );
        told.end(&result);
        serde_json::to_value(session.messages()).map_err(|e| e.to_string())
    }
}

/// Prints what happens, and adds up what it costs.
pub(super) struct Told {
    describe: fn(&str, &str) -> String,
    cost: f64,
}

impl Told {
    pub fn new(describe: fn(&str, &str) -> String) -> Self {
        Self {
            describe,
            cost: 0.0,
        }
    }

    pub fn event(&mut self, event: SessionEvent) {
        match event {
            SessionEvent::ToolCall(c) => {
                println!(
                    "{}",
                    (self.describe)(&c.function.name, &c.function.arguments)
                );
            }
            SessionEvent::Usage(u) => {
                self.cost += u.cost;
                println!("  {} in, {} out", u.prompt_tokens, u.completion_tokens);
            }
            SessionEvent::Retrying(r) => println!("  waiting {} s", r.wait.as_secs()),
            _ => {}
        }
    }

    /// What came before a failure is worth seeing too.
    pub fn end(&self, result: &Result<SessionSummary, Error>) {
        let cost = self.cost;
        match result {
            Ok(done) => println!(
                "{}\ntokens {}, cost ${cost:.6}",
                done.text, done.usage.total_tokens
            ),
            Err(e) => println!("stopped: {e}; cost ${cost:.6}"),
        }
    }
}

/// Runs the calls of a file one after the other.
fn play(
    pres: &Presentation,
    calls: &str,
    list: &mut Suggestions<Presentation>,
    eyes: &mut Kept,
    shelf: &Shelf,
) -> Result<Value, String> {
    let calls: Vec<(String, Value)> = serde_json::from_str(calls).map_err(|e| e.to_string())?;
    let mut tools = SlideTools::new(pres.clone(), list, "Trial")
        .with_eyes(eyes, true)
        .with_templates(shelf);
    let all = serde_json::to_string(&ed_ai_tools::slide_definitions());
    println!(
        "descriptions of the tools: {} bytes, instruction: {} bytes",
        all.map_or(0, |t| t.len()),
        ed_ai_tools::SLIDES_SYSTEM_PROMPT.len()
    );
    let mut said = Vec::new();
    for (name, args) in calls {
        let answer = tools.call(&name, &args.to_string());
        if let Err(e) = &answer {
            println!("{name}: {e}");
        }
        said.push(json!({"call": name, "answer": answer.unwrap_or_else(Value::from)}));
    }
    Ok(Value::Array(said))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_are_played_back_and_saved() {
        let dir = std::env::temp_dir().join(format!("nexis-trial-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let calls = dir.join("calls.json");
        let hills = json!({"layout": "master", "name": "Hills", "shapes": [
            {"path": "M0 563V450C300 380 600 520 1000 430V563Z", "fill": ["accent1", "accent1-25"]},
        ]});
        let calls_text = json!([
            ["set_background", {"layout": "master", "fill": "light2", "pattern": "dots"}],
            ["draw", hills],
            ["look", {}],
        ]);
        std::fs::write(&calls, calls_text.to_string()).unwrap();
        let out = dir.join("out.pptx");
        let trial = Trial {
            file: None,
            account: None,
            ask: calls.to_string_lossy().into_owned(),
            model: String::new(),
            out: out.clone(),
        };
        trial.run().unwrap();
        // What was saved has the drawing on its master.
        let (saved, _) = slides_file::read_pptx(&std::fs::read(&out).unwrap()).unwrap();
        let master = saved.masters.values().next().unwrap();
        let names: Vec<&str> = master.shapes.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names[..2], ["Background pattern", "Hills"]);
        assert!(beside(&out, "look1.png").exists() && beside(&out, "end1.png").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
