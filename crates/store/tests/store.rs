//! Behaviour of the store, checked through its public API and, where the file
//! itself matters, by reading the database file with plain SQLite.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use ed_store::{DocId, NewMessage, Role, SCHEMA_VERSION, Store, StoreError};
use proptest::prelude::*;
use rusqlite::Connection;
use serde_json::json;

/// The schema as version 1 wrote it, so a migration can be tested against a
/// file that this build did not create.
const V1_SCHEMA: &str = "
CREATE TABLE chats (
    id            INTEGER PRIMARY KEY,
    title         TEXT    NOT NULL,
    document_path TEXT,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
);
CREATE TABLE messages (
    id                INTEGER PRIMARY KEY,
    chat_id           INTEGER NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
    role              TEXT    NOT NULL,
    content           TEXT    NOT NULL,
    tool_calls        TEXT,
    tool_call_id      TEXT,
    model             TEXT,
    prompt_tokens     INTEGER NOT NULL DEFAULT 0,
    completion_tokens INTEGER NOT NULL DEFAULT 0,
    created_at        INTEGER NOT NULL
);
CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE recent_files (
    path      TEXT PRIMARY KEY COLLATE NOCASE,
    opened_at INTEGER NOT NULL,
    pinned    INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE autosave (
    doc_kind         INTEGER NOT NULL,
    doc_key          TEXT    NOT NULL,
    doc_label        TEXT    NOT NULL,
    bytes            BLOB    NOT NULL,
    saved_at         INTEGER NOT NULL,
    file_modified_at INTEGER,
    PRIMARY KEY (doc_kind, doc_key)
);
";

/// A folder under the operating system's temporary directory, removed when the
/// test ends.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let name = format!(
            "ed-store-{}-{label}-{nanos}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).expect("create the temporary folder");
        TempDir { path }
    }

    fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    fn db(&self) -> PathBuf {
        self.join("store.db")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn paths(files: &[ed_store::RecentFile]) -> Vec<String> {
    files.iter().map(|file| file.path.clone()).collect()
}

fn chat_ids(store: &Store) -> Vec<i64> {
    store
        .list_chats()
        .expect("list chats")
        .into_iter()
        .map(|chat| chat.id)
        .collect()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

#[test]
fn reopening_a_file_keeps_everything() {
    let dir = TempDir::new("reopen");
    let path = dir.db();

    let (chat_id, message_id) = {
        let mut store = Store::open(&path).expect("open");
        let chat_id = store
            .create_chat("Budget", Some(r"C:\Docs\Budget.xlsx"), 1_000)
            .expect("create chat");

        let mut message = NewMessage::new(Role::User, "add a total row", 1_001);
        message.model = Some("openrouter/test".to_owned());
        message.prompt_tokens = 12;
        message.completion_tokens = 34;
        message.cost = 0.0025;
        let message_id = store.append_message(chat_id, message).expect("append");

        store
            .set_setting("editor.font_size", &json!(14))
            .expect("set setting");
        store
            .touch_recent_file(r"C:\Docs\Budget.xlsx", 1_002)
            .expect("touch recent");
        store
            .save_recovery(
                &DocId::path(r"C:\Docs\Budget.xlsx"),
                b"copy-1",
                1_003,
                Some(900),
            )
            .expect("save recovery");
        (chat_id, message_id)
    };

    let store = Store::open(&path).expect("reopen");
    assert_eq!(store.schema_version().expect("version"), SCHEMA_VERSION);

    let chats = store.list_chats().expect("list chats");
    assert_eq!(chats.len(), 1);
    assert_eq!(chats[0].id, chat_id);
    assert_eq!(chats[0].title, "Budget");
    assert_eq!(
        chats[0].document_path.as_deref(),
        Some(r"C:\Docs\Budget.xlsx")
    );
    assert_eq!(chats[0].created_at, 1_000);

    let messages = store.messages(chat_id).expect("messages");
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].id, message_id);
    assert_eq!(messages[0].content, "add a total row");
    assert_eq!(messages[0].model.as_deref(), Some("openrouter/test"));
    assert_eq!(messages[0].prompt_tokens, 12);
    assert_eq!(messages[0].completion_tokens, 34);
    assert_eq!(messages[0].cost, 0.0025);
    assert_eq!(messages[0].created_at, 1_001);

    assert_eq!(
        store.get_setting("editor.font_size").expect("get setting"),
        Some(json!(14))
    );
    assert_eq!(
        paths(&store.list_recent_files(10).expect("recent")),
        [r"C:\Docs\Budget.xlsx"]
    );

    let copy = store
        .load_recovery(&DocId::path(r"C:\Docs\Budget.xlsx"))
        .expect("load recovery")
        .expect("a copy is there");
    assert_eq!(copy.bytes, b"copy-1");
    assert_eq!(copy.saved_at, 1_003);
    assert_eq!(copy.file_modified_at, Some(900));
}

#[test]
fn the_file_uses_write_ahead_logging() {
    let dir = TempDir::new("wal");
    let path = dir.db();

    {
        let mut store = Store::open(&path).expect("open");
        store.create_chat("Anything", None, 1).expect("create chat");
    }

    let conn = Connection::open(&path).expect("open the file directly");
    let mode: String = conn
        .pragma_query_one(None, "journal_mode")
        .expect("journal mode");
    assert_eq!(mode, "wal");
}

#[test]
fn an_in_memory_store_works_and_is_separate() {
    let mut first = Store::in_memory().expect("first store");
    let second = Store::in_memory().expect("second store");

    let chat = first.create_chat("Memory", None, 10).expect("create chat");
    first
        .append_message(chat, NewMessage::new(Role::User, "kept", 11))
        .expect("append");

    assert_eq!(first.messages(chat).expect("messages").len(), 1);
    assert!(second.list_chats().expect("list chats").is_empty());
    assert_eq!(second.schema_version().expect("version"), SCHEMA_VERSION);
}

#[test]
fn chats_are_ordered_by_their_latest_activity() {
    let mut store = Store::in_memory().expect("in-memory store");
    let first = store.create_chat("First", None, 300).expect("create");
    let second = store.create_chat("Second", None, 200).expect("create");
    let third = store.create_chat("Third", None, 100).expect("create");

    assert_eq!(chat_ids(&store), [first, second, third]);

    store
        .append_message(third, NewMessage::new(Role::User, "hello", 400))
        .expect("append");
    assert_eq!(chat_ids(&store), [third, first, second]);

    // An older message does not move the chat backwards.
    store
        .append_message(third, NewMessage::new(Role::User, "written earlier", 50))
        .expect("append");
    assert_eq!(chat_ids(&store), [third, first, second]);
    assert_eq!(
        store
            .get_chat(third)
            .expect("get chat")
            .expect("chat")
            .updated_at,
        400
    );

    store
        .rename_chat(second, "Second, renamed", 500)
        .expect("rename");
    let chats = store.list_chats().expect("list chats");
    assert_eq!(chats[0].id, second);
    assert_eq!(chats[0].title, "Second, renamed");
    assert_eq!(chats[0].updated_at, 500);
    assert_eq!(chats[0].created_at, 200);
}

#[test]
fn deleting_a_chat_deletes_its_messages() {
    let dir = TempDir::new("delete");
    let path = dir.db();

    {
        let mut store = Store::open(&path).expect("open");
        let chat = store.create_chat("One", None, 10).expect("create");
        store
            .append_message(chat, NewMessage::new(Role::User, "hi", 11))
            .expect("append");
        store
            .append_message(chat, NewMessage::new(Role::Assistant, "hello", 12))
            .expect("append");
        assert_eq!(store.messages(chat).expect("messages").len(), 2);

        store.delete_chat(chat).expect("delete chat");

        assert!(store.messages(chat).expect("messages").is_empty());
        assert!(store.list_chats().expect("list chats").is_empty());
        assert!(matches!(
            store.delete_chat(chat),
            Err(StoreError::NoSuchChat(id)) if id == chat
        ));
    }

    let conn = Connection::open(&path).expect("open the file directly");
    let remaining: i64 = conn
        .query_row("SELECT COUNT(*) FROM messages", [], |row| row.get(0))
        .expect("count messages");
    assert_eq!(remaining, 0, "the messages must be gone with the chat");
}

#[test]
fn messages_keep_their_fields_and_roles() {
    let mut store = Store::in_memory().expect("in-memory store");
    let chat = store.create_chat("Roles", None, 1).expect("create");

    for (index, role) in [Role::System, Role::User, Role::Assistant, Role::Tool]
        .into_iter()
        .enumerate()
    {
        let mut message = NewMessage::new(role, format!("message {index}"), 10 + index as i64);
        message.prompt_tokens = index as u32 * 3;
        message.completion_tokens = index as u32 * 5;
        store.append_message(chat, message).expect("append");
    }

    let read = store.messages(chat).expect("messages");
    assert_eq!(
        read.iter().map(|message| message.role).collect::<Vec<_>>(),
        [Role::System, Role::User, Role::Assistant, Role::Tool]
    );
    assert_eq!(read[3].prompt_tokens, 9);
    assert_eq!(read[3].completion_tokens, 15);
    assert_eq!(read[3].tool_calls, None);
    assert_eq!(read[3].tool_call_id, None);
    assert!(read.windows(2).all(|pair| pair[0].id < pair[1].id));

    assert!(matches!(
        store.append_message(9_999, NewMessage::new(Role::User, "gone", 1)),
        Err(StoreError::NoSuchChat(9_999))
    ));
    assert!(matches!(
        store.rename_chat(9_999, "gone", 1),
        Err(StoreError::NoSuchChat(9_999))
    ));
}

#[test]
fn a_chat_totals_the_cost_of_its_messages() {
    let mut store = Store::in_memory().expect("in-memory store");
    let chat = store.create_chat("Costs", None, 1).expect("create");
    let empty = store.create_chat("Empty", None, 2).expect("create");
    assert_eq!(store.chat_cost(chat).expect("cost"), 0.0);
    assert_eq!(store.chat_cost(empty).expect("cost"), 0.0);

    for (index, cost) in [0.0015, 0.0025, 0.0001].into_iter().enumerate() {
        let mut message = NewMessage::new(
            Role::Assistant,
            format!("answer {index}"),
            100 + index as i64,
        );
        message.cost = cost;
        message.model = Some("openrouter/test".to_owned());
        store.append_message(chat, message).expect("append");
    }

    let total = store.chat_cost(chat).expect("cost");
    assert!((total - 0.0041).abs() < 1e-12, "cost was {total}");
    assert_eq!(store.chat_cost(empty).expect("cost"), 0.0);

    store.delete_chat(chat).expect("delete chat");
    assert_eq!(store.chat_cost(chat).expect("cost"), 0.0);
}

#[test]
fn text_with_quotes_emoji_and_devanagari_survives() {
    let mut store = Store::in_memory().expect("in-memory store");
    let title = "नमस्ते \"chat\" 😀";
    let chat = store
        .create_chat(title, Some(r"C:\Docs\नमस्ते.docx"), 1)
        .expect("create");

    let content = "He said \"it's fine\" — नमस्ते, धन्यवाद 😀🎉 क्ष त्र ज्ञ श्र\n\
                   second line; --not a comment; ?1 'quoted'";
    let tool_calls = json!([{
        "id": "call_1",
        "type": "function",
        "function": { "name": "get_outline", "arguments": "{\"heading\": \"😀 'नमस्ते'\", \"count\": 2}" }
    }]);

    let mut message = NewMessage::new(Role::Assistant, content, 2);
    message.tool_calls = Some(tool_calls.clone());
    message.tool_call_id = Some("call_1".to_owned());
    store.append_message(chat, message).expect("append message");

    let read = store.messages(chat).expect("messages");
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].content, content);
    assert_eq!(read[0].tool_calls, Some(tool_calls));
    assert_eq!(read[0].tool_call_id.as_deref(), Some("call_1"));
    assert_eq!(store.list_chats().expect("chats")[0].title, title);
    assert_eq!(
        store.list_chats().expect("chats")[0]
            .document_path
            .as_deref(),
        Some(r"C:\Docs\नमस्ते.docx")
    );
}

#[test]
fn settings_round_trip_and_remove() {
    let mut store = Store::in_memory().expect("in-memory store");
    assert_eq!(store.get_setting("missing").expect("get"), None);

    store
        .set_setting("ai.model", &json!("openrouter/one"))
        .expect("set");
    store
        .set_setting("ai.max_tokens", &json!(2048))
        .expect("set");
    store
        .set_setting("ai.model", &json!("openrouter/two"))
        .expect("set again");

    assert_eq!(
        store.get_setting("ai.model").expect("get"),
        Some(json!("openrouter/two"))
    );
    assert_eq!(
        store.get_setting("ai.max_tokens").expect("get"),
        Some(json!(2048))
    );

    let nested = json!({"nested": [1, 2, {"deep": null}], "flag": true, "text": "नमस्ते"});
    store.set_setting("editor", &nested).expect("set object");
    assert_eq!(store.get_setting("editor").expect("get"), Some(nested));

    assert!(store.remove_setting("ai.model").expect("remove"));
    assert_eq!(store.get_setting("ai.model").expect("get"), None);
    assert!(!store.remove_setting("ai.model").expect("remove again"));
}

#[test]
fn secret_keys_are_refused_and_never_written() {
    const SECRET_VALUE: &str = "sk-or-v1-SECRETVALUE-1234567890";

    let dir = TempDir::new("secrets");
    let path = dir.db();

    {
        let mut store = Store::open(&path).expect("open");

        // A token budget is an ordinary setting.
        store
            .set_setting("ai.max_tokens", &json!(4096))
            .expect("max_tokens is allowed");

        for key in [
            "openrouter_api_key",
            "OPENROUTER-APIKEY",
            "session_token",
            "Client_Secret",
            "db.password",
            "max_tokens_api_key",
            "Token",
        ] {
            let error = store
                .set_setting(key, &json!(SECRET_VALUE))
                .expect_err("the key must be refused");
            assert!(
                matches!(error, StoreError::SecretKey(_)),
                "{key} gave {error}"
            );
        }

        assert_eq!(store.get_setting("openrouter_api_key").expect("get"), None);
    }

    let mut bytes = fs::read(&path).expect("read the store file");
    if let Ok(log) = fs::read(dir.join("store.db-wal")) {
        bytes.extend_from_slice(&log);
    }
    assert!(
        !contains(&bytes, SECRET_VALUE.as_bytes()),
        "the secret value reached the file"
    );
    assert!(
        !contains(&bytes, b"openrouter_api_key"),
        "the secret key reached the file"
    );
    assert!(
        contains(&bytes, b"max_tokens"),
        "the setting that was allowed should be in the file"
    );
}

// Only Windows takes names that differ in case for one file.
#[cfg(windows)]
#[test]
fn recent_files_treat_case_different_paths_as_one_file() {
    let mut store = Store::in_memory().expect("in-memory store");
    store
        .touch_recent_file(r"C:\Docs\Report.docx", 100)
        .expect("touch");
    store
        .touch_recent_file(r"c:\docs\report.DOCX", 200)
        .expect("touch again");

    let files = store.list_recent_files(10).expect("list");
    assert_eq!(files.len(), 1, "one file, not two: {files:?}");
    assert_eq!(files[0].path, r"C:\Docs\Report.docx");
    assert_eq!(files[0].opened_at, 200);
    assert!(!files[0].pinned);

    assert!(
        store
            .set_recent_file_pinned(r"C:\DOCS\REPORT.docx", true)
            .expect("pin")
    );
    assert!(store.list_recent_files(10).expect("list")[0].pinned);

    assert!(
        store
            .remove_recent_file(r"c:\docs\report.docx")
            .expect("remove")
    );
    assert!(store.list_recent_files(10).expect("list").is_empty());
    assert!(
        !store
            .remove_recent_file(r"C:\Docs\Report.docx")
            .expect("remove again")
    );
    assert!(
        !store
            .set_recent_file_pinned(r"C:\nowhere.docx", true)
            .expect("pin an absent file")
    );
}

#[test]
fn recent_files_are_newest_first_with_pinned_on_top() {
    let mut store = Store::in_memory().expect("in-memory store");
    store.touch_recent_file(r"C:\a.docx", 100).expect("touch");
    store.touch_recent_file(r"C:\b.xlsx", 300).expect("touch");
    store.touch_recent_file(r"C:\c.pdf", 200).expect("touch");

    assert_eq!(
        paths(&store.list_recent_files(10).expect("list")),
        [r"C:\b.xlsx", r"C:\c.pdf", r"C:\a.docx"]
    );

    assert!(
        store
            .set_recent_file_pinned(r"C:\a.docx", true)
            .expect("pin")
    );
    assert_eq!(
        paths(&store.list_recent_files(10).expect("list")),
        [r"C:\a.docx", r"C:\b.xlsx", r"C:\c.pdf"]
    );

    assert_eq!(store.list_recent_files(2).expect("limited list").len(), 2);
    assert!(store.list_recent_files(0).expect("empty list").is_empty());
}

#[test]
fn recovery_copies_replace_earlier_ones() {
    let mut store = Store::in_memory().expect("in-memory store");
    let doc = DocId::path(r"C:\Docs\Thesis.docx");
    assert_eq!(store.load_recovery(&doc).expect("load"), None);

    store
        .save_recovery(&doc, b"first", 1_000, Some(900))
        .expect("save");
    store
        .save_recovery(&doc, b"second", 2_000, Some(1_500))
        .expect("save again");

    let copy = store.load_recovery(&doc).expect("load").expect("a copy");
    assert_eq!(copy.bytes, b"second");
    assert_eq!(copy.saved_at, 2_000);
    assert_eq!(copy.file_modified_at, Some(1_500));
    assert_eq!(copy.doc, doc);

    let other_case = DocId::path(r"c:\docs\THESIS.docx");
    let other = store.load_recovery(&other_case).expect("load");
    // Elsewhere it is another file, whose copy must not come up here.
    match cfg!(windows) {
        true => assert_eq!(other.expect("same copy").bytes, b"second"),
        false => assert_eq!(other, None),
    }

    let entries = store.list_recoveries().expect("list");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].doc, doc);
    assert_eq!(entries[0].size, 6);

    // A never-saved document with the same text is a different document.
    let unsaved = DocId::unsaved(r"C:\Docs\Thesis.docx");
    store
        .save_recovery(&unsaved, b"untitled", 3_000, None)
        .expect("save unsaved");

    let entries = store.list_recoveries().expect("list");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].doc, unsaved);
    assert_eq!(entries[0].size, 8);
    assert_eq!(entries[0].file_modified_at, None);
    assert_eq!(entries[1].doc, doc);

    assert!(store.delete_recovery(&doc).expect("delete"));
    assert!(!store.delete_recovery(&doc).expect("delete again"));
    assert_eq!(store.list_recoveries().expect("list").len(), 1);
    assert_eq!(
        store
            .load_recovery(&unsaved)
            .expect("load")
            .expect("copy")
            .bytes,
        b"untitled"
    );
}

#[test]
fn an_older_database_is_migrated_and_keeps_its_rows() {
    let dir = TempDir::new("migrate");
    let path = dir.db();

    {
        let conn = Connection::open(&path).expect("open a version 1 file");
        conn.execute_batch(V1_SCHEMA).expect("version 1 schema");
        conn.execute(
            "INSERT INTO chats (id, title, document_path, created_at, updated_at) \
             VALUES (1, 'Old chat', 'C:\\Docs\\old.docx', 100, 200)",
            [],
        )
        .expect("insert chat");
        conn.execute(
            "INSERT INTO messages (id, chat_id, role, content, tool_calls, tool_call_id, \
             model, prompt_tokens, completion_tokens, created_at) \
             VALUES (1, 1, 'user', 'from version one', NULL, NULL, 'old/model', 5, 6, 150)",
            [],
        )
        .expect("insert message");
        conn.pragma_update(None, "user_version", 1)
            .expect("mark as version 1");
    }

    let store = Store::open(&path).expect("open the old file");
    assert_eq!(store.schema_version().expect("version"), SCHEMA_VERSION);

    let chats = store.list_chats().expect("list chats");
    assert_eq!(chats.len(), 1);
    assert_eq!(chats[0].title, "Old chat");
    assert_eq!(chats[0].document_path.as_deref(), Some(r"C:\Docs\old.docx"));
    assert_eq!(chats[0].created_at, 100);
    assert_eq!(chats[0].updated_at, 200);

    let messages = store.messages(1).expect("messages");
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].content, "from version one");
    assert_eq!(messages[0].model.as_deref(), Some("old/model"));
    assert_eq!(messages[0].prompt_tokens, 5);
    assert_eq!(messages[0].completion_tokens, 6);
    assert_eq!(
        messages[0].cost, 0.0,
        "an old message cost nothing to record"
    );
    assert_eq!(store.chat_cost(1).expect("cost"), 0.0);
}

#[test]
fn a_newer_database_is_refused_and_left_alone() {
    let dir = TempDir::new("newer");
    let path = dir.db();

    {
        let conn = Connection::open(&path).expect("open a future file");
        conn.execute_batch(
            "CREATE TABLE later (id INTEGER PRIMARY KEY, note TEXT);
             INSERT INTO later (note) VALUES ('written by a newer app');",
        )
        .expect("future schema");
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .expect("mark as newer");
    }

    let before = fs::read(&path).expect("read before");
    match Store::open(&path) {
        Ok(_) => panic!("a newer file must not be opened"),
        Err(StoreError::NewerSchema { found, supported }) => {
            assert_eq!(found, SCHEMA_VERSION + 1);
            assert_eq!(supported, SCHEMA_VERSION);
        }
        Err(other) => panic!("wrong error: {other}"),
    }
    assert_eq!(
        fs::read(&path).expect("read after"),
        before,
        "a newer file must not be touched"
    );
    assert!(!dir.join("store.db-wal").exists());
}

#[test]
fn a_corrupt_file_is_refused_and_not_overwritten() {
    let dir = TempDir::new("corrupt");
    let path = dir.db();

    let garbage: Vec<u8> =
        b"this is not a database, it is a text file sitting where one should be. ".repeat(64);
    fs::write(&path, &garbage).expect("write garbage");

    let error = match Store::open(&path) {
        Ok(_) => panic!("a corrupt file must not be opened"),
        Err(error) => error,
    };
    assert!(matches!(error, StoreError::Corrupt(_)), "got {error}");
    assert_eq!(
        fs::read(&path).expect("read after"),
        garbage,
        "a corrupt file must not be written to"
    );
    assert!(!dir.join("store.db-wal").exists());
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    /// The store opens whatever it is handed, so it must never panic on
    /// random bytes and must leave a file it refuses unchanged.
    #[test]
    fn random_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..4096)) {
        let dir = TempDir::new("fuzz");
        let path = dir.db();
        fs::write(&path, &bytes).expect("write the file");

        let opened = Store::open(&path);
        let after = fs::read(&path).expect("read the file back");
        if opened.is_err() {
            prop_assert_eq!(after, bytes, "a refused file must not be changed");
        } else {
            let store = opened.expect("a store");
            prop_assert_eq!(store.schema_version().expect("version"), SCHEMA_VERSION);
        }
    }
}

#[test]
fn secret_keys_inside_nested_objects_are_refused() {
    const SECRET_VALUE: &str = "sk-or-v1-NESTEDSECRET-0987654321";

    let dir = TempDir::new("nested-secrets");
    let path = dir.db();
    {
        let mut store = Store::open(&path).expect("open");

        let refused = [
            (
                "ai",
                json!({ "provider": { "name": "openrouter", "api_key": SECRET_VALUE } }),
            ),
            (
                "ai",
                json!({ "headers": [{ "Authorization-Token": SECRET_VALUE }] }),
            ),
            ("ai", json!({ "X-Api-Key": SECRET_VALUE })),
            ("ai.x-api-key", json!(SECRET_VALUE)),
            ("ai.Api Key", json!(SECRET_VALUE)),
        ];
        for (key, value) in refused {
            let error = store
                .set_setting(key, &value)
                .expect_err("a secret inside the value must be refused");
            assert!(
                matches!(error, StoreError::SecretKey(_)),
                "{key} {value} gave {error}"
            );
        }

        let allowed = json!({ "max_tokens": 4096, "maxTokens": 1024, "temperature": 0.2 });
        store
            .set_setting("ai.request", &allowed)
            .expect("token budgets are ordinary settings");
        assert_eq!(store.get_setting("ai.request").expect("get"), Some(allowed));
    }

    let mut bytes = fs::read(&path).expect("read the store file");
    if let Ok(log) = fs::read(dir.join("store.db-wal")) {
        bytes.extend_from_slice(&log);
    }
    assert!(
        !contains(&bytes, SECRET_VALUE.as_bytes()),
        "the secret value reached the file"
    );
}

// Only Windows takes names that differ in case for one file.
#[cfg(windows)]
#[test]
fn recent_files_fold_case_beyond_ascii() {
    let mut store = Store::in_memory().expect("in-memory store");
    store
        .touch_recent_file(r"C:\Ärzte\Überblick.docx", 100)
        .expect("touch");
    store
        .touch_recent_file(r"c:\ärzte\ÜBERBLICK.DOCX", 200)
        .expect("touch again");
    store
        .touch_recent_file(r"C:\दस्तावेज़\रिपोर्ट.xlsx", 300)
        .expect("touch devanagari");
    store
        .touch_recent_file(r"c:\दस्तावेज़\रिपोर्ट.XLSX", 400)
        .expect("touch devanagari again");
    // Windows does not treat ß and SS as the same letter.
    store
        .touch_recent_file(r"C:\Straße.pdf", 500)
        .expect("touch");
    store
        .touch_recent_file(r"C:\STRASSE.pdf", 600)
        .expect("touch");

    let files = store.list_recent_files(10).expect("list");
    assert_eq!(
        paths(&files),
        [
            r"C:\STRASSE.pdf",
            r"C:\Straße.pdf",
            r"C:\दस्तावेज़\रिपोर्ट.xlsx",
            r"C:\Ärzte\Überblick.docx",
        ]
    );
    assert_eq!(files[3].opened_at, 200);

    assert!(
        store
            .set_recent_file_pinned(r"C:\ÄRZTE\überblick.docx", true)
            .expect("pin")
    );
    assert!(store.list_recent_files(10).expect("list")[0].pinned);
    assert!(
        store
            .remove_recent_file(r"c:\ärzte\überblick.docx")
            .expect("remove")
    );
    assert_eq!(store.list_recent_files(10).expect("list").len(), 3);
}

// Only Windows takes names that differ in case for one file.
#[cfg(windows)]
#[test]
fn recovery_copies_fold_case_beyond_ascii() {
    let mut store = Store::in_memory().expect("in-memory store");
    store
        .save_recovery(&DocId::path(r"C:\Ärzte\Bericht.docx"), b"first", 1, None)
        .expect("save");
    store
        .save_recovery(&DocId::path(r"c:\ärzte\bericht.docx"), b"second", 2, None)
        .expect("save under another case");

    let entries = store.list_recoveries().expect("list");
    assert_eq!(entries.len(), 1, "one document, not two: {entries:?}");
    let copy = store
        .load_recovery(&DocId::path(r"C:\ÄRZTE\BERICHT.DOCX"))
        .expect("load")
        .expect("a copy");
    assert_eq!(copy.bytes, b"second");
}

// Only Windows takes names that differ in case for one file.
#[cfg(windows)]
#[test]
fn a_version_two_file_folds_its_paths_when_migrated() {
    let dir = TempDir::new("migrate-paths");
    let path = dir.db();
    {
        let conn = Connection::open(&path).expect("open a version 2 file");
        conn.execute_batch(V1_SCHEMA).expect("version 1 schema");
        conn.execute_batch(
            "ALTER TABLE messages ADD COLUMN cost REAL NOT NULL DEFAULT 0;
             CREATE INDEX messages_by_chat ON messages (chat_id, id);",
        )
        .expect("version 2 schema");
        // NOCASE let these two in as different files.
        conn.execute_batch(
            "INSERT INTO recent_files (path, opened_at, pinned) VALUES ('C:\\Ärzte.docx', 100, 1);
             INSERT INTO recent_files (path, opened_at, pinned) VALUES ('C:\\ärzte.docx', 200, 0);
             INSERT INTO recent_files (path, opened_at, pinned) VALUES ('C:\\Plain.docx', 50, 0);
             INSERT INTO autosave VALUES (0, 'c:\\Ärzte.docx', 'C:\\Ärzte.docx', X'6F6C64', 100, NULL);
             INSERT INTO autosave VALUES (0, 'c:\\ärzte.docx', 'C:\\ärzte.docx', X'6E6577', 200, NULL);
             INSERT INTO autosave VALUES (0, 'c:\\docs\\a.docx', 'C:\\Docs\\A.docx', X'61', 300, 7);
             INSERT INTO autosave VALUES (1, 'Untitled 1', 'Untitled 1', X'75', 400, NULL);",
        )
        .expect("version 2 rows");
        conn.pragma_update(None, "user_version", 2)
            .expect("mark as version 2");
    }

    let mut store = Store::open(&path).expect("open the version 2 file");
    assert_eq!(store.schema_version().expect("version"), SCHEMA_VERSION);

    let files = store.list_recent_files(10).expect("list");
    assert_eq!(paths(&files), [r"C:\ärzte.docx", r"C:\Plain.docx"]);
    assert_eq!(files[0].opened_at, 200);
    assert!(files[0].pinned, "the pin of the merged entry is kept");

    assert_eq!(store.list_recoveries().expect("list").len(), 3);
    let newest = store
        .load_recovery(&DocId::path(r"C:\ÄRZTE.DOCX"))
        .expect("load")
        .expect("a copy");
    assert_eq!(newest.bytes, b"new");
    let plain = store
        .load_recovery(&DocId::path(r"c:\DOCS\a.DOCX"))
        .expect("load")
        .expect("a copy");
    assert_eq!(plain.bytes, b"a");
    assert_eq!(plain.doc, DocId::path(r"C:\Docs\A.docx"));
    assert_eq!(plain.file_modified_at, Some(7));
    assert!(
        store
            .load_recovery(&DocId::unsaved("Untitled 1"))
            .expect("load")
            .is_some()
    );

    store
        .touch_recent_file(r"c:\PLAIN.docx", 900)
        .expect("touch after migration");
    assert_eq!(store.list_recent_files(10).expect("list").len(), 2);
}

#[test]
fn a_failed_migration_leaves_the_old_schema() {
    let dir = TempDir::new("failed-migration");
    let path = dir.db();
    {
        let conn = Connection::open(&path).expect("open a version 1 file");
        conn.execute_batch(V1_SCHEMA).expect("version 1 schema");
        // Version 2 creates this index, so its migration fails part way.
        conn.execute_batch("CREATE INDEX messages_by_chat ON messages (chat_id);")
            .expect("clashing index");
        conn.pragma_update(None, "user_version", 1)
            .expect("mark as version 1");
    }

    assert!(Store::open(&path).is_err(), "the migration must fail");

    let conn = Connection::open(&path).expect("reopen with plain SQLite");
    let version: i64 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("version");
    assert_eq!(version, 1);
    let has_cost: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('messages') WHERE name = 'cost')",
            [],
            |row| row.get(0),
        )
        .expect("columns");
    assert!(!has_cost, "the first half of the migration was rolled back");
}

#[test]
fn opening_one_new_file_from_several_threads_at_once_works() {
    for round in 0..8 {
        let dir = TempDir::new(&format!("concurrent-{round}"));
        let path = dir.db();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(4));
        let handles: Vec<_> = (0..4)
            .map(|thread| {
                let path = path.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    let mut store = Store::open(&path)?;
                    store.create_chat(&format!("chat {thread}"), None, thread)?;
                    store.schema_version()
                })
            })
            .collect();
        for handle in handles {
            let version = handle.join().expect("no panic").expect("open works");
            assert_eq!(version, SCHEMA_VERSION);
        }
        let store = Store::open(&path).expect("open again");
        assert_eq!(store.list_chats().expect("chats").len(), 4);
    }
}

#[test]
fn a_negative_schema_version_is_refused_and_left_alone() {
    let dir = TempDir::new("negative");
    let path = dir.db();
    {
        let conn = Connection::open(&path).expect("open");
        conn.execute_batch("CREATE TABLE other (id INTEGER PRIMARY KEY);")
            .expect("schema");
        conn.pragma_update(None, "user_version", -1).expect("mark");
    }
    let before = fs::read(&path).expect("read before");
    assert!(Store::open(&path).is_err());
    assert_eq!(fs::read(&path).expect("read after"), before);
}

#[test]
fn a_damaged_page_is_refused_and_left_alone() {
    let dir = TempDir::new("damaged");
    let path = dir.db();
    {
        let mut store = Store::open(&path).expect("open");
        let chat = store.create_chat("chat", None, 1).expect("chat");
        for index in 0..200 {
            store
                .append_message(chat, NewMessage::new(Role::User, "x".repeat(500), index))
                .expect("append");
        }
    }
    {
        // Move everything from the log into the main file and leave WAL mode,
        // so the damage below is the whole story.
        let conn = Connection::open(&path).expect("plain open");
        conn.pragma_update(None, "journal_mode", "DELETE")
            .expect("leave WAL");
    }
    let mut bytes = fs::read(&path).expect("read");
    let page_size = usize::from(u16::from_be_bytes([bytes[16], bytes[17]]));
    assert!(bytes.len() > page_size * 6);
    for byte in &mut bytes[page_size * 4..page_size * 5] {
        *byte = 0xA5;
    }
    fs::write(&path, &bytes).expect("damage a page");

    match Store::open(&path) {
        Ok(_) => panic!("a damaged file must not be opened"),
        Err(StoreError::Corrupt(_)) => {}
        Err(other) => panic!("wrong error: {other}"),
    }
    assert_eq!(fs::read(&path).expect("read after"), bytes);
}

#[test]
fn a_message_without_a_cost_counts_as_zero() {
    let mut store = Store::in_memory().expect("in-memory store");
    let chat = store.create_chat("costs", None, 1).expect("chat");

    let mut priced = NewMessage::new(Role::Assistant, "priced", 2);
    priced.cost = 0.25;
    store.append_message(chat, priced).expect("append");
    for cost in [f64::NAN, f64::INFINITY, -f64::INFINITY] {
        let mut unpriced = NewMessage::new(Role::Assistant, "provider sent no usable cost", 3);
        unpriced.cost = cost;
        store
            .append_message(chat, unpriced)
            .expect("a message must not be lost because its cost is unusable");
    }

    let messages = store.messages(chat).expect("messages");
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[1].cost, 0.0);
    assert_eq!(store.chat_cost(chat).expect("cost"), 0.25);
}

#[test]
fn messages_with_the_same_time_keep_their_order() {
    let mut store = Store::in_memory().expect("in-memory store");
    let chat = store.create_chat("ties", None, 1).expect("chat");
    for text in ["first", "second", "third"] {
        store
            .append_message(chat, NewMessage::new(Role::User, text, 50))
            .expect("append");
    }
    let texts: Vec<String> = store
        .messages(chat)
        .expect("messages")
        .into_iter()
        .map(|message| message.content)
        .collect();
    assert_eq!(texts, ["first", "second", "third"]);
}

#[test]
fn a_busy_file_opens_at_once() {
    let dir = TempDir::new("busy");
    let file = dir.db();
    Store::open(&file)
        .unwrap()
        .set_setting("k", &json!(1))
        .unwrap();
    // Another program in the middle of a long write.
    let other = Connection::open(&file).unwrap();
    other
        .execute_batch("BEGIN IMMEDIATE; UPDATE settings SET value = '2';")
        .unwrap();
    let start = std::time::Instant::now();
    let first = Store::open(&file).unwrap();
    let second = Store::open_again(&file).unwrap();
    assert!(
        start.elapsed().as_secs() < 2,
        "waited {:?}",
        start.elapsed()
    );
    // Both read what was last committed.
    assert_eq!(first.get_setting("k").unwrap(), Some(json!(1)));
    assert_eq!(second.get_setting("k").unwrap(), Some(json!(1)));
}

#[test]
fn local_time_is_this_pcs_clock() {
    // 2026-12-23 00:00 UTC: 05:45 in Nepal, 19:00 the day before in New York.
    const MIDNIGHT: i64 = 1_797_984_000_000;
    let at = |ms| ed_store::local_time(ms).unwrap();
    let minutes = |t: &str| {
        let (h, m) = t.split_once(':').unwrap();
        h.parse::<i64>().unwrap() * 60 + m.parse::<i64>().unwrap()
    };
    let first = at(MIDNIGHT);
    // Time zones reach from UTC-12 to UTC+14, in steps of 15 minutes.
    let offset = match first.date.as_str() {
        "2026-12-22" => minutes(&first.time) - 24 * 60,
        "2026-12-23" => minutes(&first.time),
        other => panic!("{other}"),
    };
    assert!(
        (-720..=840).contains(&offset) && offset % 15 == 0,
        "{offset}"
    );
    let later = at(MIDNIGHT + 90 * 60_000);
    assert_eq!(minutes(&later.time), (offset + 90).rem_euclid(24 * 60));
    assert_eq!(ed_store::local_time(i64::MAX), None);
}
