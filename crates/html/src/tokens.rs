//! HTML in pieces: tags, text and comments, as browsers cut it. Nothing is
//! an error; what cannot be a tag is text.

use std::borrow::Cow;

use crate::entities;

/// More attributes than this on one tag are left out.
const MAX_ATTRS: usize = 64;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Token<'a> {
    Start(Tag<'a>),
    /// Name in lower case.
    End(String),
    Text(Cow<'a, str>),
    /// What a `<style>` holds.
    Sheet(&'a str),
    /// `<![if !supportLists]>`: what is in it, `![if` and `]` left out.
    /// `<![endif]>` gives an empty one.
    Condition(&'a str),
    /// The marks around what was copied; true for the first.
    Fragment(bool),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tag<'a> {
    /// In lower case, with its prefix if it has one: `o:p`.
    pub name: String,
    attrs: Vec<(&'a str, Cow<'a, str>)>,
    /// `<br/>`
    pub closed: bool,
}

impl Tag<'_> {
    pub fn attr(&self, name: &str) -> Option<&str> {
        let all = self.attrs.iter();
        let found = all.into_iter().find(|(n, _)| n.eq_ignore_ascii_case(name));
        found.map(|(_, v)| v.as_ref())
    }

    /// A whole number, such as the 3 in `colspan=3`.
    pub fn number(&self, name: &str) -> Option<u32> {
        let v = self.attr(name)?.trim();
        let end = v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len());
        v[..end].parse().ok()
    }
}

/// Elements whose content is not HTML and is never shown.
const HIDDEN: &[&str] = &["script", "xml", "title", "noembed", "noframes", "template"];

pub(crate) struct Tokens<'a> {
    html: &'a str,
    at: usize,
}

impl<'a> Tokens<'a> {
    pub fn new(html: &'a str) -> Self {
        Tokens { html, at: 0 }
    }

    /// The place of `</name` from here on, or the end.
    fn end_of(&self, name: &str) -> usize {
        let bytes = self.html.as_bytes();
        let mut from = self.at;
        while let Some(i) = self.html[from..].find("</").map(|i| from + i) {
            let word = bytes.get(i + 2..i + 2 + name.len());
            let next = bytes.get(i + 2 + name.len());
            if word.is_some_and(|w| w.eq_ignore_ascii_case(name.as_bytes()))
                && next.is_none_or(|c| !c.is_ascii_alphanumeric())
            {
                return i;
            }
            from = i + 2;
        }
        self.html.len()
    }

    fn after(&self, from: usize, end: &str) -> usize {
        let found = self.html[from..].find(end);
        found.map_or(self.html.len(), |i| from + i + end.len())
    }

    /// `<!`: a comment, a condition or something to leave out.
    fn declaration(&mut self) -> Option<Token<'a>> {
        let rest = &self.html[self.at..];
        if rest.starts_with("<!--") {
            for (mark, start) in [("StartFragment", true), ("EndFragment", false)] {
                if rest[4..].trim_start().starts_with(mark) {
                    self.at = self.after(self.at, "-->");
                    return Some(Token::Fragment(start));
                }
            }
            // `<!-->` and `<!--->` are whole comments.
            self.at = match rest[4..].starts_with('>') || rest[4..].starts_with("->") {
                true => self.after(self.at + 4, ">"),
                false => self.after(self.at + 4, "-->"),
            };
            return None;
        }
        let start = self.at;
        self.at = self.after(start, ">");
        let inside = self.html[start..self.at].trim_end_matches('>');
        let inside = inside.strip_prefix("<![")?.trim_end_matches(']');
        match inside.strip_prefix("if") {
            Some(c) => Some(Token::Condition(c.trim())),
            None if inside.starts_with("endif") => Some(Token::Condition("")),
            None => None,
        }
    }

    fn start_tag(&mut self) -> Tag<'a> {
        let bytes = self.html.as_bytes();
        let mut at = self.at + 1;
        let from = at;
        let ends = |c: u8| c.is_ascii_whitespace() || c == b'>' || c == b'/';
        while bytes.get(at).is_some_and(|c| !ends(*c)) {
            at += 1;
        }
        let mut tag = Tag {
            name: self.html[from..at].to_ascii_lowercase(),
            attrs: Vec::new(),
            closed: false,
        };
        loop {
            while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
                at += 1;
            }
            match bytes.get(at) {
                None => break,
                Some(b'>') => {
                    at += 1;
                    break;
                }
                Some(b'/') => {
                    at += 1;
                    tag.closed = bytes.get(at) == Some(&b'>');
                    continue;
                }
                Some(_) => {}
            }
            let from = at;
            while bytes.get(at).is_some_and(|c| !ends(*c) && *c != b'=') {
                at += 1;
            }
            let name = &self.html[from..at];
            let mut look = at;
            while bytes.get(look).is_some_and(u8::is_ascii_whitespace) {
                look += 1;
            }
            let mut value = "";
            if bytes.get(look) == Some(&b'=') {
                at = look + 1;
                while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
                    at += 1;
                }
                let from = at;
                match bytes.get(at) {
                    Some(q @ (b'"' | b'\'')) => {
                        let end = self.html[from + 1..].find(*q as char);
                        let end = end.map_or(self.html.len(), |i| from + 1 + i);
                        value = &self.html[from + 1..end];
                        at = (end + 1).min(self.html.len());
                    }
                    _ => {
                        let ends = |c: u8| c.is_ascii_whitespace() || c == b'>';
                        while bytes.get(at).is_some_and(|c| !ends(*c)) {
                            at += 1;
                        }
                        value = &self.html[from..at];
                    }
                }
            }
            if !name.is_empty() && tag.attrs.len() < MAX_ATTRS {
                tag.attrs.push((name, decode(value)));
            }
        }
        self.at = at;
        tag
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        loop {
            let rest = &self.html[self.at..];
            let second = *rest.as_bytes().get(1).unwrap_or(&0);
            if rest.is_empty() {
                return None;
            }
            if rest.starts_with('<') && (second == b'!' || second == b'?') {
                if second == b'?' {
                    self.at = self.after(self.at, ">");
                } else if let Some(t) = self.declaration() {
                    return Some(t);
                }
                continue;
            }
            if rest.starts_with("</") {
                let end = self.after(self.at, ">");
                let name = rest[2..end - self.at].trim_end_matches('>').trim();
                self.at = end;
                let name = name.split_ascii_whitespace().next().unwrap_or_default();
                return Some(Token::End(name.to_ascii_lowercase()));
            }
            if rest.starts_with('<') && second.is_ascii_alphabetic() {
                let tag = self.start_tag();
                let name = tag.name.as_str();
                if tag.closed && name != "script" && name != "style" {
                    return Some(Token::Start(tag));
                }
                if HIDDEN.contains(&name) {
                    self.at = self.end_of(name);
                    self.at = self.after(self.at, ">");
                    continue;
                }
                if name == "style" {
                    let from = self.at;
                    let end = self.end_of(name);
                    self.at = self.after(end, ">");
                    return Some(Token::Sheet(&self.html[from..end]));
                }
                return Some(Token::Start(tag));
            }
            // Text to the next `<` that starts something.
            let from = self.at;
            let mut at = from + usize::from(rest.starts_with('<'));
            let bytes = self.html.as_bytes();
            while let Some(i) = self.html[at..].find('<').map(|i| at + i) {
                at = i;
                let c = bytes.get(i + 1).copied().unwrap_or(0);
                if c.is_ascii_alphabetic() || matches!(c, b'/' | b'!' | b'?') {
                    break;
                }
                at = i + 1;
            }
            let c = bytes.get(at + 1).copied().unwrap_or(0);
            let stops = bytes.get(at) == Some(&b'<')
                && (c.is_ascii_alphabetic() || matches!(c, b'/' | b'!' | b'?'));
            self.at = if stops { at } else { self.html.len() };
            return Some(Token::Text(decode(&self.html[from..self.at])));
        }
    }
}

/// `text` with `&amp;`, `&#8230;` and `&#x20ac;` as the characters they are.
pub(crate) fn decode(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        // The longest name has 31 letters.
        let end = rest.bytes().take(33).position(|c| c == b';');
        let whole = end.map(|e| (&rest[..e], e + 1));
        if let Some(number) = rest.strip_prefix('#') {
            let (hex, digits) = match number.strip_prefix(['x', 'X']) {
                Some(d) => (16, d),
                None => (10, number),
            };
            let len = digits
                .bytes()
                .take_while(|c| (*c as char).is_digit(hex))
                .count();
            if len > 0 {
                let c = u32::from_str_radix(&digits[..len], hex).ok();
                out.push(c.and_then(character).unwrap_or('\u{fffd}'));
                let used = rest.len() - digits.len() + len;
                rest = rest[used..].strip_prefix(';').unwrap_or(&rest[used..]);
                continue;
            }
        } else if let Some((s, len)) = whole.and_then(|(n, l)| Some((entities::named(n)?, l))) {
            out.push_str(s);
            rest = &rest[len..];
            continue;
        } else if let Some((s, len)) = entities::bare(rest) {
            out.push_str(s);
            rest = &rest[len..];
            continue;
        }
        out.push('&');
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// The numbers from 128 to 159 are meant as Windows has them.
fn character(c: u32) -> Option<char> {
    const WINDOWS: [char; 32] = [
        '€', '\u{fffd}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{fffd}', 'Ž',
        '\u{fffd}', '\u{fffd}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ',
        '\u{fffd}', 'ž', 'Ÿ',
    ];
    match c {
        0 => None,
        128..160 => Some(WINDOWS[c as usize - 128]),
        c => char::from_u32(c),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(html: &str) -> Vec<Token<'_>> {
        Tokens::new(html).collect()
    }

    #[test]
    fn tags_and_text_are_cut_as_browsers_do() {
        let t = all("a < b<P Class=x data-a='1>2' checked>c&lt;d</p ><br/>");
        assert_eq!(t[0], Token::Text("a < b".into()));
        let Token::Start(p) = &t[1] else { panic!() };
        assert_eq!((p.name.as_str(), p.attr("class")), ("p", Some("x")));
        assert_eq!(
            (p.attr("data-a"), p.attr("checked")),
            (Some("1>2"), Some(""))
        );
        assert_eq!(t[2], Token::Text("c<d".into()));
        assert_eq!(t[3], Token::End("p".into()));
        assert!(matches!(&t[4], Token::Start(b) if b.name == "br" && b.closed));
        assert_eq!(t.len(), 5);
    }

    #[test]
    fn scripts_and_comments_are_gone() {
        let t = all(
            "a<script>if (a</b) '</scripty>'</SCRIPT>b<!-- <b>x</b> -->c<!--[if mso]>y<![endif]-->",
        );
        let text: String = t
            .iter()
            .map(|t| match t {
                Token::Text(t) => t.to_string(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(text, "abc");
    }

    #[test]
    fn conditions_of_word_are_told() {
        let t = all("<![if !supportLists]>1.<![endif]>One");
        assert_eq!(t[0], Token::Condition("!supportLists"));
        assert_eq!(t[2], Token::Condition(""));
        assert_eq!(all("<style><!-- p {a:b} --></style>x").len(), 2);
    }

    #[test]
    fn characters_have_names_and_numbers() {
        assert_eq!(
            decode("&#2344;&#x947; &euro;&#128; &nosuch; &amp &"),
            "ने €€ &nosuch; & &"
        );
        assert_eq!(decode("&#0;&#xffffffff;"), "\u{fffd}\u{fffd}");
        assert_eq!(decode("a&nbsp;b&hellip;"), "a\u{a0}b…");
    }
}
