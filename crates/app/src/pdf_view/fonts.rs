//! Fonts in place of those a PDF file does not carry: the installed font of
//! that name, else one that looks like it.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use ed_pdf_read::{FontFile, FontRequest};
use ed_text::BUNDLED;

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

/// Installed fonts by family, read once.
fn installed() -> &'static Faces {
    static FACES: OnceLock<Faces> = OnceLock::new();
    FACES.get_or_init(|| {
        let mut faces = Faces::new();
        let folder = |variable: &str, below: &str| {
            std::env::var_os(variable).map(|dir| PathBuf::from(dir).join(below))
        };
        let folders = [
            folder("WINDIR", "Fonts"),
            folder("LOCALAPPDATA", "Microsoft/Windows/Fonts"),
        ];
        for folder in folders.into_iter().flatten() {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = entry.path();
                for (family, face) in faces_in(&path).unwrap_or_default() {
                    faces.entry(family).or_default().push(face);
                }
            }
        }
        // The same choice each time, whatever order the folder has.
        for faces in faces.values_mut() {
            faces.sort_by(|a, b| (&a.path, a.index).cmp(&(&b.path, b.index)));
        }
        faces
    })
}

fn u16_at(data: &[u8], at: usize) -> Option<usize> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(usize::from(u16::from_be_bytes([bytes[0], bytes[1]])))
}

fn u32_at(data: &[u8], at: usize) -> Option<usize> {
    Some(u16_at(data, at)? << 16 | u16_at(data, at + 2)?)
}

/// The families in a font file, read from its `name` and `OS/2` tables only.
fn faces_in(path: &Path) -> Option<Vec<(String, Face)>> {
    let kind = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(kind.as_str(), "ttf" | "ttc" | "otf") {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let mut read = |at: usize, length: usize| -> Option<Vec<u8>> {
        let mut data = vec![0; length.min(1 << 20)];
        file.seek(SeekFrom::Start(at as u64)).ok()?;
        file.read_exact(&mut data).ok()?;
        Some(data)
    };
    let head = read(0, 12)?;
    let starts: Vec<usize> = if head.starts_with(b"ttcf") {
        let count = u32_at(&head, 8)?.min(64);
        let list = read(12, count * 4)?;
        (0..count).filter_map(|i| u32_at(&list, i * 4)).collect()
    } else {
        vec![0]
    };
    let mut found = Vec::new();
    for (index, start) in starts.into_iter().enumerate() {
        let count = u16_at(&read(start, 12)?, 4)?.min(256);
        let tables = read(start + 12, count * 16)?;
        let mut table = |tag: &[u8]| {
            let entry = tables
                .as_chunks::<16>()
                .0
                .iter()
                .find(|entry| entry.starts_with(tag))?;
            read(u32_at(entry, 8)?, u32_at(entry, 12)?)
        };
        let Some(names) = table(b"name") else {
            continue;
        };
        let os2 = table(b"OS/2").unwrap_or_default();
        let style = u16_at(&os2, 62).unwrap_or(0);
        let mut families = families(&names);
        families.sort();
        families.dedup();
        for family in families {
            let face = Face {
                path: path.to_owned(),
                index: index as u32,
                bold: style & 0x20 != 0,
                italic: style & 0x201 != 0,
                weight: u16_at(&os2, 4).unwrap_or(400),
                width: u16_at(&os2, 6).unwrap_or(5),
            };
            found.push((family, face));
        }
    }
    Some(found)
}

/// The family, full and PostScript names in a `name` table, made plain.
fn families(table: &[u8]) -> Vec<String> {
    let read = || {
        let count = u16_at(table, 2)?;
        let texts = u16_at(table, 4)?;
        let mut out = Vec::new();
        for record in table.get(6..)?.as_chunks::<12>().0.iter().take(count) {
            let part = |i: usize| u16_at(record, i * 2).unwrap_or(0);
            // Windows, Unicode.
            if part(0) != 3 || part(1) > 1 || !matches!(part(3), 1 | 4 | 6 | 16) {
                continue;
            }
            let start = texts + part(5);
            let Some(text) = table.get(start..start + part(4)) else {
                continue;
            };
            let units = text.as_chunks().0.iter().map(|&b| u16::from_be_bytes(b));
            out.push(plain(&String::from_utf16_lossy(&units.collect::<Vec<_>>())));
        }
        Some(out)
    };
    read().unwrap_or_default()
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
    const RELATIVES: [(&str, &[&str]); 14] = [
        ("helvetica", &["arial"]),
        ("times", &["timesnewroman"]),
        ("courier", &["couriernew"]),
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

fn bundled(family: &str, request: &FontRequest) -> Option<FontFile> {
    let faces = BUNDLED.iter().filter(|f| f.family == family && !f.slanted);
    let face = faces.min_by_key(|f| {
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
        face(match (request.monospace, request.serif) {
            (true, _) => "couriernew",
            (_, true) => "timesnewroman",
            _ => "arial",
        })
    };
    if let Some(file) = exact
        .or_else(related)
        .or_else(similar)
        .as_ref()
        .and_then(load)
    {
        return Some(file);
    }
    let last = devanagari
        .iter()
        .any(|name| base.contains(name) || family.contains(name));
    bundled(
        if last {
            "Noto Sans Devanagari"
        } else {
            "Carlito"
        },
        request,
    )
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
        let start = if file.data.starts_with(b"ttcf") {
            u32_at(&file.data, 12 + 4 * file.index as usize).unwrap()
        } else {
            0
        };
        let count = u16_at(&file.data, start + 4).unwrap();
        let tables = file.data[start + 12..]
            .as_chunks::<16>()
            .0
            .iter()
            .take(count);
        let entry = tables.clone().find(|t| t.starts_with(b"name")).unwrap();
        let (at, length) = (u32_at(entry, 8).unwrap(), u32_at(entry, 12).unwrap());
        families(&file.data[at..at + length])
    }

    #[test]
    fn names_are_compared_without_spaces_and_case() {
        assert_eq!(plain("Times New Roman"), plain("TimesNewRoman"));
        assert_eq!(plain("Nirmala UI"), "nirmalaui");
    }

    #[test]
    fn a_name_table_gives_the_windows_names() {
        // One record: Windows, Unicode, English, family, "Ab" at 0.
        let mut table = vec![0, 0, 0, 1, 0, 18, 0, 3, 0, 1, 4, 9, 0, 1, 0, 4, 0, 0];
        table.extend([0, b'A', 0, b'b']);
        assert_eq!(families(&table), ["ab"]);
        table.truncate(20);
        assert!(families(&table).is_empty());
        assert!(families(&[]).is_empty());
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
