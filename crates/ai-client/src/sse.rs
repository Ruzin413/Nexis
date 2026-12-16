//! Pure server-sent-events framing for OpenRouter streams.
//!
//! Bytes may arrive split anywhere, including inside a UTF-8 character. Lines are
//! assembled from bytes before decoding, so a split character is never lost.
//! Comment lines starting with `:` are skipped and `[DONE]` ends the stream.

#[derive(Debug, Default)]
pub struct SseParser {
    line: Vec<u8>,
    data: Vec<String>,
    pending_cr: bool,
    done: bool,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed raw bytes from the response. Returns any complete event payloads.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        if self.done {
            return out;
        }
        for &byte in bytes {
            if self.done {
                break;
            }
            if self.pending_cr {
                self.pending_cr = false;
                if byte == b'\n' {
                    continue;
                }
            }
            match byte {
                b'\r' => {
                    self.pending_cr = true;
                    self.finish_line(&mut out);
                }
                b'\n' => self.finish_line(&mut out),
                other => self.line.push(other),
            }
        }
        out
    }

    /// Flush a final line or event that did not end with a blank line.
    pub fn finish(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        if self.done {
            self.pending_cr = false;
            return out;
        }
        self.pending_cr = false;
        if !self.line.is_empty() {
            self.finish_line(&mut out);
        }
        if !self.done {
            self.dispatch_event(&mut out);
        }
        out
    }

    /// True after `[DONE]` has been seen. Later input is ignored.
    pub fn is_done(&self) -> bool {
        self.done
    }

    fn finish_line(&mut self, out: &mut Vec<String>) {
        let line = std::mem::take(&mut self.line);
        let line = String::from_utf8_lossy(&line);
        if line.starts_with(':') {
            return;
        }
        if line.is_empty() {
            self.dispatch_event(out);
            return;
        }
        if let Some(value) = line.strip_prefix("data:") {
            let value = value.strip_prefix(' ').unwrap_or(value);
            self.data.push(value.to_owned());
        } else if line == "data" {
            self.data.push(String::new());
        }
    }

    fn dispatch_event(&mut self, out: &mut Vec<String>) {
        if self.data.is_empty() {
            return;
        }
        let data = std::mem::take(&mut self.data).join("\n");
        if data.trim() == "[DONE]" {
            self.done = true;
            return;
        }
        if data.is_empty() {
            return;
        }
        out.push(data);
    }
}

/// Parse all bytes as one stream. Mostly useful for tests and small bodies.
#[cfg(test)]
pub fn parse_all(bytes: &[u8]) -> Vec<String> {
    let mut parser = SseParser::new();
    let mut events = parser.push(bytes);
    events.extend(parser.finish());
    events
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn feed_chunks(bytes: &[u8], cuts: &[usize]) -> Vec<String> {
        let mut parser = SseParser::new();
        let mut out = Vec::new();
        let mut sorted: Vec<usize> = cuts.iter().map(|&cut| cut.min(bytes.len())).collect();
        sorted.sort_unstable();
        let mut start = 0;
        for cut in sorted {
            if cut > start {
                out.extend(parser.push(&bytes[start..cut]));
                start = cut;
            }
        }
        out.extend(parser.push(&bytes[start..]));
        out.extend(parser.finish());
        out
    }

    #[test]
    fn skips_comments_and_stops_at_done() {
        let input = b": OPENROUTER PROCESSING\n\n\
                      data: {\"a\":1}\n\n\
                      : keep-alive\n\
                      data: {\"b\":2}\n\n\
                      data: [DONE]\n\n\
                      data: {\"ignored\":true}\n\n";
        let mut parser = SseParser::new();
        let mut events = parser.push(input);
        events.extend(parser.finish());
        assert_eq!(events, vec!["{\"a\":1}".to_owned(), "{\"b\":2}".to_owned()]);
        assert!(parser.is_done());
        assert!(parser.push(b"data: {\"late\":true}\n\n").is_empty());
    }

    #[test]
    fn joins_multiline_data_and_handles_crlf() {
        let bytes = b"data: first\r\ndata: second\r\n\r\ndata: third\r\n\r\n";
        assert_eq!(
            parse_all(bytes),
            vec!["first\nsecond".to_owned(), "third".to_owned()]
        );
    }

    #[test]
    fn splits_inside_a_utf8_character() {
        let payload = "नमस्ते दुनिया 🌍";
        let bytes = format!("data: {payload}\n\n").into_bytes();
        let cuts: Vec<usize> = (1..bytes.len()).collect();
        assert_eq!(feed_chunks(&bytes, &cuts), vec![payload.to_owned()]);
        assert_eq!(parse_all(&bytes), vec![payload.to_owned()]);
    }

    #[test]
    fn finish_flushes_unterminated_event() {
        let mut parser = SseParser::new();
        assert!(parser.push(b"data: no trailing newline").is_empty());
        assert_eq!(parser.finish(), vec!["no trailing newline".to_owned()]);
    }

    fn sse_text() -> impl Strategy<Value = String> {
        let chars = prop::sample::select(vec![
            'a', 'b', 'C', '0', ' ', '{', '}', '"', ':', 'क', 'ष', '्', 'र', 'े', 'é', '😀',
        ]);
        prop::collection::vec(chars, 1..16).prop_map(|chars| chars.into_iter().collect())
    }

    fn sse_events() -> impl Strategy<Value = Vec<String>> {
        prop::collection::vec(sse_text(), 0..8)
    }

    fn build_sse(events: &[String]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (index, event) in events.iter().enumerate() {
            if index % 2 == 0 {
                bytes.extend_from_slice(b": OPENROUTER PROCESSING\n");
            }
            bytes.extend_from_slice(b"data: ");
            bytes.extend_from_slice(event.as_bytes());
            if index % 3 == 0 {
                bytes.extend_from_slice(b"\r\n\r\n");
            } else {
                bytes.extend_from_slice(b"\n\n");
            }
        }
        bytes.extend_from_slice(b"data: [DONE]\n\n");
        bytes.extend_from_slice(b"data: ignored after done\n\n");
        bytes
    }

    proptest! {
        #[test]
        fn same_events_however_bytes_are_split(
            events in sse_events(),
            chunk_size in 1usize..14,
            cuts in prop::collection::vec(0usize..200, 0..20),
        ) {
            let bytes = build_sse(&events);
            let whole = parse_all(&bytes);
            prop_assert_eq!(&whole, &events);

            let byte_by_byte = feed_chunks(&bytes, &(1..bytes.len()).collect::<Vec<_>>());
            prop_assert_eq!(&byte_by_byte, &whole);

            let fixed = feed_chunks(
                &bytes,
                &(chunk_size..bytes.len()).step_by(chunk_size).collect::<Vec<_>>(),
            );
            prop_assert_eq!(&fixed, &whole);

            let arbitrary = feed_chunks(&bytes, &cuts);
            prop_assert_eq!(&arbitrary, &whole);
        }

        #[test]
        fn never_panics_on_random_bytes(
            bytes in prop::collection::vec(any::<u8>(), 0..600),
            chunk_size in 1usize..18,
        ) {
            let whole = parse_all(&bytes);
            let fixed = feed_chunks(
                &bytes,
                &(chunk_size..bytes.len()).step_by(chunk_size).collect::<Vec<_>>(),
            );
            prop_assert_eq!(&fixed, &whole);
            let byte_by_byte = feed_chunks(&bytes, &(1..bytes.len()).collect::<Vec<_>>());
            prop_assert_eq!(&byte_by_byte, &whole);
        }
    }
}
