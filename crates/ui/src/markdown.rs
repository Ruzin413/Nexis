//! The Markdown that models write in their answers: read into blocks, and
//! drawn in the chat.
//!
//! Every text gives some blocks: signs that mean nothing are shown as they
//! are. While an answer still arrives, a sign may be cut in the middle; then
//! what is open counts to the end, and a sign that has only begun is left
//! out until the rest is there.

use std::ops::Range;

use gpui::{
    Div, ElementId, FontStyle, FontWeight, HighlightStyle, InteractiveText, SharedString,
    StrikethroughStyle, StyledText, UnderlineStyle, div, prelude::*, px, relative,
};

use crate::theme::{self, rgb};

/// How far a link's text and address are looked for.
const MAX_LINK: usize = 2048;
/// Brackets inside brackets in an address.
const MAX_BRACKETS: usize = 8;
const MAX_COLUMNS: usize = 20;
const MAX_DEPTH: usize = 4;
const CODE_FONT: &str = "Consolas";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Style {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
    link: bool,
}

/// Text with its styles, which cover it without gaps, and its links.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rich {
    text: SharedString,
    spans: Vec<(usize, Style)>,
    links: Vec<(Range<usize>, SharedString)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Paragraph(Rich),
    Heading(usize, Rich),
    Item {
        depth: usize,
        /// A dot, a box, or a number with its sign, as written.
        marker: SharedString,
        text: Rich,
    },
    Quote(Rich),
    Code(SharedString),
    /// The first row is the heading.
    Table(Vec<Align>, Vec<Vec<Rich>>),
    Rule,
}

/// What the lines read so far belong to.
enum Open {
    Nothing,
    Paragraph(String),
    Item(usize, String, String),
    Quote(String),
}

/// Reads `source`. `arriving` says that more of it may come.
pub fn parse(source: &str, arriving: bool) -> Vec<Block> {
    let lines: Vec<&str> = source.lines().collect();
    let mut blocks = Vec::new();
    let mut open = Open::Nothing;
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        let text = line.trim();
        // The end of what has arrived, in the middle of a line.
        let tail = arriving && at + 1 == lines.len() && !source.ends_with('\n');
        at += 1;
        if let Some(fence) = fence(text) {
            close(&mut open, &mut blocks, false);
            let mut code = String::new();
            while at < lines.len() {
                let line = lines[at];
                at += 1;
                let sign = line.trim();
                if sign.starts_with(fence)
                    && sign
                        .trim_matches(fence.chars().next().unwrap_or('`'))
                        .is_empty()
                {
                    break;
                }
                let cut =
                    arriving && at == lines.len() && !sign.is_empty() && fence.starts_with(sign);
                if !cut {
                    code.push_str(line);
                    code.push('\n');
                }
            }
            code.truncate(code.trim_end().len());
            blocks.push(Block::Code(code.into()));
        } else if text.is_empty() {
            close(&mut open, &mut blocks, false);
        } else if tail && only_begun(text) {
            // It may become a heading, a list, a line or code.
        } else if is_rule(text) {
            close(&mut open, &mut blocks, false);
            blocks.push(Block::Rule);
        } else if let Some((level, title)) = heading(text) {
            close(&mut open, &mut blocks, false);
            blocks.push(Block::Heading(level, inline(title, tail)));
        } else if text.contains('|')
            && let Some(aligns) = lines.get(at).and_then(|next| {
                let cut = arriving && at + 1 == lines.len();
                let mut aligns = delimiter_row(next, cut)?;
                if cut {
                    let columns = split_cells(text).count().min(MAX_COLUMNS);
                    aligns.resize(columns, Align::Left);
                }
                Some(aligns)
            })
        {
            close(&mut open, &mut blocks, false);
            let columns = aligns.len();
            let mut rows = vec![cells(text, columns, false)];
            at += 1;
            while at < lines.len() && lines[at].contains('|') {
                let cut = arriving && at + 1 == lines.len() && !source.ends_with('\n');
                rows.push(cells(lines[at].trim(), columns, cut));
                at += 1;
            }
            blocks.push(Block::Table(aligns, rows));
        } else if let Some((marker, rest)) = item(text) {
            close(&mut open, &mut blocks, false);
            let indent: usize = line
                .chars()
                .take_while(|c| c.is_whitespace())
                .map(|c| if c == '\t' { 4 } else { 1 })
                .sum();
            open = Open::Item((indent / 2).min(MAX_DEPTH), marker, rest.to_owned());
        } else if let Some(rest) = text.strip_prefix('>') {
            match &mut open {
                Open::Quote(quote) => add_line(quote, rest.trim()),
                _ => {
                    close(&mut open, &mut blocks, false);
                    open = Open::Quote(rest.trim().to_owned());
                }
            }
        } else {
            match &mut open {
                Open::Paragraph(old) | Open::Item(_, _, old) | Open::Quote(old) => {
                    add_line(old, text);
                }
                Open::Nothing => open = Open::Paragraph(text.to_owned()),
            }
        }
    }
    close(&mut open, &mut blocks, arriving);
    blocks
}

fn add_line(text: &mut String, line: &str) {
    text.push('\n');
    text.push_str(line);
}

fn close(open: &mut Open, blocks: &mut Vec<Block>, arriving: bool) {
    match std::mem::replace(open, Open::Nothing) {
        Open::Nothing => {}
        Open::Paragraph(text) => blocks.push(Block::Paragraph(inline(&text, arriving))),
        Open::Quote(text) => blocks.push(Block::Quote(inline(&text, arriving))),
        Open::Item(depth, marker, text) => blocks.push(Block::Item {
            depth,
            marker: marker.into(),
            text: inline(&text, arriving),
        }),
    }
}

/// The sign that opens a block of code.
fn fence(line: &str) -> Option<&'static str> {
    ["```", "~~~"]
        .into_iter()
        // In "```x```" the code is in the line.
        .find(|f| line.strip_prefix(f).is_some_and(|rest| !rest.contains('`')))
}

/// Signs that say nothing before more of the line has come.
fn only_begun(line: &str) -> bool {
    let first = line.chars().next().unwrap_or(' ');
    match first {
        '#' | '`' | '~' | '-' | '*' | '_' | '+' | '>' | '|' => {
            line.len() <= 6 && line.chars().all(|c| c == first)
        }
        c if c.is_ascii_digit() => {
            line.len() <= 4
                && line
                    .trim_end_matches(['.', ')'])
                    .bytes()
                    .all(|b| b.is_ascii_digit())
                && line.ends_with(['.', ')'])
        }
        _ => false,
    }
}

fn is_rule(line: &str) -> bool {
    let Some(sign) = line.chars().next().filter(|c| "-*_".contains(*c)) else {
        return false;
    };
    line.chars().all(|c| c == sign || c == ' ') && line.matches(sign).count() >= 3
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let title = line.trim_start_matches('#');
    let level = line.len() - title.len();
    (1..=6).contains(&level).then_some(())?;
    let title = title.strip_prefix(' ')?.trim();
    // "## Title ##"
    let bare = title.trim_end_matches('#');
    let title = if bare.is_empty() || bare.ends_with(' ') {
        bare.trim()
    } else {
        title
    };
    Some((level, title))
}

fn item(line: &str) -> Option<(String, &str)> {
    if let Some(rest) = ["- ", "* ", "+ ", "\u{2022} "]
        .iter()
        .find_map(|sign| line.strip_prefix(sign))
    {
        let rest = rest.trim_start();
        for (sign, marker) in [
            ("[ ] ", "\u{2610}"),
            ("[x] ", "\u{2611}"),
            ("[X] ", "\u{2611}"),
        ] {
            if let Some(rest) = rest.strip_prefix(sign) {
                return Some((marker.to_owned(), rest));
            }
        }
        return Some(("\u{2022}".to_owned(), rest));
    }
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let rest = line[digits..].strip_prefix(['.', ')'])?;
    ((1..=9).contains(&digits) && rest.starts_with(' '))
        .then(|| (line[..=digits].to_owned(), rest.trim_start()))
}

/// The line under a table's heading, such as `|---|:-:|`. When it is `cut`,
/// its beginning is enough.
fn delimiter_row(line: &str, cut: bool) -> Option<Vec<Align>> {
    let line = line.trim();
    if line.is_empty() || !line.chars().all(|c| "|-: ".contains(c)) {
        return None;
    }
    if !line.contains('-') || !(line.contains('|') || cut) {
        return cut.then(Vec::new);
    }
    let aligns: Vec<Align> = split_cells(line)
        .map(|c| match (c.starts_with(':'), c.ends_with(':')) {
            (true, true) => Align::Center,
            (false, true) => Align::Right,
            _ => Align::Left,
        })
        .take(MAX_COLUMNS)
        .collect();
    Some(aligns)
}

/// The cells of a line, without the bars at its ends. `\|` is no bar.
fn split_cells(line: &str) -> impl Iterator<Item = &str> {
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = match line.strip_suffix('|') {
        Some(rest) if !rest.ends_with('\\') => rest,
        _ => line,
    };
    let mut escaped = false;
    line.split(move |c: char| {
        let bar = c == '|' && !escaped;
        escaped = c == '\\' && !escaped;
        bar
    })
    .map(str::trim)
}

fn cells(line: &str, columns: usize, cut: bool) -> Vec<Rich> {
    let mut row: Vec<Rich> = split_cells(line)
        .take(columns)
        .map(|cell| inline(cell, cut))
        .collect();
    row.resize(columns, Rich::default());
    row
}

// ---------------------------------------------------------------------------
// Inside a line

/// The signs that open and close a style.
const BOLD: usize = 0;
const ITALIC: usize = 2;
const STRIKE: usize = 4;

enum Token {
    Text(String),
    Code(String),
    Link(Rich, String),
    /// A sign, and whether another one makes a pair with it.
    Sign {
        kind: usize,
        written: &'static str,
        paired: bool,
    },
}

/// Reads bold, italic, struck, code and links.
fn inline(source: &str, arriving: bool) -> Rich {
    let mut tokens = tokens(source, arriving, true);
    // Signs still open: to the end if more may come, else plain text.
    if arriving {
        for token in &mut tokens {
            if let Token::Sign { paired, .. } = token {
                *paired = true;
            }
        }
    }
    build(tokens)
}

fn build(tokens: Vec<Token>) -> Rich {
    let mut text = String::new();
    let mut spans: Vec<(usize, Style)> = Vec::new();
    let mut links = Vec::new();
    let mut on = [false; 5];
    let mut add = |text: &mut String, piece: &str, style: Style| {
        if piece.is_empty() {
            return;
        }
        text.push_str(piece);
        match spans.last_mut() {
            Some((len, last)) if *last == style => *len += piece.len(),
            _ => spans.push((piece.len(), style)),
        }
    };
    for token in tokens {
        let style = Style {
            bold: on[BOLD] || on[BOLD + 1],
            italic: on[ITALIC] || on[ITALIC + 1],
            strike: on[STRIKE],
            ..Style::default()
        };
        match token {
            Token::Text(piece) => add(&mut text, &piece, style),
            Token::Code(piece) => add(
                &mut text,
                &piece,
                Style {
                    code: true,
                    ..style
                },
            ),
            Token::Sign {
                kind, paired: true, ..
            } => on[kind] = !on[kind],
            Token::Sign { written, .. } => add(&mut text, written, style),
            Token::Link(label, url) => {
                let from = text.len();
                let safe = is_safe(&url);
                let mut at = 0;
                for (len, own) in &label.spans {
                    let own = Style {
                        bold: own.bold || style.bold,
                        italic: own.italic || style.italic,
                        strike: own.strike || style.strike,
                        code: own.code,
                        link: safe,
                    };
                    add(&mut text, &label.text[at..at + len], own);
                    at += len;
                }
                let place = if safe { host(&url) } else { &url };
                // The text of a link must not hide where it goes.
                if !place.is_empty() && !label.text.contains(place) {
                    let end = text.len();
                    add(&mut text, &format!(" ({place})"), style);
                    if safe && end > from {
                        links.push((from..end, url.into()));
                    }
                } else if safe && text.len() > from {
                    links.push((from..text.len(), url.into()));
                }
            }
        }
    }
    Rich {
        text: text.into(),
        spans,
        links,
    }
}

/// Only web pages with encryption open, and no address that shows another
/// host's name before an `@`.
fn is_safe(url: &str) -> bool {
    url.starts_with("https://")
        && url.len() <= MAX_LINK
        && !url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "<>\"\\".contains(c))
        && !host(url).is_empty()
        && !host(url).contains('@')
}

fn host(url: &str) -> &str {
    let rest = url.strip_prefix("https://").unwrap_or("");
    rest.split(['/', '?', '#']).next().unwrap_or("")
}

fn tokens(source: &str, arriving: bool, links: bool) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    // The place in `out` of each kind's sign that waits for its pair.
    let mut open: [Option<usize>; 5] = [None; 5];
    // Lengths of backtick runs that have no second one further on.
    let mut single_ticks: Vec<usize> = Vec::new();
    // Where the next "](" is, looked for once and not again for each "[".
    let mut label_end = 0;
    let mut plain = String::new();
    let mut before: Option<char> = None;
    let mut at = 0;
    while let Some(c) = source[at..].chars().next() {
        let rest = &source[at..];
        let from = at;
        at += c.len_utf8();
        match c {
            '\\' => match rest[1..].chars().next() {
                Some(next) if next.is_ascii_punctuation() => {
                    plain.push(next);
                    at += 1;
                }
                None if arriving => {}
                _ => plain.push(c),
            },
            '`' => {
                let run = rest.len() - rest.trim_start_matches('`').len();
                let inner = &rest[run..];
                let end = if single_ticks.contains(&run) {
                    None
                } else {
                    closing_ticks(inner, run)
                };
                at = from + run;
                match end {
                    Some(end) => {
                        flush(&mut plain, &mut out);
                        out.push(Token::Code(code_text(&inner[..end])));
                        at += end + run;
                    }
                    None if arriving => {
                        flush(&mut plain, &mut out);
                        out.push(Token::Code(code_text(inner.trim_end_matches('`'))));
                        at = source.len();
                    }
                    None => {
                        single_ticks.push(run);
                        plain.push_str(&rest[..run]);
                    }
                }
            }
            '*' | '_' | '~' => {
                let run = rest.len() - rest.trim_start_matches(c).len();
                at = from + run;
                flush(&mut plain, &mut out);
                let after = source[at..].chars().next();
                signs(&mut out, &mut open, c, run, before, after, arriving);
            }
            '!' if links && rest[1..].starts_with('[') => {}
            '[' if links => {
                if label_end < at {
                    label_end = source[at..].find("](").map_or(usize::MAX, |i| at + i);
                }
                let found = (label_end - from < 2 * MAX_LINK)
                    .then(|| link(rest))
                    .flatten();
                match found {
                    Some((label, url, len)) => {
                        flush(&mut plain, &mut out);
                        out.push(Token::Link(
                            build(tokens(label, false, false)),
                            url.to_owned(),
                        ));
                        at = from + len;
                    }
                    None if arriving && let Some(label) = begun_link(rest) => {
                        plain.push_str(label);
                        at = source.len();
                    }
                    None => plain.push(c),
                }
            }
            '<' if rest.len() >= 4 && rest.as_bytes()[..3].eq_ignore_ascii_case(b"<br") => {
                match rest[3..]
                    .find('>')
                    .filter(|&end| rest[3..3 + end].trim_matches([' ', '/']).is_empty())
                {
                    Some(end) => {
                        plain.push('\n');
                        at = from + 4 + end;
                    }
                    None => plain.push(c),
                }
            }
            'h' if links && rest.starts_with("https://") && !before.is_some_and(is_word) => {
                let url = bare_url(rest);
                flush(&mut plain, &mut out);
                let label = vec![Token::Text(url.to_owned())];
                out.push(Token::Link(build(label), url.to_owned()));
                at = from + url.len();
            }
            _ => plain.push(c),
        }
        before = source[..at].chars().next_back();
    }
    flush(&mut plain, &mut out);
    out
}

fn flush(plain: &mut String, out: &mut Vec<Token>) {
    if !plain.is_empty() {
        out.push(Token::Text(std::mem::take(plain)));
    }
}

/// Where the run of exactly `run` backticks begins that closes the code.
fn closing_ticks(text: &str, run: usize) -> Option<usize> {
    let mut at = 0;
    loop {
        at += text[at..].find('`')?;
        let ticks = text[at..].len() - text[at..].trim_start_matches('`').len();
        if ticks == run {
            return Some(at);
        }
        at += ticks;
    }
}

/// "`` `x` ``" has spaces only to keep the signs apart.
fn code_text(text: &str) -> String {
    let text = text.replace('\n', " ");
    match text.strip_prefix(' ').and_then(|t| t.strip_suffix(' ')) {
        Some(inner) if !inner.trim().is_empty() => inner.to_owned(),
        _ => text,
    }
}

fn is_word(c: char) -> bool {
    !c.is_whitespace() && !c.is_ascii_punctuation()
}

/// Reads a run of one sign, which may close styles and open others.
fn signs(
    out: &mut Vec<Token>,
    open: &mut [Option<usize>; 5],
    sign: char,
    run: usize,
    before: Option<char>,
    after: Option<char>,
    arriving: bool,
) {
    let (double, single): (&'static str, &'static str) = match sign {
        '*' => ("**", "*"),
        '_' => ("__", "_"),
        _ => ("~~", "~"),
    };
    let own = usize::from(sign == '_');
    let struck = sign == '~';
    let ends =
        before.is_some_and(|c| !c.is_whitespace()) && (sign != '_' || !after.is_some_and(is_word));
    let starts = after.is_some_and(|c| !c.is_whitespace())
        && match sign {
            '_' => !before.is_some_and(is_word),
            // A1*B1 is a product.
            '*' if run == 1 => !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == ')'),
            _ => true,
        };
    let mut left = run;
    let kinds = if struck {
        [(STRIKE, double), (STRIKE, double)]
    } else {
        [(BOLD + own, double), (ITALIC + own, single)]
    };
    if ends {
        for (kind, written) in kinds {
            if left >= written.len()
                && let Some(first) = open[kind].take()
            {
                if let Token::Sign { paired, .. } = &mut out[first] {
                    *paired = true;
                }
                out.push(Token::Sign {
                    kind,
                    written,
                    paired: true,
                });
                left -= written.len();
            }
        }
    }
    if starts && left <= 3 {
        for (kind, written) in kinds {
            if left >= written.len() && !(struck && left != 2) {
                open[kind] = Some(out.len());
                out.push(Token::Sign {
                    kind,
                    written,
                    paired: false,
                });
                left -= written.len();
            }
        }
    }
    let cut = arriving && after.is_none();
    if left > 0 && !cut {
        out.push(Token::Text(single.repeat(left)));
    }
}

/// `[text](address)` at the start of `text`: both, and the length of all.
fn link(text: &str) -> Option<(&str, &str, usize)> {
    let near = near(text);
    let label = near[1..].find("](").map(|i| &near[1..1 + i])?;
    if label.contains('\n') {
        return None;
    }
    let from = label.len() + 3;
    let mut depth = 0;
    for (i, c) in near[from..].char_indices() {
        match c {
            '\n' => return None,
            // Also what keeps a row of "[x](" from being read to its end
            // for each of them.
            '(' if depth == MAX_BRACKETS => return None,
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            ')' => {
                // Without a title: [text](address "title").
                let inner = near[from..from + i].trim();
                let url = inner.split(char::is_whitespace).next().unwrap_or("");
                return Some((label, url, from + i + 1));
            }
            _ => {}
        }
    }
    None
}

/// The text of a link whose address has not come to its end.
fn begun_link(text: &str) -> Option<&str> {
    if text.len() > MAX_LINK || text.contains('\n') {
        return None;
    }
    let label = &text[1..];
    match label.find(']') {
        None => Some(label),
        Some(end) => {
            let rest = &label[end + 1..];
            (rest.is_empty() || (rest.starts_with('(') && !rest.contains(')')))
                .then_some(&label[..end])
        }
    }
}

/// The start of `text`, as far as links are looked for.
fn near(text: &str) -> &str {
    let mut end = text.len().min(2 * MAX_LINK);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The address at the start of `text`, without the sign that ends the
/// sentence.
fn bare_url(text: &str) -> &str {
    let end = text
        .find(|c: char| c.is_whitespace() || "<>\"`|\\".contains(c))
        .unwrap_or(text.len());
    let mut url = &text[..end];
    loop {
        let short = url.trim_end_matches([
            '.', ',', ';', ':', '!', '?', '\'', '*', '_', '~', ']', '\u{0964}',
        ]);
        let short = match short.strip_suffix(')') {
            Some(rest) if short.matches('(').count() < short.matches(')').count() => rest,
            _ => short,
        };
        if short.len() == url.len() {
            return url;
        }
        url = short;
    }
}

// ---------------------------------------------------------------------------
// Drawing

/// Draws a message. `id` tells its links from another message's.
pub fn draw(blocks: &[Block], id: usize) -> Div {
    let mut parts = Parts { id, next: 0 };
    let mut column = div().flex().flex_col().gap_2().min_w_0();
    for (i, block) in blocks.iter().enumerate() {
        let tight = matches!(
            (i.checked_sub(1).map(|i| &blocks[i]), block),
            (Some(Block::Item { .. }), Block::Item { .. })
        );
        let drawn = parts.block(block);
        column = column.child(if tight { drawn.mt(px(-4.)) } else { drawn });
    }
    column
}

/// Columns that can be read beside each other in the panel.
const MOST_COLUMNS: usize = 4;

struct Parts {
    id: usize,
    next: usize,
}

impl Parts {
    fn id(&mut self, name: &'static str) -> ElementId {
        self.next += 1;
        ElementId::NamedInteger(name.into(), ((self.id as u64) << 32) | self.next as u64)
    }

    fn block(&mut self, block: &Block) -> Div {
        match block {
            Block::Paragraph(text) => self.text(text),
            Block::Heading(level, text) => self
                .text(text)
                .pt_1()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(match level {
                    1 => 17.,
                    2 => 15.,
                    _ => 13.,
                })),
            Block::Item {
                depth,
                marker,
                text,
            } => div()
                .flex()
                .items_start()
                .gap_1()
                .pl(px(14. * *depth as f32))
                .child(
                    div()
                        .flex_none()
                        .min_w(px(16.))
                        .text_color(rgb(theme::MUTED))
                        .child(marker.clone()),
                )
                .child(self.text(text).flex_1()),
            Block::Quote(text) => self
                .text(text)
                .pl_2()
                .border_l_2()
                .border_color(rgb(theme::BORDER))
                .text_color(rgb(theme::MUTED)),
            Block::Code(code) => div().child(
                div()
                    .id(self.id("code"))
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .bg(rgb(theme::SURFACE))
                    // A long formula goes on in the next line.
                    .font_family(CODE_FONT)
                    .text_size(px(12.))
                    .child(code.clone()),
            ),
            Block::Table(aligns, rows) => self.table(aligns, rows),
            Block::Rule => div().h(px(1.)).w_full().bg(rgb(theme::BORDER)),
        }
    }

    /// A table with too many columns for the panel, one entry below the
    /// other: its first cell, and each other one after its heading.
    fn stacked(&mut self, rows: &[Vec<Rich>]) -> Div {
        let Some((heads, rows)) = rows.split_first() else {
            return div();
        };
        let entries: Vec<Div> = rows
            .iter()
            .map(|row| {
                let mut cells = row.iter().zip(heads);
                let name = cells
                    .next()
                    .map(|(cell, _)| self.text(cell).font_weight(FontWeight::SEMIBOLD));
                let others: Vec<Div> = cells
                    .map(|(cell, head)| {
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                self.text(head)
                                    .w(relative(0.4))
                                    .flex_none()
                                    .text_color(rgb(theme::MUTED)),
                            )
                            .child(self.text(cell).flex_1())
                    })
                    .collect();
                div().flex().flex_col().children(name).children(others)
            })
            .collect();
        let entries = entries.into_iter().enumerate().map(|(i, entry)| {
            entry
                .px_2()
                .py_1()
                .when(i > 0, |d| d.border_t_1().border_color(rgb(theme::BORDER)))
        });
        div()
            .flex()
            .flex_col()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .text_size(px(12.))
            .children(entries)
    }

    fn table(&mut self, aligns: &[Align], rows: &[Vec<Rich>]) -> Div {
        if aligns.len() > MOST_COLUMNS && rows.len() > 1 {
            return self.stacked(rows);
        }
        let rows = rows.iter().enumerate().map(|(i, row)| {
            let cells = row
                .iter()
                .zip(aligns)
                .enumerate()
                .map(|(c, (cell, align))| {
                    self.text(cell)
                        .flex_1()
                        .px_2()
                        .py_1()
                        .when(c > 0, |d| d.border_l_1().border_color(rgb(theme::BORDER)))
                        .map(|d| match align {
                            Align::Left => d,
                            Align::Center => d.text_center(),
                            Align::Right => d.text_right(),
                        })
                });
            div()
                .flex()
                .when(i == 0, |d| {
                    d.font_weight(FontWeight::SEMIBOLD).bg(rgb(theme::HOVER))
                })
                .when(i > 0, |d| d.border_t_1().border_color(rgb(theme::BORDER)))
                .children(cells.collect::<Vec<_>>())
        });
        let rows: Vec<Div> = rows.collect();
        div().child(
            div()
                .id(self.id("table"))
                .overflow_x_scroll()
                .rounded_md()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .text_size(px(12.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w(px(60. * aligns.len() as f32))
                        .children(rows),
                ),
        )
    }

    fn text(&mut self, rich: &Rich) -> Div {
        let mut at = 0;
        let mut highlights = Vec::new();
        let mut code = Vec::new();
        for &(len, style) in &rich.spans {
            let range = at..at + len;
            at += len;
            if style.code {
                code.push((range.clone(), SharedString::from(CODE_FONT)));
            }
            if style != Style::default() {
                highlights.push((range, highlight(style)));
            }
        }
        let text = StyledText::new(rich.text.clone())
            .with_highlights(highlights)
            .with_font_family_overrides(code);
        let box_ = div().min_w_0();
        if rich.links.is_empty() {
            return box_.child(text);
        }
        let ranges = rich.links.iter().map(|(range, _)| range.clone()).collect();
        let urls: Vec<SharedString> = rich.links.iter().map(|(_, url)| url.clone()).collect();
        box_.child(
            InteractiveText::new(self.id("text"), text).on_click(ranges, move |i, _, cx| {
                crate::outside::open_url(&urls[i], cx)
            }),
        )
    }
}

fn highlight(style: Style) -> HighlightStyle {
    HighlightStyle {
        color: style.link.then(|| rgb(theme::FOCUS).into()),
        font_weight: style.bold.then_some(FontWeight::BOLD),
        font_style: style.italic.then_some(FontStyle::Italic),
        background_color: style.code.then(|| rgb(theme::HOVER).into()),
        underline: style.link.then(|| UnderlineStyle {
            thickness: px(1.),
            ..UnderlineStyle::default()
        }),
        strikethrough: style.strike.then(|| StrikethroughStyle {
            thickness: px(1.),
            ..StrikethroughStyle::default()
        }),
        ..HighlightStyle::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text with each style's signs, written one way.
    fn show(rich: &Rich) -> String {
        let mut out = String::new();
        let mut at = 0;
        for &(len, s) in &rich.spans {
            let piece = &rich.text[at..at + len];
            let signs = [
                (s.bold, "B"),
                (s.italic, "I"),
                (s.strike, "S"),
                (s.code, "C"),
                (s.link, "L"),
            ];
            let on: String = signs.iter().filter(|x| x.0).map(|x| x.1).collect();
            if on.is_empty() {
                out.push_str(piece);
            } else {
                out.push_str(&format!("{on}<{piece}>"));
            }
            at += len;
        }
        out
    }

    fn line(text: &str) -> String {
        show(&inline(text, false))
    }

    #[test]
    fn styles_inside_a_line() {
        for (source, shown) in [
            ("plain", "plain"),
            ("a **bold** word", "a B<bold> word"),
            ("an *italic* and _another_", "an I<italic> and I<another>"),
            ("***both***", "BI<both>"),
            (
                "**bold with *italic* in it**",
                "B<bold with >BI<italic>B< in it>",
            ),
            ("~~old~~ new", "S<old> new"),
            ("`=SUM(A1:A3)` adds", "C<=SUM(A1:A3)> adds"),
            ("`` a`b ``", "C<a`b>"),
            ("**`code`**", "BC<code>"),
            ("**नमस्ते** संसार, *राम्रो*।", "B<नमस्ते> संसार, I<राम्रो>।"),
            ("**जम्मा:**१२", "B<जम्मा:>१२"),
            // Signs that mean nothing stay.
            ("2 * 3 * 4", "2 * 3 * 4"),
            ("=A1*B1*C1", "=A1*B1*C1"),
            ("(1+2)*3*(4)", "(1+2)*3*(4)"),
            ("snake_case_name", "snake_case_name"),
            ("**never closed", "**never closed"),
            ("a `tick", "a `tick"),
            ("\\*not italic\\*", "*not italic*"),
            ("~about~ 5", "~about~ 5"),
            ("one<br>two", "one\ntwo"),
            ("a < b", "a < b"),
        ] {
            assert_eq!(line(source), shown, "{source}");
        }
    }

    fn links(text: &str) -> Vec<(String, String)> {
        let rich = inline(text, false);
        let one = |(r, url): &(Range<usize>, SharedString)| {
            (rich.text[r.clone()].to_owned(), url.to_string())
        };
        rich.links.iter().map(one).collect()
    }

    #[test]
    fn links_show_where_they_go_and_open_only_https() {
        let page = "https://openrouter.ai/docs";
        assert_eq!(
            links(&format!("See [the docs]({page}).")),
            [("the docs".into(), page.into())]
        );
        assert_eq!(
            line(&format!("See [the docs]({page}).")),
            "See L<the docs> (openrouter.ai)."
        );
        assert_eq!(
            links(&format!("See {page}, please.")),
            [(page.into(), page.into())]
        );
        assert_eq!(links(&format!("({page})")), [(page.into(), page.into())]);
        let wiki = "https://en.wikipedia.org/wiki/Nepal_(country)";
        assert_eq!(
            links(&format!("[Nepal]({wiki})")),
            [("Nepal".into(), wiki.into())]
        );
        assert_eq!(
            line(&format!("![Map]({page} \"A map\")")),
            "L<Map> (openrouter.ai)"
        );
        assert_eq!(
            line(&format!("[**bold**]({page})")),
            "BL<bold> (openrouter.ai)"
        );
        // A name that lies about the address.
        assert_eq!(
            line("[https://bank.com](https://evil.example/x)"),
            "L<https://bank.com> (evil.example)"
        );
        for bad in [
            "http://plain.example",
            "file:///C:/Windows/notepad.exe",
            "javascript:alert(1)",
            "https://bank.com@evil.example/",
            "https://",
            "ms-word:ofe|u|https://x",
        ] {
            let text = format!("[Open]({bad})");
            assert_eq!(links(&text), [], "{bad}");
            assert!(line(&text).starts_with("Open"), "{}", line(&text));
        }
    }

    fn blocks(text: &str) -> Vec<String> {
        named(&parse(text, false))
    }

    fn named(blocks: &[Block]) -> Vec<String> {
        let row = |r: &Vec<Rich>| r.iter().map(show).collect::<Vec<_>>().join("|");
        blocks
            .iter()
            .map(|b| match b {
                Block::Paragraph(t) => show(t),
                Block::Heading(n, t) => format!("h{n} {}", show(t)),
                Block::Item {
                    depth,
                    marker,
                    text,
                } => format!("{depth} {marker} {}", show(text)),
                Block::Quote(t) => format!("> {}", show(t)),
                Block::Code(t) => format!("code {t}"),
                Block::Table(a, rows) => {
                    format!(
                        "{a:?} {}",
                        rows.iter().map(row).collect::<Vec<_>>().join(" / ")
                    )
                }
                Block::Rule => "---".into(),
            })
            .collect()
    }

    const ANSWER: &str = "\
## बजेट सारांश

I read **Sheet1**. Two things:

1. Rent is `B2`,
   and it grew.
2. Food fell
   - by 5%
   - [ ] check it

| Item | Amount |
|:-----|-------:|
| Rent | **900** |
| खाना \\| Food | 120 |

```excel
=SUM(B2:B3)
  * not a list
```
> A note
> in two lines
---
Done.";

    #[test]
    fn blocks_of_an_answer() {
        assert_eq!(
            blocks(ANSWER),
            [
                "h2 बजेट सारांश",
                "I read B<Sheet1>. Two things:",
                "0 1. Rent is C<B2>,\nand it grew.",
                "0 2. Food fell",
                "1 • by 5%",
                "1 ☐ check it",
                "[Left, Right] Item|Amount / Rent|B<900> / खाना | Food|120",
                "code =SUM(B2:B3)\n  * not a list",
                "> A note\nin two lines",
                "---",
                "Done.",
            ]
        );
        assert_eq!(blocks("a | b"), ["a | b"]);
        assert_eq!(
            blocks("#hashtag\n1.5 is a number"),
            ["#hashtag\n1.5 is a number"]
        );
        assert_eq!(blocks("```\nopen"), ["code open"]);
        assert_eq!(blocks(""), Vec::<String>::new());
    }

    #[test]
    fn a_sign_cut_in_the_middle_is_not_shown() {
        for (piece, shown) in [
            ("a **bo", "a B<bo>"),
            ("a *", "a "),
            ("a **bold*", "a B<bold>"),
            ("a **bold**", "a B<bold>"),
            ("run `=SUM(", "run C<=SUM(>"),
            ("run `=SUM(A1)`", "run C<=SUM(A1)>"),
            ("see [the do", "see the do"),
            ("see [the docs](https://openr", "see the docs"),
            ("Text\n##", "Text"),
            ("Text\n- ", "Text"),
            ("Text\n1.", "Text"),
        ] {
            assert_eq!(named(&parse(piece, true)), [shown], "{piece}");
        }
        assert_eq!(named(&parse("```\nx = 1\n``", true)), ["code x = 1"]);
        // No piece of the answer shows a sign that the whole does not have.
        for (end, _) in ANSWER.char_indices() {
            let got = named(&parse(&ANSWER[..end], true)).join("\n");
            for sign in ["**", "##", "```", "](", "|--", "|:"] {
                assert!(!got.contains(sign), "{sign} in {got}");
            }
        }
    }

    #[test]
    fn odd_text_never_panics_and_styles_cover_it() {
        let parts = [
            "*",
            "**",
            "***",
            "_",
            "__",
            "~~",
            "`",
            "``",
            "```",
            "[",
            "](",
            "]",
            "(",
            ")",
            "!",
            "https://",
            "|",
            "|-|-|",
            "\n",
            "\n\n",
            " ",
            "  ",
            "#",
            "# ",
            "- ",
            "1. ",
            ">",
            "\\",
            "<br>",
            "<br",
            "a",
            "क्षि",
            "ि",
            "👩‍🌾",
            "é",
            "\u{a0}",
            "\r\n",
            "\t",
            "x@y",
        ];
        // xorshift, always the same.
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as usize
        };
        for _ in 0..20_000 {
            let n = next() % 14;
            let text: String = (0..n).map(|_| parts[next() % parts.len()]).collect();
            for arriving in [false, true] {
                for block in parse(&text, arriving) {
                    let rich = match block {
                        Block::Paragraph(t) | Block::Heading(_, t) | Block::Quote(t) => vec![t],
                        Block::Item { text, .. } => vec![text],
                        Block::Table(aligns, rows) => {
                            assert!(rows.iter().all(|r| r.len() == aligns.len()));
                            rows.into_iter().flatten().collect()
                        }
                        Block::Code(_) | Block::Rule => continue,
                    };
                    for r in rich {
                        show(&r);
                        assert_eq!(r.spans.iter().map(|s| s.0).sum::<usize>(), r.text.len());
                        for (range, url) in &r.links {
                            assert!(!r.text[range.clone()].is_empty() && is_safe(url));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn long_answers_of_signs_are_read_in_time() {
        for sign in [
            "[", "`", "*a", "**a ", "_a", "https://", "|", "\\", "`` ` ", "> ", "[x](", "~~",
        ] {
            let text = sign.repeat(200_000 / sign.len());
            let began = std::time::Instant::now();
            parse(&text, false);
            parse(&text, true);
            assert!(
                began.elapsed().as_secs() < 8,
                "{sign} took {:?}",
                began.elapsed()
            );
        }
    }
}
