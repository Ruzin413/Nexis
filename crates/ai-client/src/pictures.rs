//! Pictures that a tool shows the model, in the form each service takes.
//!
//! OpenRouter takes them in the tool's own answer, Anthropic in the
//! `tool_result`. Other services of the OpenAI format allow only text there,
//! so there the picture follows in a message of its own.

use std::sync::Arc;

use serde::Serialize;
use serde_json::{Value, json};

use crate::types::{Message, Role};

/// A message as it is sent.
#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum Sent<'a> {
    Plain(&'a Message),
    Made(Value),
}

/// The type of a picture, from its first bytes.
fn kind(bytes: &[u8]) -> &'static str {
    match bytes {
        [0xFF, 0xD8, ..] => "image/jpeg",
        [b'R', b'I', b'F', b'F', ..] => "image/webp",
        _ => "image/png",
    }
}

fn parts(pictures: &[Arc<[u8]>]) -> impl Iterator<Item = Value> {
    pictures.iter().map(|p| {
        let url = format!("data:{};base64,{}", kind(p), base64(p));
        json!({"type": "image_url", "image_url": {"url": url}})
    })
}

/// The messages in the OpenAI format; `in_answers` when the service takes
/// pictures in the answer of a tool.
pub(crate) fn sent(messages: &[Message], in_answers: bool) -> Vec<Sent<'_>> {
    let mut out = Vec::with_capacity(messages.len());
    let mut waiting: Vec<Value> = Vec::new();
    for (i, m) in messages.iter().enumerate() {
        if m.pictures.is_empty() {
            out.push(Sent::Plain(m));
        } else if in_answers {
            let text = m.content.as_deref().unwrap_or_default();
            let text = std::iter::once(json!({"type": "text", "text": text}));
            let mut made = serde_json::to_value(m).unwrap_or_default();
            made["content"] = text.chain(parts(&m.pictures)).collect();
            out.push(Sent::Made(made));
        } else {
            out.push(Sent::Plain(m));
            waiting.extend(parts(&m.pictures));
        }
        // All answers of a round must stand together, before the pictures.
        let next = messages.get(i + 1).map(|m| m.role);
        if !waiting.is_empty() && next != Some(Role::Tool) {
            let text = json!({"type": "text", "text": "What the tool above shows:"});
            let content: Vec<Value> = std::iter::once(text).chain(waiting.drain(..)).collect();
            out.push(Sent::Made(json!({"role": "user", "content": content})));
        }
    }
    out
}

/// The content of an Anthropic `tool_result`.
pub(crate) fn tool_result(text: &str, pictures: &[Arc<[u8]>]) -> Value {
    if pictures.is_empty() {
        return json!(text);
    }
    let pictures = pictures.iter().map(|p| {
        let source = json!({"type": "base64", "media_type": kind(p), "data": base64(p)});
        json!({"type": "image", "source": source})
    });
    std::iter::once(json!({"type": "text", "text": text}))
        .chain(pictures)
        .collect()
}

pub(crate) fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let all = part.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - part.len()));
        for i in 0..4 {
            out.push(match i <= part.len() {
                true => char::from(LETTERS[(all >> (18 - 6 * i) & 63) as usize]),
                false => '=',
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_of_known_texts() {
        // From RFC 4648.
        for (text, code) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(text.as_bytes()), code);
        }
        assert_eq!(base64(&[0xFB, 0xFF]), "+/8=");
    }

    fn talk() -> Vec<Message> {
        let mut shown = Message::tool("c1", "{\"fine\":true}");
        shown.pictures = vec![Arc::from(&b"\x89PNG"[..])];
        vec![Message::user("Look"), shown, Message::tool("c2", "{}")]
    }

    #[test]
    fn a_picture_goes_where_the_service_takes_it() {
        let picture =
            json!({"type": "image_url", "image_url": {"url": "data:image/png;base64,iVBORw=="}});
        let talk = talk();
        let inside = serde_json::to_value(sent(&talk, true)).unwrap();
        let text = json!({"type": "text", "text": "{\"fine\":true}"});
        assert_eq!(
            inside[1],
            json!({"role": "tool", "tool_call_id": "c1", "content": [text, picture]})
        );
        assert_eq!(inside.as_array().unwrap().len(), 3);
        // After both answers, not between them.
        let after = serde_json::to_value(sent(&talk, false)).unwrap();
        assert_eq!(after[1]["content"], "{\"fine\":true}");
        assert_eq!(after[2]["tool_call_id"], "c2");
        assert_eq!(
            (&after[3]["role"], &after[3]["content"][1]),
            (&json!("user"), &picture)
        );
        let block = tool_result("ok", &talk[1].pictures);
        assert_eq!(block[1]["source"]["data"], "iVBORw==");
        assert_eq!(tool_result("ok", &[]), "ok");
    }
}
