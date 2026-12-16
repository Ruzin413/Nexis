//! The chat without a window, against the local fake server: no network,
//! no real key, no real credential store or app data folder.

use std::time::Duration;

use ed_ai_client::{ApiKey, Config};
use ed_ai_tools::Selection;
use ed_grid::Book;
use ed_model::history::Document;
use ed_model::sheet::{Cell, CellRef, CellValue, Workbook};
use ed_model::sheet_ops::{Axis, SheetOp};
use ed_model::suggest::Suggestions;
use ed_store::Store;
use ed_ui::Kind;
use ed_ui::chat::{CardState, Entry};

use super::convo::{Conversation, Saved};
use super::fake;
use super::keys::{KeyStore, MemoryKeys};
use super::review::Review;
use super::runner::{self, RunEvent};
use super::saved;

const MODEL: &str = "fake/careful";
const KEY: &str = "sk-or-v1-test-only-key";

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn config(endpoint: &str) -> Config {
    Config {
        endpoint: endpoint.to_owned(),
        ..Config::new(MODEL)
    }
}

fn a1() -> Option<Selection> {
    Some(Selection {
        sheet: 0,
        first: at(0, 0),
        last: at(0, 0),
    })
}

/// Runs a request to the end as the window would, returning the tool
/// descriptions shown while it ran and what to save.
fn run_sheet(
    convo: &mut Conversation,
    book: &Book,
    text: &str,
    retry: bool,
    endpoint: &str,
) -> (Vec<String>, Option<Saved>) {
    let job = convo
        .begin_sheet(text, retry, book, a1(), "AI (fake)")
        .unwrap();
    let run = runner::start(job, config(endpoint), ApiKey::new(KEY));
    finish(convo, book, &run)
}

fn finish(
    convo: &mut Conversation,
    book: &Book,
    run: &runner::RunHandle,
) -> (Vec<String>, Option<Saved>) {
    let mut tools = Vec::new();
    loop {
        let event = run
            .events
            .recv_timeout(Duration::from_secs(20))
            .expect("the request ends");
        match event {
            RunEvent::Done(done) => return (tools, convo.finish(*done, book)),
            RunEvent::Tool(what) => {
                tools.push(what.clone());
                convo.on_event(RunEvent::Tool(what));
            }
            other => convo.on_event(other),
        }
    }
}

fn entries(convo: &Conversation) -> Vec<Entry> {
    convo.view(MODEL).entries
}

fn card_ids(convo: &Conversation) -> Vec<u64> {
    entries(convo)
        .iter()
        .filter_map(|e| match e {
            Entry::Card(c) => Some(c.id),
            _ => None,
        })
        .collect()
}

fn card(convo: &Conversation, id: u64) -> ed_ui::chat::Card {
    convo.review.card(id).unwrap()
}

fn text(book: &Book, row: u32, col: u32) -> Option<CellValue> {
    book.cell(0, at(row, col)).map(|c| c.value.clone())
}

#[test]
fn a_table_with_totals_is_suggested_accepted_and_undone() {
    let server = fake::start(Duration::ZERO).unwrap();
    let mut book = Book::new();
    let mut convo = Conversation::new(Kind::Excel);
    let (tools, saved) = run_sheet(
        &mut convo,
        &book,
        "Make a small table with a total",
        false,
        &server.endpoint,
    );
    assert_eq!(tools, ["Reading A1:D20", "Preparing cells from A1"]);

    // Nothing lands in the book until the user accepts.
    assert!(book.workbook().sheets[0].cells.is_empty());
    let view = convo.view(MODEL);
    assert!(!view.running);
    assert_eq!(view.pending, 1);
    let shown = view.entries;
    assert_eq!(shown.len(), 4, "{shown:?}");
    assert_eq!(
        shown[0],
        Entry::User("Make a small table with a total".into())
    );
    let Entry::Card(c) = &shown[1] else {
        panic!("{:?}", shown[1])
    };
    assert_eq!(c.title.as_ref(), "Set Sheet1!A1:B4");
    assert_eq!(c.state, CardState::Pending);
    let rows: Vec<(&str, &str, &str)> = c
        .rows
        .iter()
        .map(|r| (r.place.as_ref(), r.old.as_ref(), r.new.as_ref()))
        .collect();
    assert_eq!(
        rows,
        [
            ("A1", "(empty)", "Item"),
            ("B1", "(empty)", "Amount"),
            ("A2", "(empty)", "Apples"),
            ("B2", "(empty)", "12"),
            ("A3", "(empty)", "Pears"),
        ]
    );
    assert_eq!(c.more, 3);
    assert_eq!(
        shown[2],
        Entry::Assistant(
            "I proposed a small table with a total in B4. Review it and accept or reject it."
                .into()
        )
    );
    assert_eq!(
        shown[3],
        Entry::Note("Cost: $0.002 \u{b7} 540 tokens".into())
    );

    // The grid shows the proposed cells, the total computed.
    let pending = convo.review.pending_cells(&book);
    assert_eq!(pending.len(), 8);
    let total = pending.iter().find(|p| p.at == at(3, 1)).unwrap();
    assert_eq!((total.text.as_str(), total.right), ("42", true));
    assert_eq!(
        convo.review.area(c.id),
        Some((0, ed_grid::Rect::spanning(at(0, 0), at(3, 1))))
    );

    // Accept: one undo step, formulas calculated.
    convo.review.accept(c.id, &mut book).unwrap();
    assert_eq!(text(&book, 0, 0), Some(CellValue::Text("Item".into())));
    assert_eq!(text(&book, 3, 1), Some(CellValue::Number(42.0)));
    assert_eq!(
        book.cell(0, at(3, 1)).unwrap().formula.as_deref(),
        Some("SUM(B2:B3)")
    );
    assert_eq!(book.undo_label(), Some("Set Sheet1!A1:B4"));
    assert_eq!(card(&convo, c.id).state, CardState::Accepted);
    assert!(convo.review.pending_cells(&book).is_empty());
    assert!(book.undo());
    assert!(book.workbook().sheets[0].cells.is_empty());
    assert!(!book.can_undo());

    // The key went in a header only, never in a body.
    let bodies = server.bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 3);
    assert!(bodies.iter().all(|b| !b.contains(KEY)));
    assert!(bodies[0].contains("Selected: Sheet1!A1"));

    // Saved and reopened, the conversation reads the same and continues.
    let mut store = Store::in_memory().unwrap();
    saved::save(&mut store, &mut convo, saved.unwrap(), MODEL, None, 1_000).unwrap();
    let id = convo.chat_id.unwrap();
    assert_eq!(
        store.list_chats().unwrap()[0].title,
        "Make a small table with a total"
    );
    let messages = saved::load(&store, id).unwrap();
    assert_eq!(messages.len(), 7);
    assert_eq!(messages[2].tool_calls[0].function.name, "read_range");
    let mut reopened = saved::reopen(&store, id).unwrap();
    assert_eq!(reopened.kind, Kind::Excel);
    assert_eq!(
        entries(&reopened),
        [
            Entry::User("Make a small table with a total".into()),
            Entry::Assistant(
                "I proposed a small table with a total in B4. Review it and accept or reject it."
                    .into()
            ),
            Entry::Note("Cost of this chat so far: $0.002".into()),
        ]
    );
    let (_, more) = run_sheet(&mut reopened, &book, "Again", false, &server.endpoint);
    let more = more.unwrap();
    // Only the new exchange is added to the saved chat.
    assert_eq!(more.messages.len(), 6);
    let next = server.bodies.lock().unwrap()[3].clone();
    assert!(next.contains("Make a small table with a total"));
}

#[test]
fn inserting_rows_makes_suggestions_outdated() {
    let server = fake::start(Duration::ZERO).unwrap();
    let mut book = Book::new();
    let mut convo = Conversation::new(Kind::Excel);
    run_sheet(&mut convo, &book, "Table", false, &server.endpoint);
    let id = card_ids(&convo)[0];
    book.insert(0, Axis::Rows, 0, 1).unwrap();
    convo.review.check(&book);
    let c = card(&convo, id);
    assert_eq!(c.state, CardState::Outdated);
    assert!(
        c.message
            .unwrap()
            .contains("rows, columns or sheets changed")
    );
    assert!(convo.review.accept(id, &mut book).is_err());
    assert!(convo.review.accept_all(&mut book).is_ok_and(|n| n == 0));
    assert!(convo.review.pending_cells(&book).is_empty());
    assert!(book.workbook().sheets[0].cells.is_empty());
    assert_eq!(convo.view(MODEL).pending, 0);
}

#[test]
fn editing_a_suggested_cell_makes_it_outdated() {
    let server = fake::start(Duration::ZERO).unwrap();
    let mut book = Book::new();
    let mut convo = Conversation::new(Kind::Excel);
    run_sheet(&mut convo, &book, "Table", false, &server.endpoint);
    let id = card_ids(&convo)[0];
    // An edit elsewhere changes nothing.
    book.enter(0, at(10, 5), "elsewhere").unwrap();
    convo.review.check(&book);
    assert_eq!(card(&convo, id).state, CardState::Pending);
    book.enter(0, at(1, 0), "Plums").unwrap();
    convo.review.check(&book);
    let c = card(&convo, id);
    assert_eq!(c.state, CardState::Outdated);
    assert_eq!(
        c.message.unwrap().as_ref(),
        "Outdated: A2 was changed since this was suggested."
    );
}

#[test]
fn a_conflict_on_accept_says_what_changed_and_leaves_the_sheet() {
    let server = fake::start(Duration::ZERO).unwrap();
    let mut book = Book::new();
    let mut convo = Conversation::new(Kind::Excel);
    run_sheet(&mut convo, &book, "Table", false, &server.endpoint);
    let id = card_ids(&convo)[0];
    // Accepted before the outdated check ran: the accept itself refuses.
    book.enter(0, at(1, 1), "5").unwrap();
    let before = book.workbook().clone();
    let error = convo.review.accept(id, &mut book).unwrap_err();
    assert_eq!(
        error,
        "Not accepted: B2 changed since this was suggested. It was (empty), now 5."
    );
    assert_eq!(book.workbook(), &before);
    assert_eq!(book.undo_label(), Some("Typing"));
    assert_eq!(card(&convo, id).message.unwrap().as_ref(), error);
}

/// Proposes groups of operations the way the tools do: each against a
/// copy that already has the earlier ones applied.
fn batch(review: &mut Review, book: &Book, groups: Vec<(&str, Vec<SheetOp>)>) -> Vec<u64> {
    let snapshot = book.workbook().clone();
    let mut scratch: Workbook = snapshot.clone();
    let mut list = Suggestions::new();
    let b = review.open_batch(snapshot, book.structure_version());
    let mut cards = Vec::new();
    for (label, ops) in groups {
        let id = list
            .propose(&mut scratch, label, "AI", ops.clone())
            .unwrap();
        for op in &ops {
            scratch.apply(op).unwrap();
        }
        cards.push(review.add(b, id, label));
    }
    review.fill(b, list, book);
    cards
}

fn insert_row() -> SheetOp {
    SheetOp::insert(0, Axis::Rows, 0, 1).rewriting(ed_grid::rewrite_formula)
}

fn set(row: u32, col: u32, v: &str) -> SheetOp {
    SheetOp::set_cell(
        0,
        at(row, col),
        Cell {
            value: CellValue::Text(v.into()),
            ..Cell::default()
        },
    )
}

fn state(review: &Review, id: u64) -> CardState {
    review.card(id).unwrap().state
}

#[test]
fn suggestions_after_a_row_insert_wait_for_it() {
    let mut book = Book::new();
    book.enter(0, at(0, 0), "Data").unwrap();
    let mut review = Review::default();
    let ids = batch(
        &mut review,
        &book,
        vec![
            ("Insert 1 row", vec![insert_row()]),
            ("Set A1", vec![set(0, 0, "Title")]),
        ],
    );
    // The title assumes the inserted row: it cannot go first, and the grid
    // does not show it in the wrong place meanwhile.
    let error = review.accept(ids[1], &mut book).unwrap_err();
    assert!(
        error.contains("Accept \u{201c}Insert 1 row\u{201d} first"),
        "{error}"
    );
    assert!(review.pending_cells(&book).is_empty());
    review.accept(ids[0], &mut book).unwrap();
    assert_eq!(state(&review, ids[1]), CardState::Pending);
    assert_eq!(review.pending_cells(&book).len(), 1);
    review.accept(ids[1], &mut book).unwrap();
    assert_eq!(text(&book, 0, 0), Some(CellValue::Text("Title".into())));
    assert_eq!(text(&book, 1, 0), Some(CellValue::Text("Data".into())));
    assert!(book.undo() && book.undo());
    assert_eq!(text(&book, 0, 0), Some(CellValue::Text("Data".into())));
}

#[test]
fn rejecting_a_row_insert_outdates_what_builds_on_it() {
    let mut book = Book::new();
    let mut review = Review::default();
    let ids = batch(
        &mut review,
        &book,
        vec![
            ("Insert 1 row", vec![insert_row()]),
            ("Set A1", vec![set(0, 0, "Title")]),
        ],
    );
    review.reject(ids[0], &book);
    assert_eq!(state(&review, ids[1]), CardState::Outdated);
    assert!(review.accept(ids[1], &mut book).is_err());
}

#[test]
fn accept_all_is_one_step_and_skips_batches_a_row_insert_moved() {
    let mut book = Book::new();
    let mut review = Review::default();
    let first = batch(
        &mut review,
        &book,
        vec![
            ("Set C1", vec![set(0, 2, "early")]),
            ("Insert 1 row", vec![insert_row()]),
            ("Set A1", vec![set(0, 0, "Title")]),
        ],
    );
    // A second request made from the same, unchanged sheet.
    let second = batch(
        &mut review,
        &book,
        vec![("Set B5", vec![set(4, 1, "late")])],
    );
    assert_eq!(review.accept_all(&mut book), Ok(3));
    assert_eq!(text(&book, 0, 0), Some(CellValue::Text("Title".into())));
    assert_eq!(text(&book, 1, 2), Some(CellValue::Text("early".into())));
    assert!(
        first
            .iter()
            .all(|&id| state(&review, id) == CardState::Accepted)
    );
    // B5 meant the old row 5; the insert moved it, so it is not applied.
    assert_eq!(state(&review, second[0]), CardState::Outdated);
    assert_eq!(book.undo_label(), Some("Accept all suggestions"));
    assert!(book.undo());
    assert!(book.workbook().sheets[0].cells.is_empty());
}

#[test]
fn reject_all_clears_the_highlights() {
    let mut book = Book::new();
    let mut review = Review::default();
    let ids = batch(
        &mut review,
        &book,
        vec![
            ("Set A1", vec![set(0, 0, "x")]),
            ("Set A2", vec![set(1, 0, "y")]),
        ],
    );
    assert_eq!(review.pending_cells(&book).len(), 2);
    review.reject_all();
    assert!(review.pending_cells(&book).is_empty());
    assert!(
        ids.iter()
            .all(|&id| state(&review, id) == CardState::Rejected)
    );
    assert_eq!(review.accept_all(&mut book), Ok(0));
}

#[test]
fn the_word_chat_answers_without_tools_and_notes_a_shortened_text() {
    let server = fake::start(Duration::ZERO).unwrap();
    let book = Book::new();
    let mut convo = Conversation::new(Kind::Word);
    // A sheet request is refused on the Word page.
    assert!(convo.begin_sheet("x", false, &book, None, "AI").is_err());
    let document = "शब्द word ".repeat(6_000);
    let job = convo.begin_word("What is this?", false, &document).unwrap();
    let run = runner::start(job, config(&server.endpoint), ApiKey::new(KEY));
    let (tools, saved) = finish(&mut convo, &book, &run);
    assert!(tools.is_empty());
    let shown = entries(&convo);
    assert_eq!(shown[0], Entry::User("What is this?".into()));
    let Entry::Note(note) = &shown[1] else {
        panic!("{:?}", shown[1])
    };
    assert!(
        note.starts_with("The document is long, so only its first 39,"),
        "{note}"
    );
    assert_eq!(
        shown[2],
        Entry::Assistant(
            "This is the fake model. It read the document text but cannot change the document."
                .into()
        )
    );
    let body = server.bodies.lock().unwrap()[0].clone();
    assert!(!body.contains("\"tools\""));
    assert!(body.contains("cannot change the document"));

    let mut store = Store::in_memory().unwrap();
    saved::save(&mut store, &mut convo, saved.unwrap(), MODEL, None, 5).unwrap();
    let id = convo.chat_id.unwrap();
    assert_eq!(saved::reopen(&store, id).unwrap().kind, Kind::Word);
    assert_eq!(saved::history(&store, Kind::Word, Some(id), 5).len(), 1);
    assert!(saved::history(&store, Kind::Excel, None, 5).is_empty());
}

#[test]
fn a_failed_request_can_be_tried_again_in_place() {
    // Nothing listens on this port.
    let closed = {
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        format!("http://{}/api/v1/chat/completions", l.local_addr().unwrap())
    };
    let book = Book::new();
    let mut convo = Conversation::new(Kind::Excel);
    let (_, saved) = run_sheet(&mut convo, &book, "Table", false, &closed);
    assert!(saved.is_none());
    let view = convo.view(MODEL);
    assert!(view.can_retry);
    assert_eq!(
        view.entries[1],
        Entry::Error(
            "Could not reach OpenRouter. Check your internet connection and try again.".into()
        )
    );
    assert_eq!(convo.retry_text().as_deref(), Some("Table"));

    let server = fake::start(Duration::ZERO).unwrap();
    let (_, saved) = run_sheet(&mut convo, &book, "Table", true, &server.endpoint);
    let saved = saved.unwrap();
    let shown = entries(&convo);
    assert_eq!(shown[0], Entry::User("Table".into()));
    assert!(matches!(shown[1], Entry::Card(_)));
    assert!(!shown.iter().any(|e| matches!(e, Entry::Error(_))));
    assert!(!convo.view(MODEL).can_retry);
    // The failed attempt left nothing in the conversation sent on.
    assert_eq!(saved.messages.len(), 7);
}

#[test]
fn stopping_ends_the_request_and_the_chat_goes_on() {
    let server = fake::start(Duration::from_millis(300)).unwrap();
    let book = Book::new();
    let mut convo = Conversation::new(Kind::Excel);
    let job = convo
        .begin_sheet("Table", false, &book, a1(), "AI")
        .unwrap();
    let run = runner::start(job, config(&server.endpoint), ApiKey::new(KEY));
    convo.stopping();
    assert_eq!(convo.view(MODEL).activity.as_deref(), Some("Stopping"));
    run.cancel();
    let (_, saved) = finish(&mut convo, &book, &run);
    assert!(saved.is_none());
    let shown = entries(&convo);
    let Some(Entry::Note(note)) = shown.last() else {
        panic!("{shown:?}")
    };
    assert!(note.starts_with("Stopped."), "{note}");
    assert!(!convo.view(MODEL).running);
    let fast = fake::start(Duration::ZERO).unwrap();
    let (_, saved) = run_sheet(&mut convo, &book, "Again", false, &fast.endpoint);
    assert_eq!(saved.unwrap().messages.len(), 7);
}

#[test]
fn a_new_request_waits_for_the_running_one() {
    let server = fake::start(Duration::from_millis(50)).unwrap();
    let book = Book::new();
    let mut convo = Conversation::new(Kind::Excel);
    let job = convo.begin_sheet("One", false, &book, a1(), "AI").unwrap();
    assert!(convo.begin_sheet("Two", false, &book, a1(), "AI").is_err());
    let run = runner::start(job, config(&server.endpoint), ApiKey::new(KEY));
    // Dropping the handle, as closing the window or a new chat does,
    // cancels the request.
    drop(run);
    assert!(convo.is_running());
}

#[test]
fn keys_in_memory_never_touch_the_system_store() {
    let keys = MemoryKeys::default();
    assert_eq!(keys.load().unwrap(), None);
    keys.save(&ApiKey::new(" sk-or-v1-abc \n")).unwrap();
    assert_eq!(keys.load().unwrap(), Some(ApiKey::new("sk-or-v1-abc")));
    assert!(!format!("{:?}", keys.load().unwrap()).contains("abc"));
    keys.remove().unwrap();
    assert_eq!(keys.load().unwrap(), None);
}
