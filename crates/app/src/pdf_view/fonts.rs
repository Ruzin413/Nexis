//! Fonts in place of those a PDF file does not carry: the installed font of
//! that name, else one that looks like it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use ed_pdf_read::{FontFile, FontRequest};
use ed_text::{Catalogue, FontStore, own_faces};

/// A font file larger than this is not loaded; the largest that come with
/// Windows have about 35 MB.
const MAX_FONT: u64 = 64 << 20;
/// Bytes of font files kept for later pages and files.
const MAX_KEPT: usize = 48 << 20;

/// One font of an installed file.
#[derive(Clone, Debug, PartialEq)]
struct Face {
    path: PathBuf,
    index: u32,
    bold: bool,
    italic: bool,
    /// 400 is regular, 900 black.
    weight: usize,
    /// 5 is normal, less is narrower.
    width: usize,
}

type Faces = HashMap<String, Vec<Face>>;

/// Names of fonts without spaces, marks and case, as PDF files write them
/// both ways.
fn plain(name: &str) -> String {
    let name = name.chars().filter(|c| c.is_alphanumeric());
    name.flat_map(char::to_lowercase).collect()
}

/// Installed fonts by family, full and PostScript name, put in order once.
fn installed() -> &'static Faces {
    static FACES: OnceLock<Faces> = OnceLock::new();
    FACES.get_or_init(|| {
        let known = FontStore::shared().ok().and_then(|store| store.installed());
        // Tests read them here, as nobody else has.
        let known = known.unwrap_or_else(|| {
            let folders = Catalogue::system_folders();
            Arc::new(Catalogue::scan(&folders, &Catalogue::default()))
        });
        faces_of(&known)
    })
}

fn faces_of(known: &Catalogue) -> Faces {
    let mut faces = Faces::new();
    for family in known.families() {
        for f in &family.faces {
            let Some(path) = known.path(f) else { continue };
            let face = Face {
                path: path.to_owned(),
                index: f.index,
                bold: f.bold,
                italic: f.italic,
                weight: f.weight.into(),
                width: f.width.into(),
            };
            let of_family = std::iter::once(&family.name).chain(&family.other_names);
            let larger = family.larger_family.iter();
            let own = [&f.full_name, &f.postscript_name];
            let mut names: Vec<String> = of_family
                .chain(larger)
                .chain(own)
                .map(|name| plain(name))
                .collect();
            names.sort();
            names.dedup();
            for name in names {
                faces.entry(name).or_default().push(face.clone());
            }
        }
    }
    // The same choice each time.
    for faces in faces.values_mut() {
        faces.sort_by(|a, b| (&a.path, a.index).cmp(&(&b.path, b.index)));
    }
    faces
}

/// The face nearest to the style asked for.
fn nearest(faces: &[Face], request: &FontRequest) -> Option<Face> {
    let weight = if request.bold { 700 } else { 400 };
    let off = |face: &&Face| {
        let style =
            2 * u8::from(face.bold != request.bold) + u8::from(face.italic != request.italic);
        // Arial Narrow and Arial Black call themselves Arial too.
        (face.width.abs_diff(5), style, face.weight.abs_diff(weight))
    };
    faces.iter().min_by_key(off).cloned()
}

/// Other names for a font that may be installed, the nearest first.
fn relatives(name: &str) -> &'static [&'static str] {
    // The Liberation fonts are what Linux has for those of Windows.
    const RELATIVES: [(&str, &[&str]); 15] = [
        ("helvetica", &["arial", "liberationsans"]),
        ("arial", &["liberationsans"]),
        ("times", &["timesnewroman", "liberationserif"]),
        ("courier", &["couriernew", "liberationmono"]),
        ("palatino", &["palatinolinotype", "bookantiqua"]),
        ("garamond", &["garamond", "ebgaramond"]),
        ("mangal", &["nirmalaui", "kokila"]),
        ("devanagari", &["nirmalaui", "mangal"]),
        ("nirmala", &["nirmalaui", "mangal"]),
        ("kalimati", &["nirmalaui", "mangal"]),
        ("kokila", &["nirmalaui"]),
        ("aparajita", &["nirmalaui"]),
        ("utsaah", &["nirmalaui"]),
        ("sfpro", &["segoeui"]),
        ("roboto", &["segoeui"]),
    ];
    let found = RELATIVES.iter().find(|(part, _)| name.contains(part));
    found.map_or(&[], |(_, others)| others)
}

/// The font with the same widths that comes with the program.
fn twin(name: &str) -> Option<&'static str> {
    const TWINS: [(&str, &str); 8] = [
        ("cambriamath", "STIX Two Math"),
        ("cambria", "Caladea"),
        ("georgia", "Gelasio"),
        ("arial", "Liberation Sans"),
        ("helvetica", "Liberation Sans"),
        ("times", "Liberation Serif"),
        ("courier", "Liberation Mono"),
        ("calibri", "Carlito"),
    ];
    let found = TWINS.iter().find(|(part, _)| name.contains(part));
    found.map(|(_, with)| *with)
}

fn bundled(family: &str, request: &FontRequest) -> Option<FontFile> {
    let face = own_faces(family).min_by_key(|f| {
        2 * u8::from(f.bold != request.bold) + u8::from(f.italic != request.italic)
    })?;
    Some(FontFile {
        data: face.data.into(),
        index: 0,
    })
}

/// Font files by path, so that files and pages share them.
fn load(face: &Face) -> Option<FontFile> {
    static KEPT: Mutex<Vec<(PathBuf, Arc<[u8]>)>> = Mutex::new(Vec::new());
    let mut kept = KEPT.lock().ok()?;
    if let Some((_, data)) = kept.iter().find(|(path, _)| *path == face.path) {
        return Some(FontFile {
            data: data.clone(),
            index: face.index,
        });
    }
    if std::fs::metadata(&face.path).ok()?.len() > MAX_FONT {
        return None;
    }
    let data: Arc<[u8]> = std::fs::read(&face.path).ok()?.into();
    kept.push((face.path.clone(), data.clone()));
    while kept.len() > 1 && kept.iter().map(|(_, d)| d.len()).sum::<usize>() > MAX_KEPT {
        kept.remove(0);
    }
    Some(FontFile {
        data,
        index: face.index,
    })
}

/// The closest font for one that is not in the file.
pub fn stand_in(request: &FontRequest) -> Option<FontFile> {
    let fonts = installed();
    // `ABCDEF+` marks a part of a font.
    let base = request.base_font.split_once('+');
    let base = plain(base.map_or(request.base_font.as_str(), |(_, name)| name));
    let family = plain(&request.family);
    let face = |name: &str| nearest(fonts.get(name)?, request);
    // Metric twins of fonts that may be missing come first.
    if family.starts_with("calibri") && face(&family).is_none() {
        return bundled("Carlito", request);
    }
    let exact = [family.as_str(), base.as_str()].into_iter().find_map(face);
    let related = || {
        relatives(&base)
            .iter()
            .chain(relatives(&family))
            .find_map(|n| face(n))
    };
    let devanagari = [
        "mangal",
        "devanagari",
        "nirmala",
        "kalimati",
        "kokila",
        "aparajita",
        "utsaah",
    ];
    let similar = || {
        if devanagari
            .iter()
            .any(|name| base.contains(name) || family.contains(name))
        {
            return None;
        }
        let (usual, on_linux) = match (request.monospace, request.serif) {
            (true, _) => ("couriernew", "liberationmono"),
            (_, true) => ("timesnewroman", "liberationserif"),
            _ => ("arial", "liberationsans"),
        };
        face(usual).or_else(|| face(on_linux))
    };
    let own = || bundled(twin(&base).or_else(|| twin(&family))?, request);
    let found = exact.or_else(related).as_ref().and_then(load);
    let found = found.or_else(own);
    if let Some(file) = found.or_else(|| similar().as_ref().and_then(load)) {
        return Some(file);
    }
    let last = devanagari
        .iter()
        .any(|name| base.contains(name) || family.contains(name));
    let family = match (request.monospace, request.serif) {
        _ if last => "Noto Sans Devanagari",
        (true, _) => "Liberation Mono",
        (_, true) => "Liberation Serif",
        _ => "Liberation Sans",
    };
    bundled(family, request)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(family: &str, base: &str, bold: bool, italic: bool) -> FontRequest {
        FontRequest {
            family: family.into(),
            bold,
            italic,
            serif: false,
            monospace: false,
            base_font: base.into(),
        }
    }

    /// Family and style as the file itself says, from its full name.
    fn full_name(file: &FontFile) -> Vec<String> {
        let found = installed().iter().filter(|(_, faces)| {
            faces.iter().any(|f| {
                f.index == file.index
                    && std::fs::metadata(&f.path).is_ok_and(|m| m.len() == file.data.len() as u64)
                    && std::fs::read(&f.path).is_ok_and(|data| data[..] == file.data[..])
            })
        });
        found.map(|(name, _)| name.clone()).collect()
    }

    #[test]
    fn names_are_compared_without_spaces_and_case() {
        assert_eq!(plain("Times New Roman"), plain("TimesNewRoman"));
        assert_eq!(plain("Nirmala UI"), "nirmalaui");
    }

    #[test]
    fn twins_have_the_style_asked_for() {
        let of = |name| bundled(twin(name).unwrap(), &request("", "", true, false));
        let same = |file: Option<FontFile>, family: &str| {
            let bold = own_faces(family).find(|f| f.bold && !f.italic).unwrap();
            assert!(file.unwrap().data[..] == *bold.data, "{family}");
        };
        same(of("timesnewromanpsmt"), "Liberation Serif");
        same(of("helveticabold"), "Liberation Sans");
        same(of("georgiabold"), "Gelasio");
        assert_eq!(twin("cambriamath"), Some("STIX Two Math"));
        assert_eq!(twin("mangal"), None);
    }

    #[cfg(windows)]
    #[test]
    fn standard_fonts_become_their_windows_twins() {
        let name = |r: &FontRequest| full_name(&stand_in(r).unwrap());
        let bold = name(&request("Arial", "Helvetica-Bold", true, false));
        assert!(bold.contains(&"arialbold".to_owned()), "{bold:?}");
        let italic = name(&request("Times New Roman", "Times-Italic", false, true));
        assert!(
            italic.contains(&"timesnewromanitalic".to_owned()),
            "{italic:?}"
        );
        // One nobody has: plain letters by its shape, Devanagari by its name.
        let other = name(&request("Zyx Sans", "ABCDEF+ZyxSans", false, false));
        assert!(other.contains(&"arial".to_owned()), "{other:?}");
        let nepali = name(&request("Zyx Devanagari", "ZyxDevanagari", false, false));
        let known = ["nirmala", "mangal", "devanagari"];
        assert!(
            nepali.iter().any(|n| known.iter().any(|k| n.contains(k))),
            "{nepali:?}"
        );
    }
}
