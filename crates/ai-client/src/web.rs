//! The search of the web that some services do themselves while a model
//! answers. Nexis opens no page: it hands on what the service tells of its
//! searches.
//!
//! What a service offers is data here, checked against the documentation of
//! OpenRouter and Anthropic on 2026-12-23. The others document their search
//! only for addresses Nexis does not speak to.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::Config;
use crate::provider::Provider;

/// Most pages kept of one answer.
const MOST_PAGES: usize = 20;
const MOST_WORDS: usize = 20;
const LONGEST_TEXT: usize = 200;
const LONGEST_URL: usize = 2_000;
/// Searches for one question unless the user says otherwise, and the most.
pub const USUAL_SEARCHES: u32 = 5;
pub const MOST_SEARCHES: u32 = 20;

/// The user lets the model search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebSearch {
    pub thorough: bool,
    /// Searches for one question, all its rounds together.
    pub most: u32,
}

impl Default for WebSearch {
    fn default() -> Self {
        Self {
            thorough: false,
            most: USUAL_SEARCHES,
        }
    }
}

/// How a service searches, and what it takes for it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WebOffer {
    way: Way,
    /// Dollars for one search.
    pub fast: f64,
    pub thorough: f64,
    /// Fast and thorough are not the same there.
    pub has_depth: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    OpenRouter,
    Anthropic,
}

/// What a service offers, or why there is no search, in words for the user.
pub fn web_offer(provider: &Provider) -> Result<WebOffer, &'static str> {
    match provider.id.as_str() {
        "openrouter" => Ok(WebOffer {
            way: Way::OpenRouter,
            fast: 0.001,
            thorough: 0.007,
            has_depth: true,
        }),
        "anthropic" => Ok(WebOffer {
            way: Way::Anthropic,
            fast: 0.01,
            thorough: 0.01,
            has_depth: false,
        }),
        "openai" | "gemini" | "xai" | "perplexity" => {
            Err("This service searches only in a way Nexis does not speak yet.")
        }
        _ if provider.custom => Err("Nexis does not know whether this server can search."),
        _ => Err("This service has no search of its own."),
    }
}

/// The entry in the list of tools, while `left` searches may still be made.
pub(crate) fn tool(config: &Config, left: u32) -> Option<Value> {
    let web = config.web.filter(|_| left > 0)?;
    let offer = web_offer(&config.provider).ok()?;
    Some(match offer.way {
        Way::OpenRouter => {
            // Parallel's quickest mode knows only English and Japanese.
            let (engine, mode) = match web.thorough {
                true => ("exa", "auto"),
                false => ("parallel", "fast"),
            };
            json!({"type": "openrouter:web_search", "parameters": {
                "engine": engine, "mode": mode, "max_results": 5, "max_uses": left}})
        }
        Way::Anthropic => {
            json!({"type": "web_search_20250305", "name": "web_search", "max_uses": left})
        }
    })
}

/// A page the service used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub url: String,
    pub title: String,
}

/// What a service tells of the searches of one answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Searched {
    /// The words searched for, where they are told.
    pub words: Vec<String>,
    pub pages: Vec<Page>,
    pub count: u32,
}

/// One line without signs that steer a text's direction or hide in it.
fn line(text: &str, most: usize) -> String {
    let hidden = |c: char| {
        matches!(c, '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
    };
    let clean: String = text
        .chars()
        .filter(|c| !hidden(*c))
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(4 * most)
        .collect();
    let words: Vec<&str> = clean.split_whitespace().collect();
    words.join(" ").chars().take(most).collect()
}

impl Searched {
    pub fn is_empty(&self) -> bool {
        self.count == 0 && self.pages.is_empty() && self.words.is_empty()
    }

    pub(crate) fn add_words(&mut self, words: &str) {
        let words = line(words, LONGEST_TEXT);
        if !words.is_empty() && self.words.len() < MOST_WORDS && !self.words.contains(&words) {
            self.words.push(words);
        }
    }

    /// Keeps a page once. Only addresses of the web are taken.
    pub(crate) fn add_page(&mut self, url: &str, title: &str) {
        let fine = url.len() <= LONGEST_URL
            && (url.starts_with("https://") || url.starts_with("http://"))
            && !url.chars().any(|c| c.is_control() || c.is_whitespace());
        if !fine || self.pages.len() >= MOST_PAGES || self.pages.iter().any(|p| p.url == url) {
            return;
        }
        let title = match line(title, LONGEST_TEXT) {
            t if t.is_empty() => line(url, LONGEST_TEXT),
            t => t,
        };
        self.pages.push(Page {
            url: url.to_owned(),
            title,
        });
    }

    /// The pages of an answer in the OpenAI format. Each entry is
    /// `{"type": "url_citation", "url_citation": {"url", "title", ...}}`.
    pub(crate) fn add_annotations(&mut self, list: &Value) {
        for a in list.as_array().into_iter().flatten().take(200) {
            if a["type"].as_str() == Some("url_citation") {
                let page = &a["url_citation"];
                let title = page["title"].as_str().unwrap_or_default();
                self.add_page(page["url"].as_str().unwrap_or_default(), title);
            }
        }
    }

    /// The number of searches in the usage of an answer, under the name each
    /// service has for it.
    pub(crate) fn count_in(&mut self, usage: &Value) {
        for name in ["server_tool_use_details", "server_tool_use"] {
            if let Some(n) = usage[name]["web_search_requests"].as_u64() {
                self.count = u32::try_from(n).unwrap_or(u32::MAX);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(id: &str, thorough: bool) -> Config {
        Config {
            web: Some(WebSearch { thorough, most: 5 }),
            ..Config::for_provider(Provider::by_id(id).unwrap(), "m")
        }
    }

    #[test]
    fn each_service_is_asked_as_it_documents() {
        assert_eq!(
            tool(&config("openrouter", false), 3).unwrap(),
            json!({"type": "openrouter:web_search", "parameters":
                {"engine": "parallel", "mode": "fast", "max_results": 5, "max_uses": 3}})
        );
        let thorough = tool(&config("openrouter", true), 5).unwrap();
        assert_eq!(thorough["parameters"]["engine"], "exa");
        assert_eq!(
            tool(&config("anthropic", false), 2).unwrap(),
            json!({"type": "web_search_20250305", "name": "web_search", "max_uses": 2})
        );
        // None are left, it is off, or the service has none.
        assert_eq!(tool(&config("openrouter", false), 0), None);
        let off = Config::for_provider(Provider::openrouter(), "m");
        assert_eq!(tool(&off, 5), None);
        for id in ["openai", "gemini", "ollama"] {
            assert_eq!(tool(&config(id, false), 5), None, "{id}");
            assert!(web_offer(&Provider::by_id(id).unwrap()).is_err());
        }
    }

    #[test]
    fn pages_are_read_as_the_documentation_shows_them() {
        let mut s = Searched::default();
        s.add_annotations(&json!([
            {"type": "url_citation", "url_citation": {
                "url": "https://www.example.com/web-search-result",
                "title": "Title of the web search result",
                "content": "Content of the web search result", "start_index": 100, "end_index": 200}},
            {"type": "url_citation", "url_citation": {
                "url": "https://www.example.com/web-search-result", "title": "Again"}},
            {"type": "file", "url_citation": {"url": "https://other.example"}},
        ]));
        s.count_in(&json!({"server_tool_use_details": {
            "tool_calls_requested": 2, "tool_calls_executed": 2, "web_search_requests": 2}}));
        let page = Page {
            url: "https://www.example.com/web-search-result".into(),
            title: "Title of the web search result".into(),
        };
        assert_eq!((s.pages.as_slice(), s.count), (&[page][..], 2));
    }

    #[test]
    fn what_a_page_calls_itself_cannot_mislead() {
        let mut s = Searched::default();
        for url in [
            "javascript:alert(1)",
            "file:///C:/Windows",
            "https://a b",
            "",
            "ms-settings:",
        ] {
            s.add_page(url, "x");
        }
        assert!(s.pages.is_empty());
        s.add_page("https://e.example/", "Bank\u{202E}moc.live\n\n  now");
        assert_eq!(s.pages[0].title, "Bankmoc.live now");
        s.add_page("https://f.example/", " ");
        assert_eq!(s.pages[1].title, "https://f.example/");
        for i in 0..100 {
            s.add_page(&format!("https://e.example/{i}"), &"x".repeat(5_000));
            s.add_words(&i.to_string());
        }
        assert_eq!((s.pages.len(), s.words.len()), (MOST_PAGES, MOST_WORDS));
        assert!(
            s.pages
                .iter()
                .all(|p| p.title.chars().count() <= LONGEST_TEXT)
        );
    }
}
