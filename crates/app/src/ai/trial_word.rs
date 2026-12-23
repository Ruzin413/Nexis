//! The trial of [`super::trial`] for documents: `--answer=OUT.docx`.

use ed_ai_client::serde_json::{self, Value, json};
use ed_ai_tools::{
    Looks, PagesSeen, Session, WordHands, WordRequest, WordTask, WordTools, Worked,
    describe_word_call,
};
use ed_model::doc::Doc;
use ed_model::suggest::Suggestions;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use super::hands::{Hands, editor};
use super::trial::{Told, Trial, beside};
use crate::files::word_file::{WordFile, read_docx};

/// Keeps every picture beside the result.
struct Kept {
    hands: Hands,
    out: PathBuf,
    count: usize,
}

impl WordHands for Kept {
    fn looks(&self) -> Looks {
        self.hands.looks()
    }

    fn work(&mut self, doc: &Doc, task: &WordTask) -> Result<Worked, String> {
        self.hands.work(doc, task)
    }

    fn look(&mut self, doc: &Doc, pages: &[usize], picture: bool) -> Result<PagesSeen, String> {
        let seen = self.hands.look(doc, pages, true)?;
        self.count += 1;
        if let Some(bytes) = &seen.picture {
            let _ = std::fs::write(beside(&self.out, &format!("look{}.png", self.count)), bytes);
        }
        Ok(PagesSeen {
            picture: seen.picture.filter(|_| picture),
            ..seen
        })
    }
}

pub fn run(trial: &Trial, text: &str) -> Result<(), String> {
    let (doc, file) = match &trial.file {
        Some(path) => read_docx(&std::fs::read(path).map_err(|e| e.to_string())?)?,
        None => (ed_docx::blank(), WordFile::new()),
    };
    let mut hands = Kept {
        hands: Hands::default(),
        out: trial.out.clone(),
        count: 0,
    };
    let mut list = Suggestions::new();
    let said = match &trial.account {
        _ if trial.ask.ends_with(".json") => play(&doc, text, &mut list, &mut hands)?,
        Some(account) => {
            let (config, key) = trial.connect(account)?;
            let mut session = Session::for_word(format!("AI ({})", trial.model), Vec::new());
            let mut told = Told::new(describe_word_call);
            let request = WordRequest {
                text: text.to_owned(),
                selection: None,
            };
            let result = session.run_word_with(
                &config,
                &key,
                doc.clone(),
                &mut list,
                &request,
                Some(&mut hands),
                &mut |event| told.event(event),
                &AtomicBool::new(false),
            );
            told.end(&result);
            serde_json::to_value(session.messages()).map_err(|e| e.to_string())?
        }
        None => return Err("--answer needs --fake-ai=account:NAME".into()),
    };
    let said = serde_json::to_string_pretty(&said).map_err(|e| e.to_string())?;
    std::fs::write(beside(&trial.out, "talk.json"), said).map_err(|e| e.to_string())?;
    // As the user accepts them, one card after the other.
    let mut e = editor(doc)?;
    for s in list.iter() {
        let ops: Vec<_> = s.ops().iter().collect();
        let right = e.contents_are_right();
        e.accept_proposed(s.label(), &ops)
            .map_err(|_| format!("\u{201c}{}\u{201d} cannot be accepted", s.label()))?;
        if right {
            e.renew_contents(&[]);
        }
    }
    let doc = e.doc().clone();
    let seen = hands.hands.look(&doc, &[1, 2, 3, 4], true)?;
    if let Some(picture) = seen.picture {
        std::fs::write(beside(&trial.out, "end1.png"), picture).map_err(|e| e.to_string())?;
    }
    println!("{} pages", seen.count);
    for p in seen.problems {
        println!("{p}");
    }
    let bytes = file.snapshot(&doc).encode()?;
    std::fs::write(&trial.out, bytes).map_err(|e| e.to_string())
}

/// Runs the calls of a file one after the other.
fn play(
    doc: &Doc,
    calls: &str,
    list: &mut Suggestions<Doc>,
    hands: &mut Kept,
) -> Result<Value, String> {
    let calls: Vec<(String, Value)> = serde_json::from_str(calls).map_err(|e| e.to_string())?;
    let mut tools = WordTools::new(doc.clone(), list, "Trial")
        .with_hands(hands, true)
        .about("design");
    let all = serde_json::to_string(&tools.definitions());
    println!(
        "descriptions of the tools: {} bytes, instruction: {} bytes",
        all.map_or(0, |t| t.len()),
        ed_ai_tools::WORD_SYSTEM_PROMPT.len()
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
    fn a_document_is_played_back_and_saved() {
        let dir = std::env::temp_dir().join(format!("nexis-trial-word-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let calls = dir.join("calls.json");
        let calls_text = json!([
            ["insert_paragraphs", {"paragraphs": [{"text": "Our garden", "style": "heading 1"}, {"text": "हामीले चालीस रूख रोप्यौं।"}]}],
            ["design_document", {"cover": "band", "title": "Our garden"}],
            ["look", {}],
        ]);
        std::fs::write(&calls, calls_text.to_string()).unwrap();
        let out = dir.join("out.docx");
        let trial = Trial {
            file: None,
            account: None,
            ask: calls.to_string_lossy().into_owned(),
            model: String::new(),
            out: out.clone(),
        };
        trial.run().unwrap();
        let (saved, _) = read_docx(&std::fs::read(&out).unwrap()).unwrap();
        let texts: Vec<String> = saved
            .body()
            .iter()
            .filter_map(|b| Some(saved.paragraph(*b)?.text.text.to_string()))
            .collect();
        assert!(
            texts.iter().any(|t| t == "हामीले चालीस रूख रोप्यौं।"),
            "{texts:?}"
        );
        assert!(beside(&out, "look1.png").exists() && beside(&out, "end1.png").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
