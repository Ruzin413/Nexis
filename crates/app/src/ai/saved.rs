//! Chats in the app's store: saving requests that finished, listing,
//! reopening and deleting.

use std::time::{SystemTime, UNIX_EPOCH};

use ed_ai_client::{Message, Role, ToolCall};
use ed_store::{NewMessage, Store};
use ed_ui::Kind;
use ed_ui::chat::{ChatOffer, HistoryRow};

use super::convo::{Conversation, Saved};
use super::settings::decode_used;

/// Unix milliseconds.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn store_role(role: Role) -> ed_store::Role {
    match role {
        Role::System => ed_store::Role::System,
        Role::User => ed_store::Role::User,
        Role::Assistant => ed_store::Role::Assistant,
        Role::Tool => ed_store::Role::Tool,
    }
}

fn wire_role(role: ed_store::Role) -> Role {
    match role {
        ed_store::Role::System => Role::System,
        ed_store::Role::User => Role::User,
        ed_store::Role::Assistant => Role::Assistant,
        ed_store::Role::Tool => Role::Tool,
    }
}

/// Saves a finished request, starting the chat in the store if needed. A
/// new chat is linked to `document_path`, the file it is about. `used` is
/// the service and model, as [`super::settings::encode_used`] writes them.
pub fn save(
    store: &mut Store,
    convo: &mut Conversation,
    saved: Saved,
    used: &str,
    document_path: Option<&str>,
    now: i64,
) -> Result<(), String> {
    let chat_id = match convo.chat_id {
        Some(id) => id,
        None => {
            let id = store
                .create_chat(&saved.title, document_path, now)
                .map_err(|e| e.to_string())?;
            convo.chat_id = Some(id);
            id
        }
    };
    let last = saved.messages.len().saturating_sub(1);
    for (i, m) in saved.messages.into_iter().enumerate() {
        let mut row = NewMessage::new(store_role(m.role), m.content.unwrap_or_default(), now);
        if !m.tool_calls.is_empty() {
            row.tool_calls = Some(ToolCall::list_to_json(&m.tool_calls));
        }
        row.tool_call_id = m.tool_call_id;
        if i == last {
            row.model = Some(used.to_owned());
            row.prompt_tokens = saved.usage.prompt_tokens.min(u64::from(u32::MAX)) as u32;
            row.completion_tokens = saved.usage.completion_tokens.min(u64::from(u32::MAX)) as u32;
            row.cost = saved.usage.cost;
        }
        store
            .append_message(chat_id, row)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The messages of a saved chat, as they are sent.
pub fn load(store: &Store, chat_id: i64) -> Result<Vec<Message>, String> {
    let rows = store.messages(chat_id).map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|r| Message {
            role: wire_role(r.role),
            content: Some(r.content),
            tool_calls: r
                .tool_calls
                .as_ref()
                .and_then(ToolCall::list_from_json)
                .unwrap_or_default(),
            tool_call_id: r.tool_call_id,
            pictures: Vec::new(),
            thinking: ed_ai_client::Thinking::default(),
            parts: Vec::new(),
        })
        .collect())
}

/// Reopens a saved chat, remembering the service and model of its last
/// answer.
pub fn reopen(store: &Store, chat_id: i64) -> Result<Conversation, String> {
    let rows = store.messages(chat_id).map_err(|e| e.to_string())?;
    let used = rows
        .iter()
        .rev()
        .find_map(|r| r.model.as_deref().filter(|m| !m.is_empty()))
        .map(decode_used);
    let messages = load(store, chat_id)?;
    let cost = store.chat_cost(chat_id).unwrap_or(0.0);
    Ok(Conversation::restore(chat_id, messages, cost, used))
}

/// The saved chats of one page, newest first.
pub fn history(store: &Store, kind: Kind, current: Option<i64>, now: i64) -> Vec<HistoryRow> {
    let Ok(chats) = store.list_chats() else {
        return Vec::new();
    };
    chats
        .into_iter()
        .filter(|chat| load(store, chat.id).is_ok_and(|m| Conversation::kind_of(&m) == kind))
        .map(|chat| HistoryRow {
            id: chat.id,
            title: chat.title.into(),
            when: ago(now, chat.updated_at).into(),
            current: Some(chat.id) == current,
        })
        .collect()
}

/// The most recent chat about the file at `path`. Windows file names
/// ignore case, so the comparison does too.
pub fn last_chat_for(store: &Store, path: &str, now: i64) -> Option<ChatOffer> {
    let key = path.to_lowercase();
    store
        .list_chats()
        .ok()?
        .into_iter()
        .find(|c| {
            c.document_path
                .as_deref()
                .is_some_and(|d| d.to_lowercase() == key)
        })
        .map(|c| ChatOffer {
            id: c.id,
            title: c.title.into(),
            when: ago(now, c.updated_at).into(),
        })
}

/// "just now", "5 min ago", "3 h ago", "2 days ago".
pub fn ago(now: i64, then: i64) -> String {
    let minutes = (now - then).max(0) / 60_000;
    match minutes {
        0 => "just now".to_owned(),
        1..=59 => format!("{minutes} min ago"),
        60..=1439 => format!("{} h ago", minutes / 60),
        1440..=2879 => "yesterday".to_owned(),
        _ => format!("{} days ago", minutes / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_chat_about_a_file_is_found_by_its_path() {
        let mut store = Store::in_memory().unwrap();
        let path = r"C:\काम\Budget.xlsx";
        assert_eq!(last_chat_for(&store, path, 0), None);
        store.create_chat("Older", Some(path), 1_000).unwrap();
        let newer = store.create_chat("Totals", Some(path), 2_000).unwrap();
        store
            .create_chat("Other file", Some(r"C:\x.xlsx"), 3_000)
            .unwrap();
        store.create_chat("No file", None, 4_000).unwrap();
        let offer = last_chat_for(&store, r"c:\काम\BUDGET.xlsx", 2_000 + 60_000).unwrap();
        assert_eq!(offer.id, newer);
        assert_eq!(offer.title.as_ref(), "Totals");
        assert_eq!(offer.when.as_ref(), "1 min ago");
    }

    #[test]
    fn times_read_naturally() {
        let now = 10_000_000_000;
        assert_eq!(ago(now, now), "just now");
        assert_eq!(ago(now, now - 5 * 60_000), "5 min ago");
        assert_eq!(ago(now, now - 3 * 3_600_000), "3 h ago");
        assert_eq!(ago(now, now - 30 * 3_600_000), "yesterday");
        assert_eq!(ago(now, now - 5 * 86_400_000), "5 days ago");
        assert_eq!(ago(now, now + 1000), "just now");
    }
}
