//! Chats and their messages.

use rusqlite::{Row, params};
use serde_json::Value;

use crate::{Result, Store, StoreError, column, map_sqlite};

const MESSAGE_COLUMNS: &str = "id, chat_id, role, content, tool_calls, tool_call_id, \
     model, prompt_tokens, completion_tokens, cost, created_at";

/// Who wrote a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        }
    }

    /// Reads a role stored in the database. `None` means this build does not
    /// know the name.
    pub fn parse(text: &str) -> Option<Role> {
        match text {
            "system" => Some(Role::System),
            "user" => Some(Role::User),
            "assistant" => Some(Role::Assistant),
            "tool" => Some(Role::Tool),
            _ => None,
        }
    }
}

impl std::fmt::Display for Role {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A chat session, optionally attached to one document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chat {
    pub id: i64,
    pub title: String,
    pub document_path: Option<String>,
    pub created_at: i64,
    /// The time of the last activity in the chat.
    pub updated_at: i64,
}

/// A message about to be written.
#[derive(Debug, Clone, PartialEq)]
pub struct NewMessage {
    pub role: Role,
    pub content: String,
    /// The tool calls the model asked for, as the provider sent them.
    pub tool_calls: Option<Value>,
    /// The call a tool result answers.
    pub tool_call_id: Option<String>,
    pub model: Option<String>,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    /// The cost the provider reported, in US dollars.
    pub cost: f64,
    pub created_at: i64,
}

impl NewMessage {
    pub fn new(role: Role, content: impl Into<String>, created_at: i64) -> Self {
        NewMessage {
            role,
            content: content.into(),
            tool_calls: None,
            tool_call_id: None,
            model: None,
            prompt_tokens: 0,
            completion_tokens: 0,
            cost: 0.0,
            created_at,
        }
    }
}

/// A message read back from the store.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub id: i64,
    pub chat_id: i64,
    pub role: Role,
    pub content: String,
    pub tool_calls: Option<Value>,
    pub tool_call_id: Option<String>,
    pub model: Option<String>,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub cost: f64,
    pub created_at: i64,
}

impl Store {
    /// Starts a chat and returns its id.
    pub fn create_chat(
        &mut self,
        title: &str,
        document_path: Option<&str>,
        now: i64,
    ) -> Result<i64> {
        self.conn
            .execute(
                "INSERT INTO chats (title, document_path, created_at, updated_at) \
                 VALUES (?1, ?2, ?3, ?3)",
                params![title, document_path, now],
            )
            .map_err(map_sqlite)?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Renames a chat. `now` moves the chat to the top of the list.
    pub fn rename_chat(&mut self, chat_id: i64, title: &str, now: i64) -> Result<()> {
        let changed = self
            .conn
            .execute(
                "UPDATE chats SET title = ?2, updated_at = MAX(updated_at, ?3) WHERE id = ?1",
                params![chat_id, title, now],
            )
            .map_err(map_sqlite)?;
        if changed == 0 {
            return Err(StoreError::NoSuchChat(chat_id));
        }
        Ok(())
    }

    /// Deletes a chat and every message in it.
    pub fn delete_chat(&mut self, chat_id: i64) -> Result<()> {
        let changed = self
            .conn
            .execute("DELETE FROM chats WHERE id = ?1", params![chat_id])
            .map_err(map_sqlite)?;
        if changed == 0 {
            return Err(StoreError::NoSuchChat(chat_id));
        }
        Ok(())
    }

    /// All chats, the one with the most recent activity first.
    pub fn list_chats(&self) -> Result<Vec<Chat>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, title, document_path, created_at, updated_at FROM chats \
                 ORDER BY updated_at DESC, id DESC",
            )
            .map_err(map_sqlite)?;
        let chats = stmt
            .query_map([], chat_from_row)
            .map_err(map_sqlite)?
            .collect::<rusqlite::Result<Vec<Chat>>>()
            .map_err(map_sqlite)?;
        Ok(chats)
    }

    /// One chat, if it exists.
    pub fn get_chat(&self, chat_id: i64) -> Result<Option<Chat>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, title, document_path, created_at, updated_at FROM chats \
                 WHERE id = ?1",
            )
            .map_err(map_sqlite)?;
        let mut rows = stmt.query(params![chat_id]).map_err(map_sqlite)?;
        match rows.next().map_err(map_sqlite)? {
            Some(row) => Ok(Some(chat_from_row(row).map_err(map_sqlite)?)),
            None => Ok(None),
        }
    }

    /// Appends one message and returns its id. The chat's activity time moves
    /// forward to `message.created_at` when that is later.
    pub fn append_message(&mut self, chat_id: i64, message: NewMessage) -> Result<i64> {
        let tool_calls = match &message.tool_calls {
            Some(value) => Some(serde_json::to_string(value)?),
            None => None,
        };

        let tx = self.conn.transaction().map_err(map_sqlite)?;
        let known: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM chats WHERE id = ?1)",
                params![chat_id],
                |row| row.get(0),
            )
            .map_err(map_sqlite)?;
        if !known {
            return Err(StoreError::NoSuchChat(chat_id));
        }

        tx.execute(
            "INSERT INTO messages (chat_id, role, content, tool_calls, tool_call_id, model, \
             prompt_tokens, completion_tokens, cost, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                chat_id,
                message.role.as_str(),
                message.content,
                tool_calls,
                message.tool_call_id,
                message.model,
                message.prompt_tokens,
                message.completion_tokens,
                recorded_cost(message.cost),
                message.created_at,
            ],
        )
        .map_err(map_sqlite)?;
        let id = tx.last_insert_rowid();

        tx.execute(
            "UPDATE chats SET updated_at = MAX(updated_at, ?2) WHERE id = ?1",
            params![chat_id, message.created_at],
        )
        .map_err(map_sqlite)?;

        tx.commit().map_err(map_sqlite)?;
        Ok(id)
    }

    /// Every message of a chat, oldest first.
    pub fn messages(&self, chat_id: i64) -> Result<Vec<Message>> {
        let sql = format!("SELECT {MESSAGE_COLUMNS} FROM messages WHERE chat_id = ?1 ORDER BY id");
        let mut stmt = self.conn.prepare(&sql).map_err(map_sqlite)?;
        let mut rows = stmt.query(params![chat_id]).map_err(map_sqlite)?;

        let mut messages = Vec::new();
        while let Some(row) = rows.next().map_err(map_sqlite)? {
            messages.push(message_from_row(row)?);
        }
        Ok(messages)
    }

    /// The total cost of a chat in US dollars. Zero when it has no messages.
    pub fn chat_cost(&self, chat_id: i64) -> Result<f64> {
        self.conn
            .query_row(
                "SELECT COALESCE(SUM(cost), 0.0) FROM messages WHERE chat_id = ?1",
                params![chat_id],
                |row| row.get(0),
            )
            .map_err(map_sqlite)
    }
}

/// A cost the provider did not report in a usable form counts as nothing.
/// SQLite would turn NaN into NULL and refuse the whole message.
fn recorded_cost(cost: f64) -> f64 {
    if cost.is_finite() { cost } else { 0.0 }
}

fn chat_from_row(row: &Row<'_>) -> rusqlite::Result<Chat> {
    Ok(Chat {
        id: row.get(0)?,
        title: row.get(1)?,
        document_path: row.get(2)?,
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
    })
}

fn message_from_row(row: &Row<'_>) -> Result<Message> {
    let role_text: String = column(row, 2)?;
    let role = Role::parse(&role_text).ok_or(StoreError::UnknownRole(role_text))?;
    let tool_calls: Option<String> = column(row, 4)?;
    let tool_calls = match tool_calls {
        Some(text) => Some(serde_json::from_str(&text)?),
        None => None,
    };
    Ok(Message {
        id: column(row, 0)?,
        chat_id: column(row, 1)?,
        role,
        content: column(row, 3)?,
        tool_calls,
        tool_call_id: column(row, 5)?,
        model: column(row, 6)?,
        prompt_tokens: column(row, 7)?,
        completion_tokens: column(row, 8)?,
        cost: column(row, 9)?,
        created_at: column(row, 10)?,
    })
}
