//! What the AI can read of the PDF file shown.

use std::sync::Arc;

use ed_ai_tools::PdfSource;

use crate::pdf_view::file::PdfFile;
use crate::pdf_view::{Target, find_lines, seek::read_words};

pub struct PdfPages(pub Arc<PdfFile>);

impl PdfSource for PdfPages {
    fn page_count(&self) -> usize {
        self.0.pages.len()
    }

    fn page_text(&self, page: usize) -> String {
        read_words(&self.0, page).text
    }

    fn outline(&self) -> Vec<(String, usize, Option<usize>)> {
        let entries = self.0.outline.iter();
        entries
            .map(|entry| {
                let page = match entry.target {
                    Some(Target::Page { index, .. }) => Some(index),
                    _ => None,
                };
                (entry.title.clone(), entry.level, page)
            })
            .collect()
    }

    fn find(&self, text: &str, limit: usize) -> Vec<(usize, String)> {
        find_lines(&self.0, text, limit)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use ed_ai_client::{ApiKey, Config, Provider};
    use ed_ai_tools::PdfRequest;
    use ed_grid::Book;
    use ed_ui::Kind;

    use super::super::convo::Conversation;
    use super::super::fake;
    use super::super::runner::{self, RunEvent};
    use super::*;
    use crate::pdf_view::made;

    #[test]
    fn a_question_reads_pages_and_changes_nothing() {
        let server = fake::start(Duration::ZERO).unwrap();
        let service = Provider {
            base_url: server.base.clone(),
            ..Provider::openrouter()
        };
        let file = Arc::new(PdfFile::open(made(5, "Pay the total of 42"), "").unwrap());
        let mut convo = Conversation::new(Kind::Pdf);
        let request = PdfRequest {
            text: "What is to be paid?".into(),
            page: 3,
            selection: "the total".into(),
        };
        let job = convo.begin_pdf(false, PdfPages(file), request).unwrap();
        let config = Config::for_provider(service.clone(), "fake/careful");
        let run = runner::start(job, config, ApiKey::new("key"));
        let mut tools = Vec::new();
        let saved = loop {
            match run.events.recv_timeout(Duration::from_secs(20)).unwrap() {
                RunEvent::Done(done) => {
                    break convo.finish(*done, &Book::new(), &service).unwrap();
                }
                RunEvent::Tool(what) => tools.push(what),
                RunEvent::Proposed(_) => panic!("a PDF file is only read"),
                other => convo.on_event(other),
            }
        };
        assert_eq!(
            tools,
            ["Reading pages 1 to 3", "Searching for \u{201c}the\u{201d}"]
        );
        assert_eq!(Conversation::kind_of(&saved.messages), Kind::Pdf);
        let texts: Vec<&str> = saved
            .messages
            .iter()
            .filter_map(|m| m.content.as_deref())
            .collect();
        assert!(texts[1].contains("\"page\":4") && texts[1].contains("the total"));
        let read = r#"{"page":2,"text":"Pay the total of 42"}"#;
        assert!(texts.iter().any(|t| t.contains(read)), "{texts:?}");
        assert_eq!(
            texts.last(),
            Some(&"This is what the first pages say (page 1).")
        );
        assert!(
            convo
                .begin_word("x", false, &Default::default(), None, "AI")
                .is_err()
        );
    }
}
