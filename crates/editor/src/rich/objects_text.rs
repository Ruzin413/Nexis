//! The font buttons while objects are selected: as in Word they are for the
//! text inside of them, and do nothing to a picture or a chart.

use std::sync::Arc;

use ed_model::doc::{BlockId, CharFormat, CharProp, Container, Inline, ParaProp, Pos};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::format::CharState;
use super::{DocEditor, Plan};

impl<S: Shaper> DocEditor<S> {
    /// The paragraphs inside the selected objects, none for pictures;
    /// `None` when no object is selected.
    pub(crate) fn chosen_text(&self) -> Option<Vec<BlockId>> {
        self.core.chosen_object()?;
        let mut out = Vec::new();
        for at in self.chosen_objects() {
            if let Some(Inline::Shape(s)) = self.core.object(at) {
                for id in s.boxes() {
                    out.extend(self.core.doc.paragraphs_of(Container::Box(id)));
                }
            }
        }
        Some(out)
    }

    /// Formats whole paragraphs and what is typed at their ends.
    pub(crate) fn format_inside(
        &mut self,
        label: &str,
        paras: &[BlockId],
        letters: &[CharProp],
        paragraph: &[ParaProp],
    ) {
        let mut ops = Vec::new();
        for &block in paras {
            let Some(p) = self.core.doc.paragraph(block) else {
                continue;
            };
            let mut mark = p.format.mark.as_deref().cloned().unwrap_or_default();
            letters.iter().for_each(|l| mark.apply(l));
            let mark = (mark != CharFormat::default()).then(|| Arc::new(mark));
            let mut props = paragraph.to_vec();
            props.push(ParaProp::Mark(mark));
            ops.push(DocOp::FormatParagraph { block, props });
            if !p.text.is_empty() {
                ops.push(DocOp::FormatText {
                    at: Pos::new(block, 0),
                    len: p.text.len(),
                    props: letters.to_vec(),
                });
            }
        }
        if ops.is_empty() {
            return;
        }
        let ops = self.core.track_formats(ops);
        let others = self.chosen_objects();
        self.history.end_merge();
        // The objects stay selected.
        let done = self.run(label, None, Plan::new(ops, self.core.sel)).is_ok();
        self.history.end_merge();
        if done {
            self.choose(&others);
        }
    }

    /// The state of the font buttons for the text of these paragraphs.
    pub(crate) fn state_inside(&self, paras: &[BlockId]) -> CharState {
        let doc = &self.core.doc;
        let mut formats = Vec::new();
        // The buttons are drawn anew all the time.
        for p in paras.iter().take(2000).filter_map(|b| doc.paragraph(*b)) {
            let spans = p.text.spans.iter().map(|s| &s.format);
            formats.extend(spans.map(|f| doc.resolve_char(&p.format, f)));
            if p.text.is_empty() {
                let mark = p.format.mark.as_deref().cloned().unwrap_or_default();
                formats.push(doc.resolve_char(&p.format, &mark));
            }
        }
        match formats.is_empty() {
            true => CharState::default(),
            false => self.core.state_of(&formats),
        }
    }
}

#[cfg(test)]
mod tests {
    use ed_model::doc::{
        Block, Doc, Highlight, Image, Media, ParaFormat, Paragraph, RichText, Shape,
    };
    use ed_text::FakeShaper;

    use super::*;

    /// A text with a text box of two paragraphs, one of them empty, and a
    /// picture.
    fn editor() -> (DocEditor<FakeShaper>, Vec<BlockId>, BlockId) {
        let mut doc = Doc::new();
        let id = doc.new_box_id();
        let mut text = RichText::plain("Text", CharFormat::default());
        text.push_object(
            Inline::Shape(Shape {
                form: "rect".into(),
                width: 3_600_000,
                height: 1_800_000,
                text: Some(id),
                ..Shape::default()
            }),
            CharFormat::default(),
        );
        let media = Media {
            content_type: "image/png".into(),
            bytes: vec![0; 8].into(),
        };
        doc.media.insert("photo.png".into(), media);
        let picture = Image {
            media: "photo.png".into(),
            width: 360_000,
            height: 360_000,
            ..Image::default()
        };
        text.push_object(Inline::Image(picture), CharFormat::default());
        let p = Paragraph {
            text,
            ..Paragraph::default()
        };
        let body = doc.append(Container::Body, Block::Paragraph(p)).unwrap();
        let inside = ["नेपाल one", ""].map(|t| {
            let p = Paragraph::new(t, ParaFormat::default());
            doc.append(Container::Box(id), Block::Paragraph(p)).unwrap()
        });
        let mut e = DocEditor::new(FakeShaper, doc);
        e.set_viewport(1200.0);
        (e, inside.to_vec(), body)
    }

    fn select(e: &mut DocEditor<FakeShaper>, block: BlockId, at: usize) {
        let end = at + ed_model::doc::OBJECT.len_utf8();
        e.select_range(Pos::new(block, at), Pos::new(block, end));
        assert!(e.selected_object().is_some());
    }

    #[test]
    fn the_font_buttons_format_the_text_of_a_selected_box() {
        let (mut e, inside, body) = editor();
        select(&mut e, body, 4);
        let before = e.doc().clone();
        assert!(!e.char_state().bold);
        e.toggle_bold();
        e.set_size(20.0);
        e.set_highlight(Some(Highlight::Yellow));
        let now = e.char_state();
        assert!(now.bold && now.size == Some(20.0));
        assert_eq!(now.highlight, Some(0xFF_FF00));
        let spans = &e.doc().paragraph(inside[0]).unwrap().text.spans;
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].format.size, Some(40));
        // What is typed into the empty paragraph looks so too.
        let mark = &e.doc().paragraph(inside[1]).unwrap().format.mark;
        assert_eq!(mark.as_ref().unwrap().bold, Some(true));
        // The object's own place in the text stays plain.
        assert_eq!(e.doc().paragraph(body), before.paragraph(body));
        assert!(e.selected_object().is_some());
        e.toggle_bold();
        assert!(!e.char_state().bold);
        for _ in 0..4 {
            assert!(e.undo());
        }
        assert!(!e.undo());
        assert_eq!(e.doc().paragraph(inside[0]), before.paragraph(inside[0]));
        assert_eq!(e.doc().paragraph(inside[1]), before.paragraph(inside[1]));
    }

    #[test]
    fn a_picture_has_no_letters_to_format() {
        let (mut e, _, body) = editor();
        select(&mut e, body, 4 + ed_model::doc::OBJECT.len_utf8());
        e.toggle_bold();
        e.set_size(20.0);
        e.set_color(Some(0xFF_0000));
        e.clear_format();
        assert!(!e.can_undo());
    }

    #[test]
    fn clearing_takes_the_formats_inside_only() {
        let (mut e, inside, body) = editor();
        select(&mut e, body, 4);
        e.set_font("Arial");
        e.clear_format();
        let p = e.doc().paragraph(inside[0]).unwrap();
        assert_eq!(p.text.spans[0].format, CharFormat::default());
        assert_eq!(e.doc().paragraph(inside[1]).unwrap().format.mark, None);
        assert!(e.undo());
        let p = e.doc().paragraph(inside[0]).unwrap();
        assert!(p.text.spans[0].format.font.is_some());
    }
}
