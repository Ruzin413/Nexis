//! Files the user gives for a chat: a path in their own question, a file
//! dropped on the chat or chosen there. Nothing of a file is read before the
//! user said yes to it, and nothing but the user's own words can name one.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use ed_ai_client::serde_json::{Value, json};
use ed_ai_tools::{GivenFile, MAX_FILE_TEXT};
use ed_editor::rich::{LookOf, StyleUse, look_of, ready_to_copy};
use ed_model::doc::{Doc, Theme};
use ed_model::sheet::Workbook;
use ed_model::slides::Presentation;
use ed_ui::chat::{FileUse, GivenRow};

use super::sheet_like;
use crate::files::disk;
use crate::files::folders;
use crate::files::form;

/// Most files of one chat.
pub const MOST: usize = 3;
/// Most paths looked for in one question.
const MOST_PATHS: usize = 6;
/// Longest path, in characters.
const LONGEST: usize = 400;
/// A file for its look is no book.
const LARGEST: u64 = 200 * 1024 * 1024;
const ENDINGS: [&str; 7] = ["docx", "dotx", "xlsx", "xltx", "pptx", "potx", "pdf"];
/// The first bytes of files of old Office, and of new ones with a password.
const COMPOUND: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

fn ending(path: &Path) -> Option<&'static str> {
    let end = path.extension()?.to_str()?.to_ascii_lowercase();
    ENDINGS.into_iter().find(|e| *e == end)
}

pub fn fits(path: &Path) -> bool {
    ending(path).is_some()
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// What a question names.
#[derive(Clone, Debug, PartialEq)]
pub enum Named {
    File(PathBuf),
    /// There is no such file, or a folder where it is not clear which one is
    /// meant: said in one line.
    Not(String),
}

/// On another computer: asking whether it is there can take long.
fn is_far(path: &Path) -> bool {
    match path.components().next() {
        Some(Component::Prefix(p)) => !matches!(
            p.kind(),
            std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
        ),
        _ => path.to_string_lossy().starts_with("\\\\"),
    }
}

/// `~`, `%USERPROFILE%` and `file:///` in front of a path.
fn whole(text: &str) -> PathBuf {
    let text = text.trim();
    let text = text.strip_prefix("file:///").unwrap_or(text);
    let lower = text.to_ascii_lowercase();
    const HOME: &str = "%userprofile%";
    let rest = if text.starts_with("~\\") || text.starts_with("~/") {
        Some(&text[2..])
    } else if lower.starts_with(HOME) {
        Some(text[HOME.len()..].trim_start_matches(['\\', '/']))
    } else {
        None
    };
    match rest.zip(folders::home()) {
        Some((rest, home)) => home.join(rest),
        None => PathBuf::from(text),
    }
}

/// Whether a path begins at this byte.
fn begins(text: &str, at: usize) -> bool {
    let rest = &text[at..];
    let before = text[..at].chars().next_back();
    if before.is_some_and(char::is_alphanumeric) {
        return false;
    }
    let b = rest.as_bytes();
    let drive =
        b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/');
    let start = |s: &str| {
        rest.get(..s.len())
            .is_some_and(|r| r.eq_ignore_ascii_case(s))
    };
    drive
        || ["\\\\", "~\\", "~/", "%userprofile%", "file:///"]
            .into_iter()
            .any(start)
}

/// The place after the first file ending in `text`.
fn after_ending(text: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    let ends = ENDINGS.iter().flat_map(|e| {
        let e = format!(".{e}");
        let all: Vec<usize> = lower.match_indices(&e).map(|(i, _)| i + e.len()).collect();
        all
    });
    let ends = ends.filter(|i| !text[*i..].starts_with(char::is_alphanumeric));
    ends.min()
}

/// The parts of a question that may be a path, whole ones in quotes first.
fn candidates(text: &str) -> Vec<(String, bool)> {
    const QUOTES: [(char, char); 6] = [
        ('"', '"'),
        ('\u{201c}', '\u{201d}'),
        ('\u{201e}', '\u{201c}'),
        ('\u{ab}', '\u{bb}'),
        ('\u{2018}', '\u{2019}'),
        ('\'', '\''),
    ];
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut rest = text.to_owned();
    for (open, close) in QUOTES {
        let mut from = 0;
        while let Some(a) = rest[from..].find(open).map(|i| from + i) {
            let start = a + open.len_utf8();
            let Some(b) = rest[start..].find(close).map(|i| start + i) else {
                break;
            };
            let inner = rest[start..b].trim().to_owned();
            let is_path = begins(&inner, 0) || after_ending(&inner) == Some(inner.len());
            if is_path && inner.chars().count() <= LONGEST {
                out.push((inner, true));
                // Not to be found again without the quotes.
                let end = b + close.len_utf8();
                rest.replace_range(a..end, &" ".repeat(end - a));
            }
            from = start.max(a + 1);
            while !rest.is_char_boundary(from) {
                from += 1;
            }
        }
    }
    for line in rest.lines() {
        let mut at = 0;
        while at < line.len() {
            if !line.is_char_boundary(at) || !begins(line, at) {
                at += 1;
                continue;
            }
            let part: String = line[at..].chars().take(LONGEST).collect();
            let end = after_ending(&part);
            out.push((part[..end.unwrap_or(part.len())].to_owned(), end.is_some()));
            at += end.unwrap_or(part.len());
        }
        // A name alone, such as Letter.docx.
        let words = line.split_whitespace();
        let words = words.map(|w| w.trim_matches(|c: char| "(),;:.!?".contains(c)));
        let named = words.filter(|w| after_ending(w) == Some(w.len()) && !w.contains(['\\', '/']));
        out.extend(named.map(|w| (w.to_owned(), true)));
    }
    out
}

/// The one file of a folder that can be given.
fn in_folder(folder: &Path) -> Named {
    let all = fs::read_dir(folder).into_iter().flatten().flatten();
    let files = all.map(|f| f.path()).filter(|p| {
        // Office keeps such files beside those that are open.
        fits(p) && !name_of(p).starts_with("~$")
    });
    let files: Vec<PathBuf> = files.take(50).collect();
    let name = name_of(folder);
    match files.as_slice() {
        [one] => Named::File(one.clone()),
        [] => Named::Not(format!(
            "In the folder \u{201c}{name}\u{201d} there is no Word, Excel, PowerPoint or PDF file."
        )),
        _ => Named::Not(format!(
            "The folder \u{201c}{name}\u{201d} has several files. Name the one you mean, or choose it with the paper clip."
        )),
    }
}

/// The files that the user's own question names. `beside` is the folder of
/// the open file, for a name alone.
pub fn named_in(text: &str, beside: Option<&Path>) -> Vec<Named> {
    let mut out: Vec<Named> = Vec::new();
    let mut add = |n: Named| {
        if out.len() < MOST_PATHS && !out.contains(&n) {
            out.push(n);
        }
    };
    for (part, is_whole) in candidates(text) {
        let path = whole(&part);
        if !begins(&part, 0) {
            let there = beside.map(|b| b.join(&path)).filter(|p| p.is_file());
            if let Some(there) = there {
                add(Named::File(there));
            }
            continue;
        }
        if is_far(&path) {
            if fits(&path) {
                add(Named::File(path));
            }
            continue;
        }
        if is_whole {
            add(if path.is_dir() {
                in_folder(&path)
            } else if !path.is_file() {
                Named::Not(format!("\u{201c}{}\u{201d} was not found.", path.display()))
            } else if fits(&path) {
                Named::File(path)
            } else {
                Named::Not(format!(
                    "\u{201c}{}\u{201d} is no Word, Excel, PowerPoint or PDF file.",
                    name_of(&path)
                ))
            });
            continue;
        }
        // A folder: as many of the words behind it as belong to its name.
        let ends = part.char_indices().filter(|c| c.1.is_whitespace());
        let mut ends: Vec<usize> = ends.map(|c| c.0).take(30).collect();
        ends.push(part.len());
        let folder = ends.into_iter().rev().find_map(|end| {
            let part = part[..end].trim_end_matches([' ', '.', ',', ';', '?', '!', ')']);
            let path = whole(part);
            // A drive alone, or the home folder, is not meant.
            (path.components().count() > 2 && path.is_dir()).then_some(path)
        });
        if let Some(folder) = folder {
            add(in_folder(&folder));
        }
    }
    out
}

/// How a file looks that was read, ready to be taken over.
pub enum Look {
    /// Made by [`ready_to_copy`].
    Word(Box<Doc>),
    /// The file with its master and layouts, and its colors and fonts.
    Slides {
        bytes: Vec<u8>,
        theme: Box<Theme>,
    },
    Sheet(Box<Workbook>),
}

impl Look {
    /// Colors and fonts, for a file of another kind.
    pub fn theme(&self) -> Theme {
        let doc = match self {
            Look::Word(doc) => doc,
            Look::Slides { theme, .. } => return Theme::clone(theme),
            Look::Sheet(book) => return Theme::clone(&book.design()),
        };
        // A text often has its colors and fonts in its styles alone.
        let look = look_of(doc);
        let mut theme = look.theme;
        let mut styles = look.styles.iter();
        let is_text = |s: &&StyleUse| s.level.is_none() && s.name != "Title";
        if let Some(text) = styles.clone().find(is_text) {
            theme.minor.latin.clone_from(&text.font);
        }
        if let Some(head) = styles.find(|s| !is_text(s)) {
            theme.major.latin.clone_from(&head.font);
            if let Some(color) = head.color {
                theme.colors[4] = color;
            }
        }
        theme
    }
}

pub struct Read {
    pub name: String,
    pub look: Look,
    /// What the model is told.
    pub told: GivenFile,
}

fn hex(rgb: u32) -> String {
    format!("#{rgb:06X}")
}

fn theme_json(t: &Theme) -> Value {
    let colors: Vec<String> = t.colors[..10].iter().map(|c| hex(*c)).collect();
    json!({"name": t.name, "heading_font": t.major.latin, "text_font": t.minor.latin,
           "colors": colors})
}

fn word_json(look: &LookOf) -> Value {
    let mm = |twips: i32| (f64::from(twips) * 25.4 / 1440.0).round();
    let styles: Vec<Value> = look
        .styles
        .iter()
        .take(40)
        .map(|s| {
            let mut one = json!({"name": s.name, "paragraphs": s.paragraphs,
                                 "font": s.font, "points": s.size});
            for (key, on) in [("bold", s.bold), ("italic", s.italic)] {
                if on {
                    one[key] = json!(true);
                }
            }
            if let Some(color) = s.color {
                one["color"] = json!(hex(color));
            }
            if let Some(level) = s.level {
                one["heading_level"] = json!(level);
            }
            one
        })
        .collect();
    let p = &look.page;
    json!({
        "theme": theme_json(&look.theme),
        "styles_in_use": styles,
        "page_mm": [mm(p.width), mm(p.height)],
        "margins_mm": {"top": mm(p.top), "bottom": mm(p.bottom), "left": mm(p.left), "right": mm(p.right)},
        "columns": p.columns.count,
        "header": look.header, "footer": look.footer, "page_numbers": look.page_numbers,
        "tables": look.tables,
    })
}

fn words_of(doc: &Doc) -> String {
    let mut out = String::new();
    for id in doc.blocks_in_order() {
        if let Some(p) = doc.paragraph(id) {
            out.extend(p.text.text.chars().filter(|c| *c != ed_model::doc::OBJECT));
            out.push('\n');
        }
        // A character has at most four bytes.
        if out.len() > MAX_FILE_TEXT * 4 {
            break;
        }
    }
    out
}

fn slides_json(pres: &Presentation) -> Value {
    let mut used: BTreeMap<&str, usize> = BTreeMap::new();
    for id in pres.slide_ids() {
        let layout = pres.slide(*id).and_then(|s| pres.layouts.get(&s.layout));
        if let Some(l) = layout {
            *used.entry(l.name.as_str()).or_default() += 1;
        }
    }
    let layouts = pres.layouts.values().take(40).map(|l| {
        let slides = used.get(l.name.as_str()).copied().unwrap_or(0);
        json!({"name": l.name, "slides": slides})
    });
    json!({"layouts": layouts.collect::<Vec<_>>(), "slides": pres.slide_ids().len()})
}

fn slide_words(pres: &Presentation) -> String {
    let mut out = String::new();
    for (n, id) in (1..).zip(pres.slide_ids()) {
        let shapes = pres.slide(*id).map(|s| s.shapes.as_slice());
        out.push_str(&format!("Slide {n}\n"));
        for text in shapes.unwrap_or_default().iter().filter_map(|s| s.text()) {
            out.push_str(text.to_plain().trim());
            out.push('\n');
        }
        if out.len() > MAX_FILE_TEXT * 4 {
            break;
        }
    }
    out
}

/// Reads a file the user said yes to. Errors are one line for the user.
pub fn read(path: &Path, with_text: bool) -> Result<Read, String> {
    let name = name_of(path);
    let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size > LARGEST {
        let mb = size / (1024 * 1024);
        return Err(format!("It is too large for this ({mb} MB)."));
    }
    let bytes = disk::read(path).map_err(|e| e.to_string())?;
    if bytes.starts_with(&COMPOUND) {
        return Err(
            "It has a password, or is of an old kind. Save it without, then give it again.".into(),
        );
    }
    let end = ending(path).ok_or("It is no Word, Excel, PowerPoint or PDF file.")?;
    let broken = |_| "The file is damaged and cannot be read.".to_owned();
    let mut slides = None;
    let (kind, look, text) = match end {
        "docx" | "dotx" => {
            let doc = ed_docx::open(&bytes)
                .map_err(|e| e.to_string())
                .map_err(broken)?
                .0;
            let text = with_text.then(|| words_of(&doc));
            (
                "Word document",
                Look::Word(Box::new(ready_to_copy(&doc))),
                text,
            )
        }
        "pdf" => {
            let file = ed_pdf_read::Document::open(bytes);
            let file = file.map_err(|e| match e {
                ed_pdf_read::Error::Encrypted => {
                    "It has a password. Save it without, then give it again.".to_owned()
                }
                _ => "The file is damaged and cannot be read.".to_owned(),
            })?;
            let made = crate::pdf_word::convert(&Arc::new(file), &|_| true);
            let doc = made
                .map_err(|_| "The file is damaged and cannot be read.")?
                .0;
            let text = with_text.then(|| words_of(&doc));
            ("PDF file", Look::Word(Box::new(ready_to_copy(&doc))), text)
        }
        "xlsx" | "xltx" => {
            let book = ed_xlsx::open(&bytes)
                .map_err(|e| e.to_string())
                .map_err(broken)?
                .0;
            let text = with_text.then(|| sheet_like::text(&book, MAX_FILE_TEXT * 4));
            ("Excel workbook", Look::Sheet(Box::new(book)), text)
        }
        _ => {
            let bytes = form::converted(&bytes, false).map_err(broken)?;
            let pres = ed_pptx::open(&bytes)
                .map_err(|e| e.to_string())
                .map_err(broken)?
                .0;
            let first = pres.slide_ids().first().and_then(|id| pres.slide(*id));
            let master = first
                .and_then(|s| pres.layouts.get(&s.layout))
                .map(|l| l.master);
            let master = master.and_then(|id| pres.masters.get(&id));
            let master = master.or(pres.masters.values().next());
            let theme = master.map(|m| Box::new(m.theme.clone()));
            let theme = theme.ok_or("The presentation has no design.")?;
            slides = Some(slides_json(&pres));
            let text = with_text.then(|| slide_words(&pres));
            (
                "PowerPoint presentation",
                Look::Slides { bytes, theme },
                text,
            )
        }
    };
    let told = GivenFile {
        name: name.clone(),
        kind: kind.to_owned(),
        look: match &look {
            Look::Word(doc) => word_json(&look_of(doc)),
            Look::Slides { theme, .. } => {
                let mut told = slides.unwrap_or_default();
                told["theme"] = theme_json(theme);
                told
            }
            Look::Sheet(book) => {
                let mut told = sheet_like::told(book);
                told["theme"] = theme_json(&book.design());
                told
            }
        },
        text,
    };
    Ok(Read { name, look, told })
}

enum State {
    /// The user has not said yes.
    Asked,
    Reading(Receiver<Result<Read, String>>),
    Ready(Arc<Read>),
    Failed(String),
}

struct Given {
    id: u64,
    path: PathBuf,
    with_text: bool,
    state: State,
}

/// The files of one chat.
#[derive(Default)]
pub struct Files {
    all: Vec<Given>,
    next: u64,
    /// The question that waits for an answer or for the reading.
    pub held: Option<String>,
}

fn same(a: &Path, b: &Path) -> bool {
    let text = |p: &Path| p.to_string_lossy().to_lowercase().replace('/', "\\");
    text(a) == text(b)
}

impl Files {
    /// The user gave a file; it is asked about next. Errors are one line.
    pub fn give(&mut self, path: PathBuf) -> Result<(), String> {
        if !fits(&path) {
            return Err(format!(
                "\u{201c}{}\u{201d} cannot be given: only Word, Excel, PowerPoint and PDF files can.",
                name_of(&path)
            ));
        }
        if self.has(&path) {
            return Ok(());
        }
        if self.all.len() >= MOST {
            return Err(format!(
                "A chat can have {MOST} files. Take one out with \u{d7} first."
            ));
        }
        self.next += 1;
        self.all.push(Given {
            id: self.next,
            path,
            with_text: false,
            state: State::Asked,
        });
        Ok(())
    }

    pub fn has(&self, path: &Path) -> bool {
        self.all.iter().any(|g| same(&g.path, path))
    }

    /// The user answered for a file: it is read now, off the screen's thread.
    pub fn answer(&mut self, id: u64, answer: Option<FileUse>) {
        let Some(how) = answer else {
            return self.take_out(id);
        };
        let Some(g) = self.all.iter_mut().find(|g| g.id == id) else {
            return;
        };
        g.with_text = how == FileUse::LookAndText;
        let (tx, rx) = channel();
        let (path, with_text) = (g.path.clone(), g.with_text);
        thread::spawn(move || {
            let _ = tx.send(read(&path, with_text));
        });
        g.state = State::Reading(rx);
    }

    pub fn name(&self, id: u64) -> Option<String> {
        let g = self.all.iter().find(|g| g.id == id);
        g.map(|g| name_of(&g.path))
    }

    pub fn take_out(&mut self, id: u64) {
        self.all.retain(|g| g.id != id);
    }

    /// Looks whether one was read. Returns whether something changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        for g in &mut self.all {
            let State::Reading(rx) = &g.state else {
                continue;
            };
            g.state = match rx.try_recv() {
                Ok(Ok(read)) => State::Ready(Arc::new(read)),
                Ok(Err(why)) => State::Failed(why),
                Err(TryRecvError::Empty) => continue,
                // Whatever is in a file must not end the program.
                Err(TryRecvError::Disconnected) => {
                    State::Failed("The file is damaged and cannot be read.".into())
                }
            };
            changed = true;
        }
        changed
    }

    pub fn is_reading(&self) -> bool {
        self.all
            .iter()
            .any(|g| matches!(g.state, State::Reading(_)))
    }

    /// Whether a question has to wait.
    pub fn waits(&self) -> bool {
        let open = |g: &Given| matches!(g.state, State::Asked | State::Reading(_));
        self.all.iter().any(open)
    }

    pub fn ready(&self) -> Vec<Arc<Read>> {
        let ready = self.all.iter().filter_map(|g| match &g.state {
            State::Ready(read) => Some(Arc::clone(read)),
            _ => None,
        });
        ready.collect()
    }

    /// What the chat shows of them.
    pub fn rows(&self) -> Vec<GivenRow> {
        let row = |g: &Given| {
            let (note, failed) = match &g.state {
                State::Asked => (String::new(), false),
                State::Reading(_) => ("reading\u{2026}".into(), false),
                State::Ready(_) if g.with_text => ("look and text".into(), false),
                State::Ready(_) => ("look only".into(), false),
                State::Failed(why) => (why.clone(), true),
            };
            GivenRow {
                id: g.id,
                name: name_of(&g.path).into(),
                folder: g
                    .path
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default()
                    .into(),
                note: note.into(),
                failed,
                asks: matches!(g.state, State::Asked),
            }
        };
        self.all.iter().map(row).collect()
    }
}

#[cfg(test)]
#[path = "given_tests.rs"]
mod tests;
