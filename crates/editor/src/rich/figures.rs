//! Pictures that come after a paragraph as a figure of their own: in the
//! middle, no wider than the column, with a numbered caption that also names
//! the author.

use std::sync::Arc;

use ed_model::doc::{
    Align, Block, BlockId, CharFormat, Fragment, Image, Inline, Media, NumFormat, ParaFormat,
    Paragraph, RichText,
};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::DocEditor;
use super::edit::Plan;
use super::objects_edit::units;
use crate::picture::{picture_size, picture_type};

/// Pictures that come one after the other are one step to undo.
const COMING: u64 = 0x_F1_6E;
/// Highest a figure gets, as a share of the column's width.
const HIGHEST: f32 = 0.9;

/// Where a figure is, to be exchanged or taken out later.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Figure {
    picture: Option<BlockId>,
    caption: Option<BlockId>,
}

impl<S: Shaper> DocEditor<S> {
    /// Puts a picture after a paragraph, instead of `before`, which came
    /// there earlier. `caption` stands below it behind its number.
    pub fn put_figure(
        &mut self,
        after: BlockId,
        before: &Figure,
        bytes: Vec<u8>,
        alt: &str,
        caption: &str,
    ) -> Option<Figure> {
        let (kind, ending) = picture_type(&bytes)?;
        let (w, h) = picture_size(&bytes)?;
        let room = self.core.sheet(0).column;
        let (w, h) = (w.max(1) as f32, h.max(1) as f32);
        // Small ones grow to a good size, but not to a blur.
        let scale = (room / w).min(room * HIGHEST / h).min(2.0);
        self.remove_figure(before);

        let doc = &mut self.core.doc;
        let parent = doc.parent(after)?;
        let key = doc.new_media_key(ending, 0);
        let image = Image {
            media: key.clone(),
            width: units(w * scale).max(1),
            height: units(h * scale).max(1),
            description: alt.to_owned(),
            ..Image::default()
        };
        let mut text = RichText::default();
        text.push_object(Inline::Image(image), CharFormat::default());
        let id = doc.new_block_id();
        let paragraph = Paragraph {
            text,
            format: ParaFormat {
                align: Some(Align::Center),
                keep_next: Some(true),
                ..ParaFormat::default()
            },
        };
        let ops = vec![
            DocOp::SetMedia {
                key,
                media: Some(Media {
                    content_type: kind.into(),
                    bytes: Arc::from(bytes),
                }),
            },
            DocOp::InsertBlocks {
                parent,
                after: Some(after),
                blocks: Fragment {
                    top: vec![id],
                    blocks: vec![(id, Block::Paragraph(paragraph))],
                },
            },
        ];
        let sel = self.core.sel;
        let plan = Plan::new(ops, sel);
        self.run("Insert pictures", Some(COMING), plan).ok()?;
        let mut figure = Figure {
            picture: Some(id),
            caption: None,
        };

        // The label and its number are in the script of the caption.
        let nepali = caption.contains(|c| ('\u{900}'..='\u{97F}').contains(&c));
        let (label, format) = match nepali {
            true => ("चित्र", NumFormat::Devanagari),
            false => ("Figure", NumFormat::Decimal),
        };
        let words = match caption.trim() {
            "" => String::new(),
            words => format!(": {words}"),
        };
        let made = self
            .core
            .doc
            .insert_caption(id, true, label, &format, &words);
        if let Ok((below, ops)) = made {
            let plan = Plan::new(ops, sel);
            if self.run("Insert pictures", Some(COMING), plan).is_ok() {
                figure.caption = Some(below);
            }
        }
        self.number_figures();
        Some(figure)
    }

    /// Takes out what came.
    pub fn remove_figure(&mut self, figure: &Figure) {
        let gone = [figure.caption, figure.picture].into_iter().flatten();
        let there = gone.filter(|b| self.core.doc.block(*b).is_some());
        let ops: Vec<DocOp> = there
            .map(|first| DocOp::DeleteBlocks { first, count: 1 })
            .collect();
        if !ops.is_empty() {
            let plan = Plan::new(ops, self.core.sel);
            let _ = self.run("Insert pictures", Some(COMING), plan);
            self.number_figures();
        }
    }

    fn number_figures(&mut self) {
        let then = self.core.doc.update_fields(&|_| None);
        let plan = Plan {
            then,
            ..Plan::new(Vec::new(), self.core.sel)
        };
        let _ = self.run("Insert pictures", Some(COMING), plan);
    }

    /// Paragraphs at the end, such as a list of the pictures' authors.
    pub fn add_at_end(&mut self, heading: &str, lines: &[String]) -> bool {
        let doc = &mut self.core.doc;
        let last = doc.body().last().copied();
        let heading_style = doc
            .styles
            .keys()
            .find(|id| id.eq_ignore_ascii_case("heading1"));
        let heading_style = heading_style.cloned();
        let mut blocks = Vec::new();
        for (i, line) in std::iter::once(heading)
            .chain(lines.iter().map(String::as_str))
            .enumerate()
        {
            let style = heading_style.clone().filter(|_| i == 0);
            blocks.push((
                doc.new_block_id(),
                Block::Paragraph(Paragraph {
                    text: RichText::plain(line, CharFormat::default()),
                    format: ParaFormat {
                        style,
                        ..ParaFormat::default()
                    },
                }),
            ));
        }
        let parent = ed_model::doc::Container::Body;
        let op = DocOp::InsertBlocks {
            parent,
            after: last,
            blocks: Fragment {
                top: blocks.iter().map(|b| b.0).collect(),
                blocks,
            },
        };
        let plan = Plan::new(vec![op], self.core.sel);
        self.run("Insert pictures", Some(COMING), plan).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::super::header_tests::{doc, editor};
    use super::*;
    use ed_model::doc::{OBJECT, Pos};

    /// One grey dot as a PNG file.
    const DOT: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0,
        0, 1, 0, 0, 0, 1, 8, 0, 0, 0, 0, 0x3A, 0x7E, 0x9B, 0x55, 0, 0, 0, 10, b'I', b'D', b'A',
        b'T', 0x78, 0x9C, 0x63, 0x68, 0, 0, 0, 0x82, 0, 0x81, 0x77, 0xCD, 0x72, 0xB6, 0, 0, 0, 0,
        b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82,
    ];

    #[test]
    fn a_figure_stands_after_its_paragraph_with_a_number() {
        let mut e = editor(doc(2));
        // After the empty one a new document has.
        let (one, two) = (e.doc().body()[1], e.doc().body()[2]);
        for (block, text) in [(one, "One"), (two, "Two")] {
            let end = e.doc().paragraph(block).unwrap().text.text.len();
            e.select_range(Pos::new(block, 0), Pos::new(block, end));
            e.insert_text(text, "Typing");
        }
        e.end_merge();
        let before = e.doc().clone();
        let lines = |e: &DocEditor<ed_text::FakeShaper>| -> Vec<String> {
            let text = |b: &BlockId| Some(e.doc().paragraph(*b)?.text.text.clone());
            let all = e.doc().body().iter().skip(1).filter_map(text);
            all.map(|t| t.replace(OBJECT, "#")).collect()
        };
        let none = Figure::default();
        let second = e.put_figure(two, &none, DOT.to_vec(), "Tea", "A cup, CC BY 4.0");
        let first = e
            .put_figure(one, &none, DOT.to_vec(), "Hill", "A hill")
            .unwrap();
        assert!(second.is_some());
        // Both count, in the order of the text.
        let now = lines(&e);
        assert_eq!(now.len(), 6, "{now:?}");
        assert_eq!(
            (now[0].as_str(), now[1].as_str(), now[3].as_str()),
            ("One", "#", "Two")
        );
        assert!(
            now[2].starts_with("Figure") && now[2].ends_with(": A hill"),
            "{now:?}"
        );
        assert!(now[5].ends_with(": A cup, CC BY 4.0"), "{now:?}");
        // Another picture takes the place of the first.
        let other = e
            .put_figure(one, &first, DOT.to_vec(), "Lake", "ताल")
            .unwrap();
        let now = lines(&e);
        assert_eq!(now.len(), 6);
        assert!(now[2].starts_with("चित्र"), "{now:?}");
        e.remove_figure(&other);
        assert_eq!(lines(&e).len(), 4);
        assert!(
            e.put_figure(one, &none, b"no picture".to_vec(), "", "")
                .is_none()
        );
        e.undo();
        assert_eq!(e.doc().body().len(), before.body().len());
    }
}
