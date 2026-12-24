//! The user's settings in the app's data store, and what they do to a new
//! document. The page that shows them is [`ed_ui::settings`].

use std::path::PathBuf;

use ed_ai_client::serde_json::{Value, json};
use ed_model::doc::Doc;
use ed_store::Store;
use ed_ui::settings::{COPY_TIMES, LENGTHS, NEW_SIZES, Preferences};
use ed_ui::theme::Look;

/// All of them are one entry in the store.
const KEY: &str = "app.preferences";

const LOOKS: [(Look, &str); 3] = [
    (Look::Light, "light"),
    (Look::Dark, "dark"),
    (Look::System, "system"),
];

/// The longest name of a font that Windows knows is 31 characters.
const LONGEST_FONT: usize = 100;

/// Anything missing, odd or from another version is as it is by default.
pub fn load(store: &Store) -> Preferences {
    let saved = store.get_setting(KEY).ok().flatten().unwrap_or(Value::Null);
    let usual = Preferences::default();
    let flag = |name: &str, usual: bool| saved[name].as_bool().unwrap_or(usual);
    let look = saved["look"].as_str().unwrap_or_default();
    let font = saved["font"].as_str().unwrap_or_default();
    Preferences {
        open_last: flag("open_last", usual.open_last),
        look: LOOKS
            .iter()
            .find(|(_, name)| *name == look)
            .map_or(usual.look, |(look, _)| *look),
        dark_pages: flag("dark_pages", usual.dark_pages),
        font: match font.trim() {
            // The usual one of earlier versions, which knew no other.
            "" | "Carlito" => usual.font,
            f if f.len() > LONGEST_FONT || f.contains(char::is_control) => usual.font,
            f => f.to_owned().into(),
        },
        size: saved["size"]
            .as_f64()
            .map(|s| s as f32)
            .filter(|s| NEW_SIZES.contains(s))
            .unwrap_or(usual.size),
        unit: LENGTHS
            .iter()
            .find(|(unit, _)| saved["unit"].as_str() == Some(unit.word()))
            .map_or(usual.unit, |(unit, _)| *unit),
        copies: flag("copies", usual.copies),
        copy_secs: saved["copy_secs"]
            .as_u64()
            .and_then(|s| u32::try_from(s).ok())
            .filter(|s| COPY_TIMES.iter().any(|(secs, _)| secs == s))
            .unwrap_or(usual.copy_secs),
        folder: saved["folder"]
            .as_str()
            .map(PathBuf::from)
            .filter(|f| f.is_absolute()),
        templates: saved["templates"]
            .as_str()
            .map(PathBuf::from)
            .filter(|f| f.is_absolute()),
        look_for_updates: saved["look_for_updates"].as_bool(),
    }
}

pub fn save(store: &mut Store, p: &Preferences) -> Result<(), String> {
    let look = LOOKS.iter().find(|(look, _)| *look == p.look);
    let value = json!({
        "open_last": p.open_last,
        "look": look.map(|(_, name)| *name),
        "dark_pages": p.dark_pages,
        "font": p.font.as_ref(),
        "size": p.size,
        "unit": p.unit.word(),
        "copies": p.copies,
        "copy_secs": p.copy_secs,
        "folder": p.folder.as_ref().map(|f| f.to_string_lossy()),
        "templates": p.templates.as_ref().map(|f| f.to_string_lossy()),
        "look_for_updates": p.look_for_updates,
    });
    store.set_setting(KEY, &value).map_err(|e| {
        format!("The settings could not be saved, so they last until Nexis closes: {e}")
    })
}

/// A new Word document in the font and size chosen. The font is the
/// theme's, which text and headings refer to. Devanagari text keeps its
/// own font, as the chosen one may not have it.
pub fn blank_word(p: &Preferences) -> Doc {
    let mut doc = ed_docx::blank();
    if !crate::view::design_default::dress(&mut doc) {
        put_letters(&mut doc, p);
    }
    doc
}

pub(crate) fn put_letters(doc: &mut Doc, p: &Preferences) {
    // Headings of Calibri are set in its light sister, as in Word.
    doc.theme.major.latin = match p.font.as_ref() {
        "Calibri" => "Calibri Light".to_owned(),
        font => font.to_owned(),
    };
    doc.theme.minor.latin = p.font.to_string();
    let chars = &mut doc.defaults.chars;
    // In half points.
    let size = Some((p.size * 2.0).round() as u32);
    chars.size = size;
    chars.size_cs = size;
}

/// Whether nothing was put in this new document, whatever its font.
pub fn is_blank(doc: &Doc) -> bool {
    doc.body().len() == 1 && {
        let mut blank = ed_docx::blank();
        blank.defaults = doc.defaults.clone();
        blank.theme = doc.theme.clone();
        blank.styles = doc.styles.clone();
        blank.numbering = doc.numbering.clone();
        blank == *doc
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_saved_is_read_back() {
        let mut store = Store::in_memory().unwrap();
        assert_eq!(load(&store), Preferences::default());
        let chosen = Preferences {
            open_last: true,
            look: Look::System,
            dark_pages: true,
            font: "Times New Roman".into(),
            size: 10.5,
            unit: ed_ui::units::Unit::Inch,
            copies: false,
            copy_secs: 300,
            folder: Some(PathBuf::from("C:\\काम\\Letters")),
            templates: Some(PathBuf::from("C:\\काम\\Templates")),
            look_for_updates: Some(false),
        };
        save(&mut store, &chosen).unwrap();
        assert_eq!(load(&store), chosen);
    }

    #[test]
    fn odd_values_fall_back_one_by_one() {
        let mut store = Store::in_memory().unwrap();
        for odd in [json!(null), json!([1]), json!("x")] {
            store.set_setting(KEY, &odd).unwrap();
            assert_eq!(load(&store), Preferences::default());
        }
        let odd = json!({"look": "pink", "size": 9000, "font": 7, "copy_secs": -1,
            "folder": "not\\absolute", "open_last": true});
        store.set_setting(KEY, &odd).unwrap();
        let read = load(&store);
        assert!(read.open_last);
        assert_eq!(
            read,
            Preferences {
                open_last: true,
                ..Preferences::default()
            }
        );
    }

    #[test]
    fn only_a_document_without_content_is_blank() {
        use ed_model::doc::Pos;
        use ed_model::doc_ops::DocOp;
        use ed_model::history::Document;
        let mut doc = blank_word(&Preferences {
            font: "Arial".into(),
            size: 14.0,
            ..Preferences::default()
        });
        assert!(is_blank(&doc));
        let start = Pos::new(doc.body()[0], 0);
        doc.apply(&DocOp::insert_text(start, "नमस्ते", Default::default()))
            .unwrap();
        assert!(!is_blank(&doc));
    }

    #[test]
    fn a_new_document_is_as_chosen_and_stays_so_in_its_file() {
        // By default nothing about new documents changes.
        assert_eq!(blank_word(&Preferences::default()), ed_docx::blank());
        let doc = blank_word(&Preferences {
            font: "Arial".into(),
            size: 10.5,
            ..Preferences::default()
        });
        let shown = |doc: &Doc| {
            let c = &doc.defaults.chars;
            let fonts = [&doc.theme.major, &doc.theme.minor];
            let fonts = fonts.map(|f| (f.latin.clone(), f.cs.clone()));
            (c.size, c.size_cs, c.font.clone(), fonts)
        };
        use ed_model::doc::{FontRef, ThemeFont};
        let arial = || ("Arial".to_owned(), "Nirmala UI".to_owned());
        let themed = Some(FontRef::Theme(ThemeFont::MinorHAnsi));
        assert_eq!(
            shown(&doc),
            (Some(21), Some(21), themed, [arial(), arial()])
        );
        use crate::files::word_file::{WordFile, read_docx};
        let bytes = WordFile::new().snapshot(&doc).encode().unwrap();
        let (read, _) = read_docx(&bytes).unwrap();
        assert_eq!(shown(&read), shown(&doc));
    }
}
