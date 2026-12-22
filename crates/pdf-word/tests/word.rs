//! Files that Word wrote, compared with the documents they were made from.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ed_model::doc::{Align, Block, BlockId, Container, Doc, EffectiveChar, LineSpacing, Pos};
use ed_pdf_read::{Document, FontFile, FontRequest};
use ed_pdf_word::{Options, convert};

/// Files as `tests/support/samples.ps1` makes them. Without them the tests
/// here have nothing to do; what they find is in the folder `out`.
fn folder() -> Option<PathBuf> {
    std::env::var_os("NX_WORD_SAMPLES").map(PathBuf::from)
}

/// The fonts of Windows, by the names of their files.
fn options() -> Options {
    let find = |request: &FontRequest| {
        let name = match (request.family.as_str(), request.bold) {
            ("Nirmala UI", false) => "Nirmala.ttf",
            ("Nirmala UI", true) => "NirmalaB.ttf",
            ("Mangal", false) => "mangal.ttf",
            ("Mangal", true) => "mangalb.ttf",
            ("Kokila", false) => "kokila.ttf",
            _ => return None,
        };
        let data = std::fs::read(format!("C:/Windows/Fonts/{name}")).ok()?;
        Some(FontFile {
            data: data.into(),
            index: 0,
        })
    };
    Options {
        fonts: Some(Arc::new(find)),
        ..Options::default()
    }
}

fn print(doc: &Doc) -> String {
    let labels = doc.list_labels();
    let mut out = String::new();
    let mut paragraph = |id, indent: &str| {
        let Some(p) = doc.paragraph(id) else { return };
        let f = &p.format;
        out += &format!(
            "{indent}[{}{}{}{}{}{}{}{}{}] {}{:?}\n",
            f.style.as_deref().unwrap_or("-"),
            f.align
                .as_ref()
                .map_or(String::new(), |a| format!(" {a:?}")),
            f.space_before.map_or(String::new(), |v| format!(" b{v}")),
            f.space_after.map_or(String::new(), |v| format!(" a{v}")),
            f.line_spacing.map_or(String::new(), |v| format!(" {v:?}")),
            f.indent_left.map_or(String::new(), |v| format!(" l{v}")),
            f.indent_first.map_or(String::new(), |v| format!(" f{v}")),
            f.indent_right.map_or(String::new(), |v| format!(" r{v}")),
            doc.section_break(id).map_or("", |_| " SECTION"),
            labels.get(&id).map_or(String::new(), |l| format!("<{l}> ")),
            p.text.text
        );
        for (span, at) in p.text.spans.iter().scan(0, |at, span| {
            *at += span.len;
            Some((span, *at - span.len))
        }) {
            if span.format != Default::default() {
                let format = format!("{:?}", span.format);
                let set: Vec<&str> = format
                    .split(", ")
                    .filter(|part| !part.ends_with("None") && !part.ends_with("None }"))
                    .collect();
                out += &format!(
                    "{indent}    {:?}: {}\n",
                    &p.text.text[at..at + span.len],
                    set.join(", ")
                );
            }
        }
    };
    for place in doc.headers() {
        for id in doc.children(Container::Header(place)).unwrap_or(&[]) {
            paragraph(*id, &format!("{:?}{:?} ", place.kind, place.pages));
        }
    }
    for id in doc.body() {
        match doc.block(*id) {
            Some(Block::Table(table)) => {
                for (index, row) in table.rows.iter().enumerate() {
                    for cell in &row.cells {
                        for id in &cell.blocks {
                            let merge = cell.v_merge.map_or("", |_| "|");
                            paragraph(*id, &format!("  r{index} s{}{merge} ", cell.span));
                        }
                    }
                }
            }
            _ => paragraph(*id, ""),
        }
    }
    let page = &doc.page;
    out + &format!(
        "page {}x{} t{} r{} b{} l{} h{} f{} columns {:?}\n",
        page.width,
        page.height,
        page.top,
        page.right,
        page.bottom,
        page.left,
        page.header,
        page.footer,
        page.columns
    )
}

#[test]
fn show() {
    let Some(folder) = folder() else { return };
    let only = std::env::var("NX_WORD_ONLY").unwrap_or_default();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "pdf"))
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(&only)
        })
        .collect();
    files.sort();
    let out = folder.join("out");
    std::fs::create_dir_all(&out).unwrap();
    for path in files {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let document = Arc::new(Document::open(std::fs::read(&path).unwrap()).unwrap());
        let doc = convert(&document, &options(), &|_| true).unwrap();
        std::fs::write(out.join(format!("{name}.txt")), print(&doc)).unwrap();
        let bytes = ed_docx::save_new(&doc).unwrap();
        ed_docx::open(&bytes).unwrap();
        std::fs::write(out.join(format!("{name}.docx")), bytes).unwrap();
    }
}

/// What is right, by the name of what is looked at.
#[derive(Default)]
struct Score(Vec<(&'static str, usize, usize)>);

impl Score {
    fn add(&mut self, name: &'static str, right: usize, all: usize) {
        match self.0.iter_mut().find(|entry| entry.0 == name) {
            Some(entry) => {
                entry.1 += right;
                entry.2 += all;
            }
            None => self.0.push((name, right, all)),
        }
    }

    fn is(&mut self, name: &'static str, is_right: bool) {
        self.add(name, usize::from(is_right), 1);
    }
}

fn plain(text: &str) -> String {
    let text = text
        .replace(['\u{FFFC}', '\u{C}'], "")
        .replace('\u{A0}', " ");
    text.trim().to_string()
}

struct Seen {
    id: BlockId,
    text: String,
    heading: Option<u8>,
    is_title: bool,
    align: Align,
    indents: [i32; 3],
    list: Option<(String, u8)>,
    /// The room above it, in twips.
    gap: Option<i32>,
    lines: LineSpacing,
}

fn seen(doc: &Doc) -> Vec<Seen> {
    let labels = doc.list_labels();
    let mut out: Vec<Seen> = Vec::new();
    // Style, room below and whether paragraphs of one style stand close.
    let mut above: Option<(String, i32, bool)> = None;
    for id in doc.body() {
        let Some(paragraph) = doc.paragraph(*id) else {
            above = None;
            continue;
        };
        let format = doc.resolve_para(&paragraph.format);
        let style = format.style.clone().unwrap_or_default();
        let own = doc.styles.get(&style);
        let origin = own.and_then(|style| style.origin.clone());
        let is_close = origin.is_some_and(|origin| origin.contains("contextualSpacing"));
        let after = format.space_after.unwrap_or(0);
        let before = format.space_before.unwrap_or(0);
        let gap = above.take().map(|above| {
            if above.0 == style && above.2 && is_close {
                0
            } else {
                above.1.max(before)
            }
        });
        above = Some((style.clone(), after, is_close));
        let label = labels.get(id).map(|label| {
            let label = label.replace('\u{F0B7}', "•");
            (label, format.list_level.unwrap_or(0))
        });
        let text = plain(&paragraph.text.text);
        if text.is_empty() {
            continue;
        }
        out.push(Seen {
            id: *id,
            text,
            heading: own.and_then(|style| style.heading()),
            is_title: style == "Title",
            align: format.align.unwrap_or(Align::Left),
            indents: [format.indent_left, format.indent_first, format.indent_right]
                .map(|v| v.unwrap_or(0)),
            list: label,
            gap,
            lines: format.line_spacing.unwrap_or(LineSpacing::Auto(240)),
        });
    }
    out
}

/// The look of each letter of a paragraph.
fn looks(doc: &Doc, id: BlockId) -> Vec<(char, EffectiveChar)> {
    let text = &doc.paragraph(id).unwrap().text.text;
    let letters = text.char_indices().filter(|(_, c)| c.is_alphanumeric());
    letters
        .map(|(offset, c)| (c, doc.char_format(Pos::new(id, offset)).unwrap()))
        .collect()
}

fn compare(original: &Doc, made: &Doc, score: &mut Score, notes: &mut String) {
    let (a, b) = (seen(original), seen(made));
    let mut next = 0;
    for own in &a {
        let found = b[next..].iter().position(|other| other.text == own.text);
        score.is("text", found.is_some());
        let Some(found) = found else {
            *notes += &format!("  not found: {:?}\n", own.text);
            continue;
        };
        let other = &b[next + found];
        next += found + 1;
        let mut is = |name, right: bool, what: String| {
            score.is(name, right);
            if !right {
                let start: String = own.text.chars().take(30).collect();
                *notes += &format!("  {name}: {start:?}: {what}\n");
            }
        };
        let role = |seen: &Seen| (seen.heading, seen.is_title);
        is(
            "headings",
            role(own) == role(other),
            format!("{:?} {:?}", role(own), role(other)),
        );
        is(
            "alignment",
            own.align == other.align,
            format!("{:?} {:?}", own.align, other.align),
        );
        let far = own
            .indents
            .iter()
            .zip(other.indents)
            .any(|(a, b)| (a - b).abs() > 20);
        is(
            "indents",
            !far,
            format!("{:?} {:?}", own.indents, other.indents),
        );
        is(
            "lists",
            own.list == other.list,
            format!("{:?} {:?}", own.list, other.list),
        );
        if let (Some(x), Some(y)) = (own.gap, other.gap) {
            is("spacing", (x - y).abs() <= 20, format!("{x} {y}"));
        }
        let height = |lines| match lines {
            LineSpacing::Auto(v) => v as i32,
            _ => -1,
        };
        let (x, y) = (height(own.lines), height(other.lines));
        is("line spacing", (x - y).abs() <= 3, format!("{x} {y}"));
        let letters = looks(original, own.id)
            .into_iter()
            .zip(looks(made, other.id));
        for ((c, a), (_, b)) in letters {
            let is_complex = ('\u{900}'..'\u{980}').contains(&c);
            let family = |f: &EffectiveChar| {
                let name = if is_complex { &f.font_cs } else { &f.font };
                name.clone()
            };
            let of = |f: &EffectiveChar| match is_complex {
                true => (f.bold_cs, f.italic_cs, f.size_cs),
                false => (f.bold, f.italic, f.size),
            };
            let mut same = |name, is_same: bool, what: &dyn Fn() -> String| {
                score.is(name, is_same);
                if !is_same && !notes.contains(&format!("{name} of {:.20}", own.text)) {
                    *notes += &format!("  {name} of {:.20}… at {c:?}: {}\n", own.text, what());
                }
            };
            same("font", family(&a) == family(&b), &|| {
                format!("{} {}", family(&a), family(&b))
            });
            let (x, y) = (of(&a), of(&b));
            same("bold", x.0 == y.0, &|| format!("{} {}", x.0, y.0));
            same("italic", x.1 == y.1, &|| format!("{} {}", x.1, y.1));
            same("size", x.2 == y.2, &|| format!("{} {}", x.2, y.2));
            let color = |f: &EffectiveChar| f.color.unwrap_or(0);
            same("colour", color(&a) == color(&b), &|| {
                format!("{:06X} {:06X}", color(&a), color(&b))
            });
            let marks =
                |f: &EffectiveChar| (f.underline.clone(), f.strike, f.highlight, f.vertical);
            same("marks", marks(&a) == marks(&b), &|| {
                format!("{:?} {:?}", marks(&a), marks(&b))
            });
            let link = |f: &EffectiveChar| f.link.as_ref().and_then(|link| link.url.clone());
            same("links", link(&a) == link(&b), &|| {
                format!("{:?} {:?}", link(&a), link(&b))
            });
        }
    }
    score.add(
        "paragraphs that are none",
        b.len().abs_diff(a.len()),
        a.len(),
    );

    // Tables by their cells, headers by their text.
    let cells = |doc: &Doc| -> Vec<Vec<(usize, usize, String)>> {
        let tables = doc.body().iter().filter_map(|id| doc.table(*id));
        tables
            .map(|table| {
                let rows = table.rows.iter().enumerate();
                rows.flat_map(|(row, own)| {
                    let mut column = 0;
                    own.cells.iter().map(move |cell| {
                        let texts = cell.blocks.iter().filter_map(|id| doc.paragraph(*id));
                        let texts: Vec<String> = texts.map(|p| plain(&p.text.text)).collect();
                        let at = column;
                        column += cell.span as usize;
                        (row, at, texts.join("\n"))
                    })
                })
                .collect()
            })
            .collect()
    };
    let (a, b) = (cells(original), cells(made));
    for (index, table) in a.iter().enumerate() {
        let other = b.get(index);
        for cell in table {
            let right = other.is_some_and(|other| other.contains(cell));
            score.is("table cells", right);
            if !right {
                *notes += &format!("  table {index}: {cell:?}\n");
            }
        }
    }
    let headers = |doc: &Doc| -> Vec<String> {
        let places = doc.headers().into_iter();
        let blocks = places.flat_map(|place| {
            let ids = doc
                .children(Container::Header(place))
                .unwrap_or(&[])
                .to_vec();
            ids.into_iter().map(move |id| (place.kind, id))
        });
        let texts = blocks.filter_map(|(kind, id)| {
            let text = &doc.paragraph(id)?.text;
            let fields: Vec<_> = text.objects.iter().filter_map(|o| o.page_field()).collect();
            let shown = plain(&text.text).replace("\t\t", "\t");
            (!shown.is_empty()).then(|| format!("{kind:?} {shown} {fields:?}"))
        });
        texts.collect()
    };
    let (a, b) = (headers(original), headers(made));
    if !a.is_empty() || !b.is_empty() {
        score.is("headers", a == b);
        if a != b {
            *notes += &format!("  headers: {a:?} {b:?}\n");
        }
    }
    let page = |doc: &Doc| {
        let p = &doc.page;
        let columns = p.columns.count as i32;
        [p.width, p.height, p.left, p.right, p.top, p.bottom, columns]
    };
    let (x, y) = (page(original), page(made));
    for (a, b) in x.into_iter().zip(y) {
        score.is("page", (a - b).abs() <= 20);
    }
    if x != y {
        *notes += &format!("  page: {x:?} {y:?}\n");
    }
}

/// Compares what is made of each PDF file with the document beside it.
fn scores(folder: &Path, only: &str) -> (Vec<(String, Score)>, String) {
    let mut all = Vec::new();
    let mut notes = String::new();
    let mut names: Vec<PathBuf> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "docx"))
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(only)
        })
        .collect();
    names.sort();
    for path in names {
        let (original, _) = ed_docx::open(&std::fs::read(&path).unwrap()).unwrap();
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        for kind in ["", "-tagged"] {
            let file = folder.join(format!("{name}{kind}.pdf"));
            let Ok(data) = std::fs::read(file) else {
                continue;
            };
            let document = Arc::new(Document::open(data).unwrap());
            let made = convert(&document, &options(), &|_| true).unwrap();
            let mut score = Score::default();
            notes += &format!("{name}{kind}\n");
            compare(&original, &made, &mut score, &mut notes);
            all.push((format!("{name}{kind}"), score));
        }
    }
    (all, notes)
}

#[test]
fn share_that_comes_back() {
    let Some(folder) = folder() else { return };
    let only = std::env::var("NX_WORD_ONLY").unwrap_or_default();
    let (all, notes) = scores(&folder, &only);
    let mut table = String::new();
    let mut total = [Score::default(), Score::default()];
    for (name, score) in &all {
        for (what, right, count) in &score.0 {
            total[usize::from(name.ends_with("-tagged"))].add(what, *right, *count);
        }
    }
    for (name, score) in ["plain", "tagged"].into_iter().zip(&total) {
        for (what, right, count) in &score.0 {
            let share = *right as f64 * 100.0 / (*count).max(1) as f64;
            table += &format!("{name:7} {what:25} {share:6.1} %  {right} of {count}\n");
        }
    }
    let out = folder.join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("notes.txt"), notes).unwrap();
    std::fs::write(out.join("shares.txt"), &table).unwrap();
    println!("{table}");
}
