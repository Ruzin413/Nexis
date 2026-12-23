//! The fonts of the PC for all of Nexis: one store for every page, PDF and
//! print, and the way from its fonts to those of GPUI.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use ed_text::{
    Catalogue, FontBytes, FontError, FontHint, FontId, FontOrigin, FontStore, InstalledFamily,
    TextShaper,
};
use gpui::{App, FontStyle, FontWeight, TextSystem, px};

use crate::startup;

/// The width of a font that is neither narrow nor wide, in its `OS/2` table.
const NORMAL_WIDTH: u16 = 5;

/// What was found at the last start, in the folder of the app's data.
const KEPT: &str = "fonts.txt";

/// Shapes with the fonts of the PC. A glyph's font has the same number in all
/// of these. In tests nobody reads those of the PC, so that only the ones that
/// come with the program count and the results are the same everywhere.
pub fn shaper() -> Result<TextShaper, FontError> {
    TextShaper::shared()
}

/// Reads which fonts are installed on a thread of its own: from the list
/// that was kept, or anew the first time. A kept one is compared with the
/// folders once the window is there.
pub fn read_installed(data: Option<PathBuf>) {
    let Ok(store) = FontStore::shared() else {
        return;
    };
    let coming = store.expect_installed();
    std::thread::spawn(move || {
        let kept = data.map(|dir| dir.join(KEPT));
        let known = kept.as_deref().and_then(|path| {
            let text = std::fs::read_to_string(path).ok()?;
            Catalogue::from_text(&text).filter(|c| !c.families().is_empty())
        });
        let folders = Catalogue::system_folders();
        let Some(known) = known else {
            let found = Catalogue::scan(&folders, &Catalogue::default());
            startup::step("fonts of the PC read");
            keep(kept.as_deref(), &found);
            coming.ready(found);
            return;
        };
        startup::step("list of fonts read");
        coming.ready(known.clone());
        std::thread::sleep(Duration::from_secs(3));
        let found = Catalogue::scan(&folders, &known);
        if found != known {
            keep(kept.as_deref(), &found);
            store.set_installed(found);
        }
    });
}

/// Without the list the next start reads the fonts again, nothing worse.
fn keep(path: Option<&Path>, fonts: &Catalogue) {
    let Some(path) = path else { return };
    let new = path.with_extension("new");
    let _ = path.parent().map(std::fs::create_dir_all);
    if std::fs::write(&new, fonts.to_text()).is_ok() {
        let _ = std::fs::rename(&new, path);
    }
}

/// Makes the fonts that a document brings along ready for it, and notes what
/// it says about the others.
pub fn of_document(file: &ed_docx::DocxFile) {
    if cfg!(test) {
        return;
    }
    let Ok(store) = FontStore::shared() else {
        return;
    };
    for font in file.fonts() {
        for face in &font.embedded {
            if let Some(data) = file.embedded_font(face) {
                store.add_embedded(data, &font.name, face.bold, face.italic);
            }
        }
        let hint = FontHint {
            other_names: font.other_names,
            serif: font.kind == "roman",
            symbol: font.symbol,
        };
        store.describe(&font.name, hint);
    }
}

/// The same for a presentation, which only brings fonts along.
pub fn of_presentation(file: &ed_pptx::PptxFile) {
    if cfg!(test) {
        return;
    }
    let Ok(store) = FontStore::shared() else {
        return;
    };
    for font in file.embedded_fonts() {
        store.add_embedded(font.data, &font.family, font.bold, font.italic);
    }
}

/// GPUI's number for one of our fonts, `None` when it has to be painted from
/// its outlines: slanted or thickened letters are not a font of their own.
pub fn atlas_font(font: FontId, text: &TextSystem) -> Option<gpui::FontId> {
    let store = FontStore::shared().ok()?;
    let origin = store.origin(font)?;
    if origin.slant != 0.0 || origin.thicker != 0.0 {
        return None;
    }
    // Windows does not get to read the fonts of a document, which may come
    // from anybody.
    if !origin.installed && !matches!(origin.bytes, FontBytes::Static(_)) {
        return None;
    }
    if origin.installed {
        // Windows has it, under the name of the family with all weights.
        let family = origin.larger_family.as_ref().unwrap_or(&origin.family);
        let id = resolve(family, &origin, text);
        if is_same(&store, font, id, text) {
            return Some(id);
        }
    } else if let FontBytes::Static(data) = origin.bytes {
        text.add_fonts(vec![Cow::Borrowed(data)]).ok()?;
        let id = resolve(&origin.family, &origin, text);
        return is_same(&store, font, id, text).then_some(id);
    }
    // Arial Narrow, which GPUI cannot ask for, or one of a collection.
    let name = format!("nexis font {}", font.0);
    let data = store.renamed(font, &name)?;
    text.add_fonts(vec![Cow::Owned(data)]).ok()?;
    let id = resolve(&name, &origin, text);
    is_same(&store, font, id, text).then_some(id)
}

fn resolve(family: &str, origin: &FontOrigin, text: &TextSystem) -> gpui::FontId {
    text.resolve_font(&gpui::Font {
        weight: FontWeight(origin.weight.into()),
        style: if origin.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
        ..gpui::font(family.to_owned())
    })
}

/// Whether both draw the same letters. GPUI answers with another font when
/// it does not have the one asked for.
fn is_same(store: &FontStore, font: FontId, id: gpui::FontId, text: &TextSystem) -> bool {
    let units = text.units_per_em(id);
    if store.units_per_em(font) != Some(units) {
        return false;
    }
    let em = px(units as f32);
    let near = |a: f32, b: f32| (a - b).abs() < 1.5;
    [
        "mकกア한中\u{F041}",
        "gखبあ가文\u{F06D}",
        "Rगאの나字\u{F0A8}",
        "8",
    ]
    .into_iter()
    .filter_map(|chars| store.measure(font, chars))
    .all(|(c, advance, [left, _, width, height])| {
        let (Ok(moves), Ok(b)) = (text.advance(id, em, c), text.typographic_bounds(id, em, c))
        else {
            return false;
        };
        near(moves.width.as_f32(), advance)
            && near(b.origin.x.as_f32(), left)
            && near(b.size.width.as_f32(), width)
            && near(b.size.height.as_f32(), height)
    })
}

/// What the font box asks about the fonts of the PC.
pub struct ForPeople;

impl ed_ui::fonts::Source for ForPeople {
    fn names(&self) -> Vec<String> {
        let Some(fonts) = catalogue() else {
            return Vec::new();
        };
        let all = fonts.families().iter().map(|f| f.name.clone());
        // The bundled ones are for documents, except where nothing else has
        // the letters.
        let always = ed_text::ALWAYS.into_iter().chain(["Noto Sans Devanagari"]);
        all.chain(always.map(str::to_owned)).collect()
    }

    fn twins(&self) -> Vec<(String, String)> {
        let twin = |name: &str| Some((name.to_owned(), self.stand_in(name)?));
        ed_text::ALWAYS.into_iter().filter_map(twin).collect()
    }

    fn look(&self, name: &str, cx: &App) -> gpui::Font {
        look(name, cx.text_system()).unwrap_or_else(|| gpui::font(name.to_owned()))
    }

    fn is_signs(&self, name: &str) -> bool {
        let fonts = catalogue();
        let family = fonts.as_ref().and_then(|fonts| fonts.find(name));
        family.is_some_and(|f| f.faces.iter().all(|f| f.symbol))
            || name.ends_with("Assets")
            || name.ends_with("Icons")
    }

    fn stand_in(&self, name: &str) -> Option<String> {
        let store = FontStore::shared().ok()?;
        let found = store.match_font(name);
        match found.substituted {
            true => store.family_name(found.family),
            false => None,
        }
    }
}

fn catalogue() -> Option<std::sync::Arc<Catalogue>> {
    FontStore::shared().ok()?.installed()
}

/// How GPUI finds an installed family, or the one with the same widths that
/// stands in for it. `None` for any other.
pub fn look(name: &str, text: &TextSystem) -> Option<gpui::Font> {
    let fonts = catalogue()?;
    if let Some(family) = fonts.find(name) {
        return look_installed(family, text);
    }
    let store = FontStore::shared().ok()?;
    let found = store.match_font(name);
    if !found.metric_compatible {
        return None;
    }
    let family = store.family_name(found.family)?;
    match fonts.find(&family) {
        Some(family) => look_installed(family, text),
        None => look_own(&family, text),
    }
}

/// A family that comes with the program, which GPUI is told of once.
fn look_own(family: &str, text: &TextSystem) -> Option<gpui::Font> {
    static TOLD: Mutex<Vec<&str>> = Mutex::new(Vec::new());
    let family = ed_text::own_faces(family).next()?.family;
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    if !told.contains(&family) {
        let faces = ed_text::own_faces(family).map(|f| Cow::Borrowed(f.data));
        text.add_fonts(faces.collect()).ok()?;
        told.push(family);
    }
    Some(gpui::font(family))
}

fn look_installed(family: &InstalledFamily, text: &TextSystem) -> Option<gpui::Font> {
    let face = family
        .faces
        .iter()
        .min_by_key(|f| (f.italic, f.bold, f.weight.abs_diff(400)))?;
    let known = family.larger_family.as_ref().unwrap_or(&family.name);
    let font = gpui::Font {
        weight: FontWeight(face.weight.into()),
        ..gpui::font(known.clone())
    };
    if face.width == NORMAL_WIDTH {
        return Some(font);
    }
    // GPUI cannot ask for a narrow font.
    let store = FontStore::shared().ok()?;
    let id = store.face(store.match_font(&family.name).family, false, false)?;
    let id = atlas_font(id, text)?;
    text.get_font_for_id(id)
}
