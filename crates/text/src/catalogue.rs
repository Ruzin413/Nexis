//! The fonts installed on the PC: which families there are, with which faces,
//! and in which files. Only the small tables that say so are read.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

/// The largest table read here; names and measures are far smaller.
const MAX_TABLE: usize = 1 << 20;
/// Most fonts of a collection; those of Windows have up to ten.
const MAX_FONTS: usize = 64;
/// First line of a kept catalogue. Another one is not read.
const HEADER: &str = "Nexis fonts 1";

/// A font file as it was when it was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledFile {
    pub path: PathBuf,
    pub size: u64,
    /// Milliseconds since 1970.
    pub modified: u64,
}

/// One face of an installed family.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledFace {
    /// Into [`Catalogue::files`].
    pub file: usize,
    /// The font in a collection, else 0.
    pub index: u32,
    /// 400 is regular, 700 bold, 900 black.
    pub weight: u16,
    /// 5 is normal, less is narrower.
    pub width: u16,
    pub bold: bool,
    pub italic: bool,
    /// Its characters are signs of its own, such as those of Wingdings.
    pub symbol: bool,
    /// The scripts it says it has: the Unicode ranges of its `OS/2` table.
    pub ranges: u128,
    /// The kind of letters: the ten numbers of PANOSE.
    pub panose: [u8; 10],
    /// The name with the style, "Arial Bold", and that of PostScript.
    pub full_name: String,
    pub postscript_name: String,
}

/// A family as Office names it: "Calibri Light" is one of its own.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct InstalledFamily {
    pub name: String,
    /// Its name in other languages.
    pub other_names: Vec<String>,
    /// The one it belongs to in newer programs: "Calibri" for "Calibri Light".
    pub larger_family: Option<String>,
    pub faces: Vec<InstalledFace>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalogue {
    files: Vec<InstalledFile>,
    /// By name, without regard to case.
    families: Vec<Arc<InstalledFamily>>,
    names: HashMap<String, usize>,
}

/// How names of fonts are compared.
pub(crate) fn key(name: &str) -> String {
    name.trim().to_lowercase()
}

impl Catalogue {
    /// Where Windows keeps the fonts for all users and those for one.
    #[cfg(windows)]
    pub fn system_folders() -> Vec<PathBuf> {
        let folder = |variable: &str, below: &str| {
            std::env::var_os(variable).map(|dir| PathBuf::from(dir).join(below))
        };
        [
            folder("WINDIR", "Fonts"),
            folder("LOCALAPPDATA", "Microsoft/Windows/Fonts"),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// Where Linux keeps the fonts for all users and those for one, each
    /// folder with all below it.
    #[cfg(not(windows))]
    pub fn system_folders() -> Vec<PathBuf> {
        let variable = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
        let home = variable("HOME").map(PathBuf::from);
        let data = variable("XDG_DATA_HOME").map(PathBuf::from);
        let data = data.or_else(|| Some(home.as_ref()?.join(".local/share")));
        let tops = [
            Some(PathBuf::from("/usr/share/fonts")),
            Some(PathBuf::from("/usr/local/share/fonts")),
            data.map(|d| d.join("fonts")),
            home.map(|h| h.join(".fonts")),
        ];
        with_all_below(tops.into_iter().flatten().collect())
    }

    /// Reads the fonts in `folders`. Files that `known` has with the same
    /// size and time are not opened.
    pub fn scan(folders: &[PathBuf], known: &Catalogue) -> Catalogue {
        let mut files = Vec::new();
        for entry in folders
            .iter()
            .flat_map(|f| std::fs::read_dir(f).into_iter().flatten().flatten())
        {
            let path = entry.path();
            if !is_font_file(&path) {
                continue;
            }
            let Ok(about) = entry.metadata() else {
                continue;
            };
            let modified = about.modified().ok();
            let modified = modified.and_then(|t| t.duration_since(UNIX_EPOCH).ok());
            files.push(InstalledFile {
                path,
                size: about.len(),
                modified: modified.map_or(0, |t| t.as_millis() as u64),
            });
        }
        // The same choice each time, whatever order the folder has.
        files.sort_by(|a, b| a.path.cmp(&b.path));

        let old: HashMap<&Path, usize> = known
            .files
            .iter()
            .enumerate()
            .map(|(i, f)| (f.path.as_path(), i))
            .collect();
        let mut old_faces: HashMap<usize, Vec<Found>> = HashMap::new();
        for family in &known.families {
            for face in &family.faces {
                old_faces.entry(face.file).or_default().push(Found {
                    family: InstalledFamily {
                        faces: Vec::new(),
                        ..(**family).clone()
                    },
                    face: face.clone(),
                });
            }
        }
        let same = |i: usize| {
            let at = *old.get(files[i].path.as_path())?;
            (known.files[at] == files[i]).then(|| old_faces.get(&at).cloned().unwrap_or_default())
        };
        // Opening files is waiting for the most part, so several at once.
        let workers = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 8));
        let next = std::sync::atomic::AtomicUsize::new(0);
        let mut found: Vec<(usize, Vec<Found>)> = std::thread::scope(|scope| {
            let work = || {
                let mut out = Vec::new();
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(file) = files.get(i) else {
                        return out;
                    };
                    let fonts = same(i).or_else(|| fonts_in(&file.path));
                    out.push((i, fonts.unwrap_or_default()));
                }
            };
            let threads: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
            threads
                .into_iter()
                .flat_map(|t| t.join().unwrap_or_default())
                .collect()
        });
        found.sort_by_key(|(i, _)| *i);
        let fonts = found.into_iter().flat_map(|(file, fonts)| {
            fonts.into_iter().map(move |mut f| {
                f.face.file = file;
                f
            })
        });
        let fonts = fonts.collect();
        Catalogue::of(files, fonts)
    }

    fn of(files: Vec<InstalledFile>, fonts: Vec<Found>) -> Catalogue {
        let mut families: Vec<InstalledFamily> = Vec::new();
        let mut at: HashMap<String, usize> = HashMap::new();
        for Found { family, face } in fonts {
            let i = *at.entry(key(&family.name)).or_insert_with(|| {
                families.push(InstalledFamily {
                    name: family.name.clone(),
                    ..Default::default()
                });
                families.len() - 1
            });
            let into = &mut families[i];
            for name in family.other_names {
                if !into.other_names.contains(&name) {
                    into.other_names.push(name);
                }
            }
            if into.larger_family.is_none() {
                into.larger_family = family.larger_family;
            }
            into.faces.push(face);
        }
        families.sort_by_cached_key(|f| key(&f.name));
        let mut names: HashMap<String, usize> = HashMap::new();
        for (i, f) in families.iter().enumerate() {
            names.insert(key(&f.name), i);
        }
        // A name of its own goes before one in another language, and that
        // before "Arial Bold" for a face.
        for (i, f) in families.iter().enumerate() {
            for other in &f.other_names {
                names.entry(key(other)).or_insert(i);
            }
        }
        for (i, f) in families.iter().enumerate() {
            for face in f.faces.iter().filter(|face| !face.full_name.is_empty()) {
                names.entry(key(&face.full_name)).or_insert(i);
            }
        }
        Catalogue {
            files,
            families: families.into_iter().map(Arc::new).collect(),
            names,
        }
    }

    pub fn files(&self) -> &[InstalledFile] {
        &self.files
    }

    /// By the alphabet.
    pub fn families(&self) -> &[Arc<InstalledFamily>] {
        &self.families
    }

    pub fn find(&self, name: &str) -> Option<&Arc<InstalledFamily>> {
        self.families.get(*self.names.get(&key(name))?)
    }

    pub fn path(&self, face: &InstalledFace) -> Option<&Path> {
        Some(&self.files.get(face.file)?.path)
    }

    /// What [`from_text`](Self::from_text) reads: one line for each file and
    /// each face, with tabs between the parts.
    pub fn to_text(&self) -> String {
        use std::fmt::Write;
        let clean = |s: &str| s.replace(['\t', '\n', '\r', '\u{1F}'], " ");
        let mut out = format!("{HEADER}\n");
        for f in &self.files {
            // A path that is not Unicode is read anew each time.
            let path = f.path.to_str().unwrap_or("");
            let _ = writeln!(out, "f\t{}\t{}\t{path}", f.size, f.modified);
        }
        for family in &self.families {
            let others: Vec<String> = family.other_names.iter().map(|n| clean(n)).collect();
            let _ = writeln!(
                out,
                "n\t{}\t{}\t{}",
                clean(&family.name),
                clean(family.larger_family.as_deref().unwrap_or("")),
                others.join("\u{1F}")
            );
            for f in &family.faces {
                let style = u8::from(f.bold) + 2 * u8::from(f.italic) + 4 * u8::from(f.symbol);
                let panose: String = f.panose.iter().map(|b| format!("{b:02x}")).collect();
                let _ = writeln!(
                    out,
                    "s\t{}\t{}\t{}\t{}\t{style}\t{:x}\t{panose}\t{}\t{}",
                    f.file,
                    f.index,
                    f.weight,
                    f.width,
                    f.ranges,
                    clean(&f.full_name),
                    clean(&f.postscript_name)
                );
            }
        }
        out.push_str("end\n");
        out
    }

    /// `None` when the text is of another version, cut off or damaged.
    pub fn from_text(text: &str) -> Option<Catalogue> {
        let mut lines = text.lines();
        if lines.next()? != HEADER || !text.ends_with("\nend\n") {
            return None;
        }
        let mut files = Vec::new();
        let mut fonts = Vec::new();
        let mut family = InstalledFamily::default();
        for line in lines {
            let mut parts = line.split('\t');
            match parts.next()? {
                "f" => files.push(InstalledFile {
                    size: parts.next()?.parse().ok()?,
                    modified: parts.next()?.parse().ok()?,
                    path: PathBuf::from(parts.next()?),
                }),
                "n" => {
                    family.name = parts.next()?.to_owned();
                    family.larger_family = Some(parts.next()?.to_owned()).filter(|n| !n.is_empty());
                    let others = parts.next()?.split('\u{1F}').filter(|n| !n.is_empty());
                    family.other_names = others.map(str::to_owned).collect();
                }
                "s" => {
                    let file = parts.next()?.parse().ok()?;
                    if file >= files.len() {
                        return None;
                    }
                    let index = parts.next()?.parse().ok()?;
                    let weight = parts.next()?.parse().ok()?;
                    let width = parts.next()?.parse().ok()?;
                    let style: u8 = parts.next()?.parse().ok()?;
                    let ranges = u128::from_str_radix(parts.next()?, 16).ok()?;
                    let digits = parts.next()?;
                    let mut panose = [0; 10];
                    for (i, byte) in panose.iter_mut().enumerate() {
                        *byte = u8::from_str_radix(digits.get(2 * i..2 * i + 2)?, 16).ok()?;
                    }
                    let face = InstalledFace {
                        file,
                        index,
                        weight,
                        width,
                        bold: style & 1 != 0,
                        italic: style & 2 != 0,
                        symbol: style & 4 != 0,
                        ranges,
                        panose,
                        full_name: parts.next()?.to_owned(),
                        postscript_name: parts.next()?.to_owned(),
                    };
                    fonts.push(Found {
                        family: family.clone(),
                        face,
                    });
                }
                "end" => {}
                _ => return None,
            }
        }
        Some(Catalogue::of(files, fonts))
    }
}

/// A face with what its file says of its family.
#[derive(Clone)]
struct Found {
    family: InstalledFamily,
    face: InstalledFace,
}

/// These folders and those in them, each once, whatever the links are.
#[cfg(not(windows))]
fn with_all_below(mut folders: Vec<PathBuf>) -> Vec<PathBuf> {
    /// A font folder of the largest systems has some hundreds.
    const MOST: usize = 5000;
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    while let Some(folder) = folders.pop() {
        let Ok(real) = std::fs::canonicalize(&folder) else {
            continue;
        };
        if out.len() == MOST || !seen.insert(real) {
            continue;
        }
        let entries = std::fs::read_dir(&folder).into_iter().flatten().flatten();
        folders.extend(entries.map(|e| e.path()).filter(|p| p.is_dir()));
        out.push(folder);
    }
    out
}

fn is_font_file(path: &Path) -> bool {
    let kind = path.extension().and_then(|e| e.to_str());
    kind.is_some_and(|k| {
        ["ttf", "ttc", "otf", "otc"]
            .iter()
            .any(|known| k.eq_ignore_ascii_case(known))
    })
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16_at(data, at)?) << 16 | u32::from(u16_at(data, at.checked_add(2)?)?))
}

/// The fonts in a file. `None` when it cannot be read or is no font.
fn fonts_in(path: &Path) -> Option<Vec<Found>> {
    fonts_of(File::open(path).ok()?)
}

fn fonts_of(mut file: impl Read + Seek) -> Option<Vec<Found>> {
    let mut read = |at: u64, length: usize| -> Option<Vec<u8>> {
        let mut data = vec![0; length.min(MAX_TABLE)];
        file.seek(SeekFrom::Start(at)).ok()?;
        file.read_exact(&mut data).ok()?;
        Some(data)
    };
    let head = read(0, 12)?;
    let starts: Vec<u64> = if head.starts_with(b"ttcf") {
        let count = (u32_at(&head, 8)? as usize).min(MAX_FONTS);
        let list = read(12, count * 4)?;
        (0..count)
            .filter_map(|i| Some(u32_at(&list, i * 4)?.into()))
            .collect()
    } else {
        vec![0]
    };
    let mut found = Vec::new();
    for (index, start) in starts.into_iter().enumerate() {
        let font = (|| {
            let count = usize::from(u16_at(&read(start, 12)?, 4)?).min(256);
            let tables = read(start + 12, count * 16)?;
            let mut table = |tag: &[u8]| {
                let entry = tables.chunks_exact(16).find(|e| e.starts_with(tag))?;
                read(u32_at(entry, 8)?.into(), u32_at(entry, 12)? as usize)
            };
            let names = names(&table(b"name")?);
            let os2 = table(b"OS/2").unwrap_or_default();
            let cmap = table(b"cmap").unwrap_or_default();
            Some(describe(index as u32, names, &os2, &cmap))
        })();
        found.extend(font.flatten());
    }
    Some(found)
}

/// Names with number and language, those for Windows only.
fn names(table: &[u8]) -> Vec<(u16, u16, String)> {
    let mut out = Vec::new();
    let (Some(count), Some(texts)) = (u16_at(table, 2), u16_at(table, 4)) else {
        return out;
    };
    let records = table.get(6..).unwrap_or_default().chunks_exact(12);
    for record in records.take(count.into()) {
        let part = |i: usize| u16_at(record, i * 2).unwrap_or(0);
        // Windows; signs, the first plane of Unicode, or all of it.
        if part(0) != 3 || !matches!(part(1), 0 | 1 | 10) || !matches!(part(3), 1 | 4 | 6 | 16) {
            continue;
        }
        let start = usize::from(texts) + usize::from(part(5));
        let Some(text) = table.get(start..start + usize::from(part(4))) else {
            continue;
        };
        let units: Vec<u16> = text
            .chunks_exact(2)
            .map(|b| u16::from_be_bytes([b[0], b[1]]))
            .collect();
        let text = String::from_utf16_lossy(&units);
        let text = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
        if !text.is_empty() {
            out.push((part(3), part(2), text.to_owned()));
        }
    }
    out
}

fn describe(index: u32, names: Vec<(u16, u16, String)>, os2: &[u8], cmap: &[u8]) -> Option<Found> {
    const ENGLISH: u16 = 0x409;
    let name = |number: u16| {
        let mut all = names.iter().filter(|n| n.0 == number);
        let english = all.clone().find(|n| n.1 == ENGLISH);
        // Other kinds of English, then any language.
        let near = all.clone().find(|n| n.1 & 0x3FF == ENGLISH & 0x3FF);
        english.or(near).or_else(|| all.next()).map(|n| n.2.clone())
    };
    let larger_family = name(16);
    let family = name(1).or_else(|| larger_family.clone())?;
    let mut other_names: Vec<String> = Vec::new();
    for (_, _, text) in names.iter().filter(|n| n.0 == 1) {
        if *text != family && !other_names.contains(text) {
            other_names.push(text.clone());
        }
    }
    let style = u16_at(os2, 62).unwrap_or(0);
    let range = |i: usize| u128::from(u32_at(os2, 42 + 4 * i).unwrap_or(0)) << (32 * i);
    let mut panose = [0; 10];
    if let Some(bytes) = os2.get(32..42) {
        panose.copy_from_slice(bytes);
    }
    let tables = u16_at(cmap, 2).unwrap_or(0).into();
    let is_symbol =
        (0..tables).any(|i: usize| u32_at(cmap, 4 + 8 * i).is_some_and(|kind| kind == 3 << 16));
    Some(Found {
        face: InstalledFace {
            file: 0,
            index,
            // Some old fonts count from 1 to 9.
            weight: match u16_at(os2, 4).unwrap_or(400) {
                w @ 1..=9 => w * 100,
                w => w.clamp(1, 1000),
            },
            width: u16_at(os2, 6).unwrap_or(5).clamp(1, 9),
            bold: style & 0x20 != 0,
            // Italic, or oblique.
            italic: style & 0x201 != 0,
            symbol: is_symbol,
            ranges: range(0) | range(1) | range(2) | range(3),
            panose,
            full_name: name(4).unwrap_or_default(),
            postscript_name: name(6).unwrap_or_default(),
        },
        family: InstalledFamily {
            larger_family: larger_family.filter(|n| *n != family),
            name: family,
            other_names,
            faces: Vec::new(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::io::Cursor;

    fn one(name: &str) -> Vec<Found> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/fonts")
            .join(name);
        fonts_in(&path).unwrap()
    }

    #[test]
    fn a_file_says_its_family_and_style() {
        let found = one("Carlito-BoldItalic.ttf");
        assert_eq!(found.len(), 1);
        let Found { family, face } = &found[0];
        assert_eq!(family.name, "Carlito");
        assert_eq!(face.full_name, "Carlito Bold Italic");
        assert_eq!(face.postscript_name, "Carlito-BoldItalic");
        assert!(face.bold && face.italic && !face.symbol);
        assert_eq!((face.weight, face.width), (700, 5));
        // Bit 0 is Basic Latin, 15 Devanagari.
        assert_eq!((face.ranges & 1, face.ranges >> 15 & 1), (1, 0));
        let deva = one("NotoSansDevanagari-Regular.ttf");
        assert_eq!(deva[0].face.ranges >> 15 & 1, 1);
    }

    #[test]
    fn a_folder_is_scanned_and_kept() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
        let folders = [folder];
        let c = Catalogue::scan(&folders, &Catalogue::default());
        let carlito = c.find(" carlito ").unwrap();
        assert_eq!(carlito.faces.len(), 4);
        assert_eq!(c.find("Carlito Bold").unwrap().name, "Carlito");
        assert!(c.find("Zyx").is_none());
        let bold = carlito.faces.iter().find(|f| f.bold && !f.italic).unwrap();
        assert!(c.path(bold).unwrap().ends_with("Carlito-Bold.ttf"));

        let text = c.to_text();
        let kept = Catalogue::from_text(&text).unwrap();
        assert_eq!(kept, c);
        assert_eq!(Catalogue::scan(&folders, &kept), c);
        // Cut off, or of another version.
        assert_eq!(Catalogue::from_text(&text[..text.len() - 5]), None);
        assert_eq!(Catalogue::from_text(&text.replacen('1', "2", 1)), None);
    }

    #[cfg(unix)]
    #[test]
    fn folders_in_folders_are_found_once() {
        let top = std::env::temp_dir().join(format!("nexis-folders-{}", std::process::id()));
        let deep = top.join("truetype/dejavu");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(top.join("fonts.dir"), "").unwrap();
        // A link back up must not go round for ever.
        std::os::unix::fs::symlink(&top, deep.join("up")).unwrap();
        let mut found = with_all_below(vec![top.clone(), top.join("missing")]);
        found.sort();
        std::fs::remove_dir_all(&top).unwrap();
        assert_eq!(found, [top.clone(), top.join("truetype"), deep]);
    }

    proptest! {
        #[test]
        fn damaged_files_never_panic(
            at in 0usize..4096,
            bytes in prop::collection::vec(any::<u8>(), 1..64),
            cut in 0usize..200_000,
        ) {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/fonts/NotoSansDevanagari-Regular.ttf");
            let mut data = std::fs::read(path).unwrap();
            data[at..at + bytes.len()].copy_from_slice(&bytes);
            data.truncate(cut.max(at));
            let _ = fonts_of(Cursor::new(data));
            let _ = fonts_of(Cursor::new(bytes));
        }

        #[test]
        fn damaged_catalogues_never_panic(text in "(Nexis fonts 1\n)?([fns]\t[0-9a-f\t]{0,60}\n){0,5}end\n") {
            let _ = Catalogue::from_text(&text);
        }
    }
}
