//! The format painter, links and word counts.

use std::ops::Range;

use ed_model::doc::{
    BlockId, CharFormat, CharProp, Container, Link, OBJECT, ParaFormat, ParaProp, Pos, RichText,
};
use ed_model::doc_ops::DocOp;
use ed_render::Point;
use ed_text::Shaper;

use super::DocEditor;
use super::core::{Core, count_words};
use super::edit::Plan;

/// Formatting taken from one place to put on another.
#[derive(Clone, Debug, PartialEq)]
pub struct Brush {
    chars: CharFormat,
    /// Only taken with a whole paragraph or without a selection.
    para: Option<ParaFormat>,
}

/// What a word count shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub pages: usize,
    pub words: usize,
    /// Letters as a reader counts them: क्षि is one.
    pub letters: usize,
    /// The same without spaces.
    pub letters_without_spaces: usize,
    pub paragraphs: usize,
    pub lines: usize,
}

/// A link at the caret or in the selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkState {
    /// The linked or selected text.
    pub text: String,
    /// Empty when there is no link yet.
    pub address: String,
}

/// `address` as a link holds it, when it is one that may be opened: a web
/// page or a mail address. What was typed without its beginning gets it.
pub fn link_address(address: &str) -> Option<String> {
    let address = address.trim();
    if address.is_empty() || address.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let lower = address.to_lowercase();
    let after = |start: &str| {
        lower
            .strip_prefix(start)
            .is_some_and(|rest| !rest.is_empty())
    };
    if after("http://") || after("https://") || after("mailto:") {
        return Some(address.to_string());
    }
    // Any other scheme, such as file: or javascript:, is not for opening.
    let head = address.split(['/', '?', '#']).next().unwrap_or_default();
    if let Some((name, host)) = head.split_once('@') {
        let good = !name.is_empty() && host.contains('.') && !head.contains(':');
        return good.then(|| format!("mailto:{address}"));
    }
    let port = head
        .split_once(':')
        .is_none_or(|(_, p)| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    (head.contains('.') && !head.starts_with('.') && !head.ends_with('.') && port)
        .then(|| format!("https://{address}"))
}

fn plain(f: &CharFormat) -> CharFormat {
    CharFormat {
        link: None,
        origin: None,
        ..f.untracked()
    }
}

/// Every character property as `f` has it.
fn char_props(f: &CharFormat) -> Vec<CharProp> {
    let f = f.clone();
    vec![
        CharProp::Style(f.style),
        CharProp::Bold(f.bold),
        CharProp::BoldCs(f.bold_cs),
        CharProp::Italic(f.italic),
        CharProp::ItalicCs(f.italic_cs),
        CharProp::Underline(f.underline),
        CharProp::Strike(f.strike),
        CharProp::DoubleStrike(f.double_strike),
        CharProp::Font(f.font),
        CharProp::FontEastAsia(f.font_east_asia),
        CharProp::FontCs(f.font_cs),
        CharProp::Size(f.size),
        CharProp::SizeCs(f.size_cs),
        CharProp::Color(f.color),
        CharProp::Highlight(f.highlight),
        CharProp::Vertical(f.vertical),
        CharProp::Kern(f.kern),
        CharProp::Ligatures(f.ligatures),
        CharProp::Spacing(f.spacing),
        CharProp::Look(f.look),
    ]
}

fn para_props(f: &ParaFormat) -> Vec<ParaProp> {
    vec![
        ParaProp::Style(f.style.clone()),
        ParaProp::Align(f.align.clone()),
        ParaProp::SpaceBefore(f.space_before),
        ParaProp::SpaceAfter(f.space_after),
        ParaProp::LineSpacing(f.line_spacing),
        ParaProp::IndentLeft(f.indent_left),
        ParaProp::IndentRight(f.indent_right),
        ParaProp::IndentFirst(f.indent_first),
        ParaProp::List(f.list),
        ParaProp::ListLevel(f.list_level),
        ParaProp::Borders(f.borders.clone()),
        ParaProp::Shading(f.shading.clone()),
    ]
}

impl<S: Shaper> Core<S> {
    /// The link at `p` and all the text of its paragraph that has it. At
    /// the end of a link the caret is still in it.
    pub(crate) fn link_at(&self, p: Pos) -> Option<(Link, Range<usize>)> {
        let text = &self.doc.paragraph(p.block)?.text;
        let mut at = 0;
        let mut found: Option<(Link, Range<usize>)> = None;
        for span in &text.spans {
            let range = at..at + span.len;
            at = range.end;
            let same = |f: &(Link, Range<usize>)| span.format.link.as_ref() == Some(&f.0);
            match &mut found {
                Some(f) if f.1.end == range.start && same(f) => f.1.end = range.end,
                Some(f) if f.1.contains(&p.offset) || f.1.end == p.offset => break,
                _ => found = span.format.link.clone().map(|l| (l, range)),
            }
        }
        found.filter(|f| f.1.contains(&p.offset) || f.1.end == p.offset)
    }

    fn counts_of(&self, text: &str) -> Counts {
        let text: String = text.chars().filter(|c| *c != OBJECT).collect();
        let stops = self.shaper.graphemes(&text);
        let ends: Vec<usize> = stops.iter().copied().skip(1).chain([text.len()]).collect();
        let mut c = Counts {
            words: count_words(&text),
            ..Counts::default()
        };
        for (start, end) in stops.into_iter().zip(ends) {
            let Some(letter) = text.get(start..end).filter(|l| !l.is_empty()) else {
                continue;
            };
            if letter.chars().any(char::is_control) && letter != "\t" {
                continue;
            }
            c.letters += 1;
            c.letters_without_spaces += usize::from(!letter.chars().all(char::is_whitespace));
        }
        c.paragraphs = usize::from(c.letters_without_spaces > 0);
        c
    }
}

impl<S: Shaper> DocEditor<S> {
    // ---- Format painter ----

    /// The formatting at the start of the selection.
    pub fn pick_format(&self) -> Brush {
        let (a, b) = self.core.ordered();
        let para = self.core.doc.paragraph(a.block);
        let chars = match para {
            Some(p) if a != b && a.offset < p.text.len() => p.text.format_at(a.offset).cloned(),
            _ => None,
        };
        let whole = a == b || a.block != b.block || {
            a.offset == 0 && b.offset == self.core.para_text(b.block).len()
        };
        Brush {
            chars: plain(&chars.unwrap_or_else(|| self.core.typing_format(a))),
            para: para.filter(|_| whole).map(|p| p.format.clone()),
        }
    }

    /// Gives the selection, or the word at the caret, the picked formatting
    /// in place of its own.
    pub fn put_format(&mut self, brush: &Brush) {
        let (mut a, mut b) = self.core.ordered();
        if a == b {
            self.core.select_word(a);
            (a, b) = self.core.ordered();
        }
        let whole = a.block != b.block || {
            a.offset == 0 && b.offset == self.core.para_text(b.block).len()
        };
        let mut ops = Vec::new();
        if let Some(f) = brush.para.as_ref().filter(|_| whole) {
            ops = self
                .core
                .para_ops(self.core.selected_paras(), &para_props(f));
        }
        ops.extend(self.core.char_ops(a, b, &char_props(&brush.chars)));
        let _ = self.apply_ops("Format painter", ops);
    }

    // ---- Links ----

    /// The link at the caret, or what is selected to make one of; `None`
    /// where there can be no link, as over several paragraphs.
    pub fn link_state(&self) -> Option<LinkState> {
        let (a, b) = self.core.ordered();
        if a.block != b.block {
            return None;
        }
        let text = self.core.para_text(a.block);
        let clean = |r: Range<usize>| text[r].chars().filter(|c| *c != OBJECT).collect();
        Some(match self.core.link_at(a) {
            Some((link, r)) if b.offset <= r.end => LinkState {
                text: clean(r),
                address: link
                    .url
                    .or(link.anchor.map(|a| format!("#{a}")))
                    .unwrap_or_default(),
            },
            _ => LinkState {
                text: clean(a.offset..b.offset),
                address: String::new(),
            },
        })
    }

    /// Makes the selection, or the link the caret is in, a link to
    /// `address` that reads `text`; without either, inserts one. Returns
    /// false when the address is not one that can be opened.
    pub fn set_link(&mut self, text: &str, address: &str) -> bool {
        let Some(address) = link_address(address) else {
            return false;
        };
        let (mut a, mut b) = self.core.ordered();
        if a.block != b.block {
            return false;
        }
        if let Some((_, r)) = self.core.link_at(a).filter(|(_, r)| b.offset <= r.end) {
            (a.offset, b.offset) = (r.start, r.end);
        }
        let link = Link {
            url: Some(address.clone()),
            anchor: None,
            tooltip: None,
        };
        let style = Some("Hyperlink".to_string());
        let style = style.filter(|s| self.core.doc.styles.contains_key(s));
        let text: String = text.trim().replace(['\n', '\r'], " ");
        let text = if text.is_empty() { address } else { text };
        let old: String = self.core.para_text(a.block)[a.offset..b.offset].to_string();
        let mut props = vec![CharProp::Link(Some(link))];
        if style.is_some() {
            props.push(CharProp::Style(style));
        }
        let plan = if a != b && old.chars().filter(|c| *c != OBJECT).eq(text.chars()) {
            let ops = self.core.char_ops(a, b, &props);
            let after = self.core.sel;
            Plan::new(ops, after)
        } else {
            let mut format = self.core.typing_format(a);
            if a != b {
                let p = self.core.doc.paragraph(a.block);
                let first = p.and_then(|p| p.text.format_at(a.offset));
                format = first.map_or(format, |f| f.untracked());
            }
            format.origin = None;
            props.iter().for_each(|p| format.apply(p));
            self.core.plan_put(a, b, RichText::plain(&text, format))
        };
        self.history.end_merge();
        let done = self.run("Link", None, plan).is_ok();
        self.history.end_merge();
        done
    }

    /// Takes the link at the caret, or all links in the selection, away and
    /// leaves the text.
    pub fn remove_link(&mut self) {
        let (mut a, mut b) = self.core.ordered();
        if let Some((_, r)) = self
            .core
            .link_at(a)
            .filter(|(_, r)| a.block == b.block && b.offset <= r.end)
        {
            (a.offset, b.offset) = (r.start, r.end);
        }
        let mut ops = Vec::new();
        for (block, range) in self.core.ranges_between(a, b) {
            let Some(p) = self.core.doc.paragraph(block) else {
                continue;
            };
            let mut at = 0;
            for span in &p.text.spans {
                let (s, e) = (at.max(range.start), (at + span.len).min(range.end));
                at += span.len;
                if s >= e || span.format.link.is_none() {
                    continue;
                }
                let mut props = vec![CharProp::Link(None)];
                if span.format.style.as_deref() == Some("Hyperlink") {
                    props.push(CharProp::Style(None));
                }
                ops.push(DocOp::FormatText {
                    at: Pos::new(block, s),
                    len: e - s,
                    props,
                });
            }
        }
        let _ = self.apply_ops("Remove link", ops);
    }

    /// The address of the link under a point, if it is one that may be
    /// opened. Opening it is up to the caller, on the user's click only.
    pub fn link_under(&mut self, at: Point) -> Option<String> {
        link_address(&self.seen(|e| e.link_at_point(at))?.url?)
    }

    /// Goes to the place in the document that the link under a point leads
    /// to, as from a table of contents to a heading.
    pub fn follow_link(&mut self, at: Point) -> bool {
        let place = self.link_place(at);
        if let Some(p) = place {
            self.close_header();
            self.select_range(p, p);
        }
        place.is_some()
    }

    /// Where the link under a point leads to in the document.
    pub fn link_place(&mut self, at: Point) -> Option<Pos> {
        let link = self.seen(|e| e.link_at_point(at))?;
        let name = match (link.url, link.anchor) {
            (None, Some(name)) => name,
            (Some(url), _) => url.strip_prefix('#')?.to_string(),
            _ => return None,
        };
        let start = self.core.doc.bookmark(&name)?.start;
        (self.core.doc.story(start.block) == Some(Container::Body)).then_some(start)
    }

    fn link_at_point(&mut self, at: Point) -> Option<Link> {
        let y = self.core.view_top() + at.y as f64;
        let (p, _) = self.core.hit(at.x, y);
        let (link, range) = self.core.link_at(p)?;
        // Beside the text of a line the nearest place in it is not under
        // the mouse.
        let (x0, y0, h) = self.core.caret(Pos::new(p.block, range.start), false);
        let (x1, y1, _) = self.core.caret(Pos::new(p.block, range.end), true);
        let beside = (y < y0 + h as f64 && at.x < x0) || (y >= y1 && at.x > x1);
        let (_, top, h) = self.core.caret(p, false);
        let off = y < top - h as f64 || y > top + 2.0 * h as f64;
        (!beside && !off).then_some(link)
    }

    // ---- Counting ----

    /// Counts the selection, or the whole text. Counting lines and pages
    /// lays the whole text out, so this is for a command, not for typing.
    pub fn counts(&mut self) -> Counts {
        let (a, b) = self.core.ordered();
        let selected = a != b;
        if !selected {
            self.lay_out_all();
        }
        let core = &self.core;
        let ranges = match selected {
            true => core.ranges_between(a, b),
            false => {
                let body = core.body_paras();
                let all = body.into_iter();
                all.map(|b| (b, 0..usize::MAX)).collect()
            }
        };
        let mut sum = Counts::default();
        for (block, r) in ranges {
            let text = core.para_text(block);
            let c = core.counts_of(&text[r.start..r.end.min(text.len())]);
            sum.words += c.words;
            sum.letters += c.letters;
            sum.letters_without_spaces += c.letters_without_spaces;
            sum.paragraphs += c.paragraphs;
            if let Some(l) = core.body_layout(block).filter(|_| c.paragraphs > 0) {
                let inside = |l: &&super::para::Line| l.start < r.end && l.end > r.start;
                sum.lines += l.lines.iter().filter(inside).count();
            }
        }
        sum.pages = match selected {
            true => {
                let (_, ya, _) = self.core.caret(a, false);
                let (_, yb, _) = self.core.caret(b, true);
                self.core.page_of(yb) + 1 - self.core.page_of(ya).min(self.core.page_of(yb))
            }
            false => self.core.pages_total(),
        };
        sum
    }

    /// Words in the selection, for the status bar; `None` without one, or
    /// when it is too long to count at every movement.
    pub fn selected_words(&self) -> Option<usize> {
        const MOST: usize = 2_000;
        let (a, b) = self.core.ordered();
        if a == b {
            return None;
        }
        let (i, j) = (self.core.item_of(a.block)?, self.core.item_of(b.block)?);
        if j - i.min(j) > MOST {
            return None;
        }
        let ranges = self.core.ranges_between(a, b);
        let count =
            |(b, r): &(BlockId, Range<usize>)| count_words(&self.core.para_text(*b)[r.clone()]);
        Some(ranges.iter().map(count).sum())
    }
}

#[cfg(test)]
mod tests {
    use super::super::header_tests::{doc, editor};
    use super::super::{Motion, StyleChoice};
    use super::*;
    use ed_model::doc::Align;

    #[test]
    fn only_web_and_mail_addresses_are_links() {
        let ok = |a: &str| link_address(a);
        assert_eq!(ok("https://a.b/c?d"), Some("https://a.b/c?d".into()));
        assert_eq!(ok(" HTTP://a.b "), Some("HTTP://a.b".into()));
        assert_eq!(
            ok("www.nepal.gov.np/x"),
            Some("https://www.nepal.gov.np/x".into())
        );
        assert_eq!(ok("a.b:8080/x"), Some("https://a.b:8080/x".into()));
        assert_eq!(ok("me@site.org"), Some("mailto:me@site.org".into()));
        assert_eq!(ok("नेपाल.भारत"), Some("https://नेपाल.भारत".into()));
        for bad in [
            "",
            "https://",
            "file:///C:/x.exe",
            "javascript:alert(1)",
            "javascript:a.b",
            "C:\\x.exe",
            "\\\\server\\share.x",
            "word",
            "a b.c",
            "ms-word:a.b",
        ] {
            if bad.starts_with("\\\\") {
                // Becomes a web address, never a file on a server.
                assert!(ok(bad).is_none_or(|a| a.starts_with("https://")));
                continue;
            }
            assert_eq!(ok(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_painter_takes_formatting_from_one_place_to_another() {
        let mut e = editor(doc(4));
        let ids = e.doc().body().to_vec();
        e.select_range(Pos::new(ids[1], 0), Pos::new(ids[1], 6));
        e.apply_style(StyleChoice::Heading1);
        e.toggle_bold();
        e.set_color(Some(0xFF0000));
        e.set_align(Align::Center);
        let brush = e.pick_format();
        // A whole paragraph gets all of it.
        e.select_range(Pos::new(ids[2], 0), Pos::new(ids[2], 6));
        e.toggle_italic();
        e.put_format(&brush);
        let (a, b) = (
            e.doc().paragraph(ids[1]).unwrap(),
            e.doc().paragraph(ids[2]).unwrap(),
        );
        assert_eq!(a.format, b.format);
        assert_eq!(a.text.spans, b.text.spans);
        // A word gets the look of the letters only.
        e.select_range(Pos::new(ids[3], 1), Pos::new(ids[3], 1));
        e.put_format(&brush);
        let p = e.doc().paragraph(ids[3]).unwrap();
        assert_eq!(p.text.format_at(0).unwrap().bold, Some(true));
        assert_eq!(p.text.format_at(5).unwrap().bold, None);
        assert_eq!(p.format.align, None);
        e.undo();
        assert_eq!(
            e.doc()
                .paragraph(ids[3])
                .unwrap()
                .text
                .format_at(0)
                .unwrap()
                .bold,
            None
        );
    }

    #[test]
    fn links_are_made_changed_found_and_removed() {
        let mut e = editor(doc(2));
        let id = e.doc().body()[1];
        e.select_range(Pos::new(id, 0), Pos::new(id, 4));
        assert!(!e.set_link("Body", "file:///C:/x"));
        assert!(e.set_link("Body", "example.com"));
        let link = |e: &DocEditor<ed_text::FakeShaper>, at: usize| {
            let p = e.doc().paragraph(id).unwrap();
            p.text.format_at(at).and_then(|f| f.link.clone()?.url)
        };
        assert_eq!(link(&e, 0).as_deref(), Some("https://example.com"));
        assert_eq!(link(&e, 4), None);
        // With the caret in it, the whole link is changed.
        e.select_range(Pos::new(id, 2), Pos::new(id, 2));
        assert_eq!(e.link_state().unwrap().text, "Body");
        assert!(e.set_link("Site", "https://b.org"));
        assert_eq!(e.core.para_text(id), "Site 0");
        assert_eq!(link(&e, 3).as_deref(), Some("https://b.org"));
        let (x, y) = e.core.origin(id);
        let y = (y - e.core.view_top()) as f32 + 4.0;
        assert_eq!(
            e.link_under(Point { x: x + 4.0, y }).as_deref(),
            Some("https://b.org")
        );
        assert_eq!(e.link_under(Point { x: x + 400.0, y }), None);
        assert_eq!(
            e.link_under(Point {
                x: x + 4.0,
                y: y + 30.0
            }),
            None
        );
        e.remove_link();
        assert_eq!(link(&e, 0), None);
        // Without a selection a new one goes in, and typing goes on after it.
        e.move_cursor(Motion::LineEnd, false);
        assert!(e.set_link("", "me@b.org"));
        e.type_text("!");
        assert_eq!(e.core.para_text(id), "Site 0mailto:me@b.org!");
        assert_eq!(link(&e, 8).as_deref(), Some("mailto:me@b.org"));
        assert_eq!(link(&e, 22), None);
        for _ in 0..5 {
            e.undo();
        }
        assert_eq!(e.doc(), &doc(2));
    }

    #[test]
    fn counts_letters_as_people_do() {
        // Letters are what the real shaper says they are.
        let shaper = ed_text::TextShaper::bundled().unwrap();
        let mut e = DocEditor::new(shaper, doc(0));
        e.set_viewport(1000.0);
        e.type_text("नमस्ते क्षि, two words\n\nlast");
        let c = e.counts();
        // न म स्ते क्षि , t w o w o r d s l a s t
        assert_eq!((c.words, c.paragraphs, c.pages, c.lines), (5, 2, 1, 2));
        assert_eq!(c.letters_without_spaces, 17);
        assert_eq!(c.letters, 20);
        let id = e.doc().body()[0];
        e.select_range(Pos::new(id, 0), Pos::new(id, "नमस्ते".len()));
        assert_eq!(e.selected_words(), Some(1));
        assert_eq!(
            (e.counts().words, e.counts().letters, e.counts().lines),
            (1, 3, 1)
        );
    }
}
