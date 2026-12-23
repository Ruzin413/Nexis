//! Files in the document and lines for signatures: pictures in the line that
//! stand for something else.

use std::sync::Arc;

use ed_model::doc::{Embedded, Image, Inline, Media, SignatureLine, Stands};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::DocEditor;
use super::objects_edit::units;

/// A PNG picture and how large it is shown, in pixels at 100 %.
pub struct Drawn {
    pub png: Vec<u8>,
    pub size: (f32, f32),
}

impl Drawn {
    fn media(self) -> Media {
        Media {
            content_type: "image/png".into(),
            bytes: Arc::from(self.png),
        }
    }
}

fn set(key: &str, media: Media) -> DocOp {
    DocOp::SetMedia {
        key: key.into(),
        media: Some(media),
    }
}

impl<S: Shaper> DocEditor<S> {
    /// Puts a file into the document at the caret, shown as an icon. `file`
    /// is as the document keeps it.
    pub fn insert_file(&mut self, icon: Drawn, name: &str, program: &str, file: Media) -> bool {
        let doc = &self.core.doc;
        let (picture, key) = (doc.new_media_key("png", 0), doc.new_media_key("bin", 1));
        let image = Image {
            media: picture.clone(),
            width: units(icon.size.0),
            height: units(icon.size.1),
            description: name.into(),
            stands: Some(Box::new(Stands::File(Embedded {
                file: key.clone(),
                program: program.into(),
                icon: true,
            }))),
            ..Image::default()
        };
        let ops = vec![set(&picture, icon.media()), set(&key, file)];
        self.insert_objects("Insert object", vec![Inline::Image(image)], ops) == 1
    }

    pub fn insert_signature(&mut self, drawn: Drawn, line: SignatureLine) -> bool {
        let key = self.core.doc.new_media_key("png", 0);
        let image = Image {
            media: key.clone(),
            width: units(drawn.size.0),
            height: units(drawn.size.1),
            description: "Signature line".into(),
            stands: Some(Box::new(Stands::Signature(line))),
            ..Image::default()
        };
        let ops = vec![set(&key, drawn.media())];
        self.insert_objects("Insert signature line", vec![Inline::Image(image)], ops) == 1
    }

    /// What the selected picture stands for, with what it is called.
    pub fn selected_stands(&self) -> Option<(&Stands, &str)> {
        match self.selected_object()? {
            Inline::Image(i) => Some((i.stands.as_deref()?, &i.description)),
            _ => None,
        }
    }

    /// Other words for the selected signature line.
    pub fn change_signature(&mut self, drawn: Drawn, line: SignatureLine) -> bool {
        let Some(at) = self.core.chosen_object() else {
            return false;
        };
        let Some(Inline::Image(old)) = self.core.doc.object_at(at).cloned() else {
            return false;
        };
        if !matches!(old.stands.as_deref(), Some(Stands::Signature(l)) if *l != line) {
            return false;
        }
        let key = self.core.doc.new_media_key("png", 0);
        let mut ops = vec![set(&key, drawn.media())];
        let new = Image {
            media: key,
            stands: Some(Box::new(Stands::Signature(line))),
            ..old
        };
        match self.core.doc.replace_object(at, Inline::Image(new)) {
            Ok(more) => ops.extend(more),
            Err(_) => return false,
        }
        self.change("Change signature line", ops, at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rich::{ObjectSort, Side};
    use ed_model::doc::Wrap;
    use ed_text::TextShaper;

    fn drawn() -> Drawn {
        Drawn {
            png: vec![1, 2, 3],
            size: (96.0, 48.0),
        }
    }

    fn editor() -> DocEditor<TextShaper> {
        DocEditor::new(TextShaper::bundled().unwrap(), ed_docx::blank())
    }

    #[test]
    fn a_file_goes_in_and_stays_in_the_line() {
        let mut e = editor();
        let file = Media {
            content_type: "x".into(),
            bytes: Arc::from(&b"PK"[..]),
        };
        assert!(e.insert_file(drawn(), "कागज.xlsx", "Excel.Sheet.12", file.clone()));
        assert_eq!(e.object_sort(), Some(ObjectSort::Special));
        assert!(!e.turn_object(90));
        assert!(!e.flip_object(true));
        e.set_wrap(Some(Wrap::Square));
        e.position_object(Side::Center, Side::Top);
        assert_eq!(e.selected_object().unwrap().placement(), None);
        let Some((Stands::File(f), name)) = e.selected_stands() else {
            panic!("no file");
        };
        assert_eq!((name, f.program.as_str()), ("कागज.xlsx", "Excel.Sheet.12"));
        assert_eq!(e.doc().media.get(&f.file), Some(&file));
        // It can be saved, and one undo takes all of it away.
        ed_docx::save_new(e.doc()).unwrap();
        while e.undo() {}
        assert!(e.doc().media.is_empty());
    }

    #[test]
    fn a_signature_line_gets_another_name() {
        let mut e = editor();
        let line = |signer: &str| SignatureLine {
            signer: signer.into(),
            ..SignatureLine::default()
        };
        assert!(e.insert_signature(drawn(), line("Asha")));
        assert!(!e.change_signature(drawn(), line("Asha")));
        assert!(e.change_signature(drawn(), line("आशा")));
        let stands = |e: &DocEditor<TextShaper>| e.selected_stands().map(|s| s.0.clone());
        assert_eq!(stands(&e), Some(Stands::Signature(line("आशा"))));
        e.undo();
        assert_eq!(stands(&e), Some(Stands::Signature(line("Asha"))));
    }
}
