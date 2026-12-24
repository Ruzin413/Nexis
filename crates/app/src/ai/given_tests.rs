use std::time::{Duration, Instant};

use super::*;
use crate::files::testdir::TestDir;

fn file(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"not read yet").unwrap();
    path
}

fn wait(files: &mut Files) {
    let start = Instant::now();
    while files.is_reading() && start.elapsed() < Duration::from_secs(30) {
        files.poll();
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn paths_are_found_in_a_question_as_people_write_them() {
    let dir = TestDir::new("given paths");
    let letter = file(dir.path(), "My letters 2025/Letter no. 1.docx");
    let deck = file(dir.path(), "decks/plan.PPTX");
    let shown = letter.display();
    let one = [Named::File(letter.clone())];
    for text in [
        format!("copy the layout from {shown}"),
        format!("copy the layout from {shown}, please"),
        format!("Layout of \"{shown}\" for this"),
        format!("\u{201c}{shown}\u{201d}\u{2009}को ढाँचा लगाउनुहोस्"),
        format!("copy ({shown}) here"),
        format!("copy file:///{shown} here"),
    ] {
        assert_eq!(named_in(&text, None), one, "{text}");
    }
    // Two of them, and one named twice.
    let text = format!("{shown} and {} and \"{shown}\"", deck.display());
    let found = named_in(&text, None);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found.contains(&Named::File(deck.clone())));
    // A name alone is that of a file beside the open one.
    let folder = letter.parent().unwrap();
    assert_eq!(named_in("like \"Letter no. 1.docx\"", Some(folder)), one);
    assert_eq!(named_in("like \"Letter no. 1.docx\"", None), []);
    let beside = named_in("like plan.pptx!", deck.parent());
    assert_eq!(beside.len(), 1, "{beside:?}");

    // A folder with one file that fits, with none and with several.
    let folder = deck.parent().unwrap();
    let text = format!("layout from {} please", folder.display());
    assert_eq!(named_in(&text, None), [Named::File(deck.clone())]);
    file(folder, "~$plan.pptx");
    assert_eq!(named_in(&text, None), [Named::File(deck.clone())]);
    file(folder, "other.docx");
    let several = named_in(&text, None);
    assert!(
        matches!(&several[..], [Named::Not(why)] if why.contains("several files")),
        "{several:?}"
    );

    let gone = format!("from {}", dir.path().join("gone.docx").display());
    assert!(
        matches!(&named_in(&gone, None)[..], [Named::Not(why)] if why.ends_with("was not found."))
    );
    for text in [
        "ratio 3:4 / 5",
        "see https://example.com/a.docx",
        "C: is full",
        "वाक्य मात्र",
        "a.docx",
    ] {
        assert_eq!(named_in(text, None), [], "{text}");
    }
}

#[test]
fn nothing_is_read_without_a_yes() {
    let dir = TestDir::new("given yes");
    let path = dir.path().join("look.docx");
    let mut doc = Doc::new();
    let first = doc.body()[0];
    let text = ed_model::doc_ops::DocOp::insert_text(
        ed_model::doc::Pos::new(first, 0),
        "A secret of the other file",
        Default::default(),
    );
    ed_model::history::Document::apply(&mut doc, &text).unwrap();
    let bytes = crate::files::word_file::WordFile::new()
        .snapshot(&doc)
        .encode();
    fs::write(&path, bytes.unwrap()).unwrap();

    let mut files = Files::default();
    files.give(path.clone()).unwrap();
    files.give(path.clone()).unwrap();
    let rows = files.rows();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].asks && files.waits() && files.ready().is_empty());
    // The model is told how it looks, and not what it says.
    files.answer(rows[0].id, Some(FileUse::LookOnly));
    wait(&mut files);
    let read = files.ready();
    assert_eq!(files.rows()[0].note, "look only");
    let told = format!("{:?}", read[0].told);
    assert!(
        told.contains("Word document") && !told.contains("secret"),
        "{told}"
    );
    assert_eq!(read[0].told.text, None);

    files.take_out(rows[0].id);
    assert!(!files.waits() && files.ready().is_empty());
    files.give(path.clone()).unwrap();
    let id = files.rows()[0].id;
    files.answer(id, Some(FileUse::LookAndText));
    wait(&mut files);
    let text = files.ready()[0].told.text.clone().unwrap();
    assert!(text.contains("A secret"), "{text}");
    // No takes it out.
    let other = dir.path().join("other.docx");
    files.give(other).unwrap();
    let id = files.rows()[1].id;
    files.answer(id, None);
    assert_eq!(files.rows().len(), 1);
    assert!(files.give(PathBuf::from("C:\\a.txt")).is_err());
}

#[test]
fn files_that_cannot_be_read_say_why_in_one_line() {
    let dir = TestDir::new("given bad");
    let damaged = file(dir.path(), "damaged.docx");
    let locked = dir.path().join("locked.xlsx");
    fs::write(&locked, [&COMPOUND[..], b"rest"].concat()).unwrap();
    let pdf = dir.path().join("a.pdf");
    fs::write(&pdf, b"%PDF-1.7 and nothing").unwrap();
    for (path, why) in [
        (&damaged, "damaged"),
        (&locked, "password"),
        (&pdf, "damaged"),
        (&dir.path().join("gone.docx"), "not there"),
    ] {
        let said = read(path, true).err().unwrap();
        assert!(said.contains(why), "{path:?}: {said}");
        assert!(!said.contains('\n') && said.chars().count() < 120, "{said}");
    }
}

/// From the file on the disk to operations on the open document, as the
/// model asks for it: by a number.
#[test]
fn the_look_of_a_file_becomes_a_change_of_the_open_document() {
    use crate::ai::hands::Hands;
    use ed_ai_tools::{LayoutTask, WordHands, WordTask};
    let dir = TestDir::new("given look");
    let path = dir.path().join("wide.docx");
    let mut like = ed_docx::blank();
    like.page.left = 3_000;
    like.theme.colors[4] = 0x8A1538;
    fs::write(&path, ed_docx::save_new(&like).unwrap()).unwrap();
    let read = Arc::new(read(&path, false).unwrap());
    assert_eq!(read.told.look["margins_mm"]["left"], json!(53.0));
    let mut hands = Hands::with_files(vec![read]);
    let own = ed_docx::blank();
    let task = |file| {
        WordTask::Layout(LayoutTask {
            file,
            matches: Vec::new(),
        })
    };
    let done = hands.work(&own, &task(1)).unwrap();
    let mut new = own.clone();
    for op in &done.ops {
        ed_model::history::Document::apply(&mut new, op).unwrap();
    }
    assert_eq!((new.page.left, new.theme.colors[4]), (3_000, 0x8A1538));
    // Only what the user gave has a number.
    assert!(hands.work(&own, &task(2)).is_err());
    assert!(hands.work(&own, &task(0)).is_err());
}

/// A plain presentation gets the master of a given one; a text gives slides
/// its colors and fonts, and says so.
#[test]
fn slides_take_the_look_of_a_given_presentation() {
    use crate::ai::shelf::{Place, Shelf};
    use crate::files::slides_file::blank;
    use ed_ai_tools::SlideTools;
    use ed_model::suggest::Suggestions;
    let dir = TestDir::new("given slides");
    let (mut like, file) = blank();
    for m in like.masters.values_mut() {
        m.name = "Ours".into();
        m.theme.colors[4] = 0x8A1538;
        m.theme.major.latin = "Georgia".into();
    }
    let path = dir.path().join("ours.pptx");
    fs::write(&path, file.snapshot(&like).encode().unwrap()).unwrap();
    let text = dir.path().join("letter.docx");
    let mut letter = ed_docx::blank();
    letter.theme.colors[5] = 0x336699;
    fs::write(&text, ed_docx::save_new(&letter).unwrap()).unwrap();
    let given = vec![
        Arc::new(read(&path, false).unwrap()),
        Arc::new(read(&text, false).unwrap()),
    ];
    assert!(given[0].told.look["layouts"].as_array().unwrap().len() > 3);

    let (pres, own) = blank();
    let shelf = Shelf::new(Place {
        folder: dir.path().join("none"),
        base: own.base(),
        given,
    });
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres, &mut list, "AI")
        .with_templates(&shelf)
        .with_files(2);
    let offered = |t: &SlideTools| {
        t.definitions()
            .iter()
            .any(|d| d.function.name == "take_layout")
    };
    assert!(offered(&tools));
    let done = tools.call("take_layout", r#"{"file": 1}"#).unwrap();
    assert!(done.get("tell_the_user").is_none(), "{done}");
    let theme = |t: &SlideTools| t.scratch().masters.values().next().unwrap().theme.clone();
    let now = theme(&tools);
    assert_eq!(
        (now.colors[4], now.major.latin.as_str()),
        (0x8A1538, "Georgia")
    );
    let done = tools.call("take_layout", r#"{"file": 2}"#).unwrap();
    assert!(
        done["tell_the_user"]
            .as_str()
            .unwrap()
            .contains("colors and fonts")
    );
    assert_eq!(theme(&tools).colors[5], 0x336699);
    assert!(tools.call("take_layout", r#"{"file": 3}"#).is_err());
}
