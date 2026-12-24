//! The trial of [`super::trial`] for templates: `--answer=OUT.potx`. With
//! `--ask=calls.json` it plays calls back instead.

use ed_ai_client::serde_json::{self, Value, json};
use ed_ai_tools::maker::shown_of;
use ed_ai_tools::{Seen, Session, SlideEyes, TemplateEyes, TemplateMaker, describe_slides_call};
use ed_model::slides::Presentation;
use ed_slides::template::{self, Recipe};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use super::eyes::Eyes;
use super::trial::{Told, Trial, beside};

/// Keeps a picture of every try beside the result.
struct Kept {
    eyes: Eyes,
    out: PathBuf,
    count: usize,
}

impl TemplateEyes for Kept {
    fn made(&mut self, _: &Recipe, pres: &Presentation, picture: bool) -> Seen {
        let seen = self.eyes.look(pres, shown_of(pres), true);
        self.count += 1;
        if let Some(bytes) = &seen.picture {
            let _ = std::fs::write(beside(&self.out, &format!("look{}.png", self.count)), bytes);
        }
        for p in seen.problems.iter().flatten() {
            println!("  {p}");
        }
        Seen {
            picture: seen.picture.filter(|_| picture),
            ..seen
        }
    }
}

pub fn run(trial: &Trial, text: &str) -> Result<(), String> {
    let mut eyes = Kept {
        eyes: Eyes::default(),
        out: trial.out.clone(),
        count: 0,
    };
    // A recipe to change.
    let present = match &trial.file {
        Some(path) => {
            let json = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
            Some(Recipe::read(&json).map_err(|e| e.to_string())?)
        }
        None => None,
    };
    let (said, recipe) = match &trial.account {
        _ if trial.ask.ends_with(".json") => {
            let mut maker = TemplateMaker::new(&mut eyes, present, true);
            let calls: Vec<(String, Value)> =
                serde_json::from_str(text).map_err(|e| e.to_string())?;
            let mut said = Vec::new();
            for (name, args) in calls {
                let answer = maker.call(&name, &args.to_string());
                if let Err(e) = &answer {
                    println!("{name}: {e}");
                }
                said.push(json!({"call": name, "answer": answer.unwrap_or_else(Value::from)}));
            }
            (Value::Array(said), maker.into_recipe())
        }
        Some(account) => {
            let (config, key) = trial.connect(account)?;
            let mut maker = TemplateMaker::new(&mut eyes, present, config.pictures);
            let mut session = Session::for_template();
            let mut told = Told::new(describe_slides_call);
            let result = session.run_template(
                &config,
                &key,
                &mut maker,
                text,
                &mut |event| told.event(event),
                &AtomicBool::new(false),
            );
            told.end(&result);
            let said = serde_json::to_value(session.messages()).map_err(|e| e.to_string())?;
            (said, maker.into_recipe())
        }
        None => return Err("--answer needs --fake-ai=account:NAME".into()),
    };
    let write = |what: &str, bytes: &[u8]| {
        std::fs::write(beside(&trial.out, what), bytes).map_err(|e| e.to_string())
    };
    let said = serde_json::to_string_pretty(&said).map_err(|e| e.to_string())?;
    write("talk.json", said.as_bytes())?;
    let recipe = recipe.ok_or("No template was made.")?;
    let json = serde_json::to_string_pretty(&recipe).map_err(|e| e.to_string())?;
    write("recipe.json", json.as_bytes())?;
    let made = template::make(&recipe).map_err(|e| e.to_string())?;
    let seen = eyes.eyes.look(&made.pres, shown_of(&made.pres), true);
    if let Some(picture) = seen.picture {
        write("end1.png", &picture)?;
    }
    let mut file = made.file;
    recipe
        .about()
        .put_in(&mut file)
        .map_err(|e| e.to_string())?;
    let bytes = file.save(&made.pres).map_err(|e| e.to_string())?;
    // To be opened as any presentation.
    write("pptx", &bytes)?;
    std::fs::write(&trial.out, bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_template_is_played_back_and_saved() {
        let dir = std::env::temp_dir().join(format!("nexis-trial-potx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let calls = dir.join("calls.json");
        let first = super::super::fake::BAKERY;
        let first: Value = serde_json::from_str(first).unwrap();
        let text = json!([["make_template", first], ["make_template", {"look": {"corner": 20}}]]);
        std::fs::write(&calls, text.to_string()).unwrap();
        let out = dir.join("out.potx");
        let trial = Trial {
            file: None,
            account: None,
            ask: calls.to_string_lossy().into_owned(),
            model: String::new(),
            out: out.clone(),
        };
        trial.run().unwrap();
        let bytes = std::fs::read(beside(&out, "pptx")).unwrap();
        let (pres, _) = ed_pptx::open(&bytes).unwrap();
        assert_eq!(pres.slide_ids().len(), 6);
        let recipe = std::fs::read_to_string(beside(&out, "recipe.json")).unwrap();
        let recipe = Recipe::read(&recipe).unwrap();
        assert_eq!(
            (recipe.name.as_str(), recipe.look.corner),
            ("Bakery in Patan", 20.0)
        );
        assert!(beside(&out, "look2.png").exists() && beside(&out, "end1.png").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
