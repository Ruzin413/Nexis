//! The trial of [`super::trial`] for workbooks: `--answer=OUT.xlsx`.

use ed_ai_client::serde_json::{self, Value, json};
use ed_ai_tools::{Range, Request, Selection, Session, SheetHands, Tools, describe_call, utc_now};
use ed_grid::Book;
use ed_grid::nav::last_cell;
use ed_model::sheet::{CellRef, Workbook};
use ed_model::suggest::Suggestions;
use std::sync::atomic::AtomicBool;

use super::sheet_hands::SheetWork;
use super::trial::{Told, Trial, beside};
use crate::files::sheet_file::{SheetFile, read_xlsx};

pub fn run(trial: &Trial, text: &str) -> Result<(), String> {
    let (mut book, mut file) = match &trial.file {
        Some(path) => read_xlsx(&std::fs::read(path).map_err(|e| e.to_string())?)?,
        None => {
            let book = Book::new();
            let file = SheetFile::new(&book);
            (book, file)
        }
    };
    let before = book.workbook().clone();
    let mut list = Suggestions::new();
    let mut hands = SheetWork::default();
    let said = match &trial.account {
        _ if trial.ask.ends_with(".json") => play(&before, text, &mut list, &mut hands)?,
        Some(account) => {
            let (config, key) = trial.connect(account)?;
            let mut session = Session::new(format!("AI ({})", trial.model));
            let mut told = Told::new(describe_call);
            let at = CellRef::default();
            let request = Request {
                text: text.to_owned(),
                selection: Some(Selection {
                    sheet: 0,
                    first: at,
                    last: at,
                }),
                now: None,
            };
            let result = session.run_with(
                &config,
                &key,
                before.clone(),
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
    for s in list.iter() {
        let ops: Vec<_> = s.ops().iter().collect();
        book.accept_proposed(s.label(), &ops)
            .map_err(|e| format!("\u{201c}{}\u{201d} cannot be accepted: {e:?}", s.label()))?;
    }
    for (i, s) in book.workbook().sheets.iter().enumerate() {
        let all = Range {
            sheet: i,
            first: CellRef::default(),
            last: last_cell(&s.cells),
        };
        let seen = hands.look(book.workbook(), &all, true)?;
        if let Some(picture) = seen.picture {
            let name = beside(&trial.out, &format!("end{}.png", i + 1));
            std::fs::write(name, picture).map_err(|e| e.to_string())?;
        }
        for p in seen.problems {
            println!("{}: {p}", s.name);
        }
    }
    let bytes = file.snapshot(&book)?.encode()?;
    std::fs::write(&trial.out, bytes).map_err(|e| e.to_string())
}

/// Runs the calls of a file one after the other.
fn play(
    wb: &Workbook,
    calls: &str,
    list: &mut Suggestions<Workbook>,
    hands: &mut SheetWork,
) -> Result<Value, String> {
    let calls: Vec<(String, Value)> = serde_json::from_str(calls).map_err(|e| e.to_string())?;
    let mut tools = Tools::new(wb.clone(), list, "Trial", 0, utc_now())
        .with_hands(hands, true)
        .about("design");
    let all = serde_json::to_string(&tools.tools());
    println!(
        "descriptions of the tools: {} bytes, instruction: {} bytes",
        all.map_or(0, |t| t.len()),
        ed_ai_tools::SYSTEM_PROMPT.len()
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
    fn a_workbook_is_played_back_and_saved() {
        let dir = std::env::temp_dir().join(format!("nexis-trial-sheet-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let calls = dir.join("calls.json");
        let calls_text = json!([
            ["set_cells", {"start": "A1", "rows": [["City", "Trees"], ["पाटन", 12], ["Butwal", 30], ["पाटन", 5]]}],
            ["make_table", {"range": "A1:B4", "name": "Trees", "total_row": true}],
            ["dashboard", {"title": "Trees", "items": [
                {"kind": "number", "title": "All trees", "formula": "=SUM(Trees[Trees])"},
                {"kind": "chart", "title": "By city", "source": "Trees", "by": "City", "value": "Trees", "calc": "sum"}]}],
            ["pivot_table", {"source": "Trees", "rows": ["City"], "values": [{"column": "Trees", "calc": "sum"}]}],
            ["look", {}],
        ]);
        std::fs::write(&calls, calls_text.to_string()).unwrap();
        let out = dir.join("out.xlsx");
        let trial = Trial {
            file: None,
            account: None,
            ask: calls.to_string_lossy().into_owned(),
            model: String::new(),
            out: out.clone(),
        };
        trial.run().unwrap();
        let (book, _) = read_xlsx(&std::fs::read(&out).unwrap()).unwrap();
        let wb = book.workbook();
        let names: Vec<&str> = wb.sheets.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names.len(), 4, "{names:?}");
        assert_eq!(names[1..3], ["Dashboard", "Dashboard data"]);
        assert_eq!(wb.sheets[0].tables[0].name, "Trees");
        assert_eq!(
            (wb.sheets[1].drawings.len(), wb.sheets[3].pivots.len()),
            (1, 1)
        );
        let at = CellRef { row: 4, col: 1 };
        assert_eq!(
            book.cell(1, at).unwrap().value,
            ed_model::sheet::CellValue::Number(47.0)
        );
        assert!(beside(&out, "end4.png").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
