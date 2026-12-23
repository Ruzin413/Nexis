//! All templates: those of Nexis and the user's own, which are files in one
//! folder. Nothing here needs a window.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use ed_model::slides::Presentation;
use ed_opc::Package;
use ed_pptx::PptxFile;
use ed_slides::design::Colors;
use ed_slides::template::{self, About, Logo, Recipe, TemplateError, TemplateId, Templates, ours};
use ed_ui::Kind;

use crate::files::disk::{self, RealIo};
use crate::files::{form, templates};

/// Before the names of files, in a [`TemplateId`].
const OWN: &str = "own:";
/// Before the number of a letter, budget and so on of
/// [`crate::files::templates`].
const TEXT: &str = "text:";
/// More files than this are not looked at.
const MOST: usize = 300;
const LARGEST: u64 = 60 << 20;

/// A template that is being made.
pub struct Draft {
    pub recipe: Recipe,
    pub set: usize,
    pub logo: Option<Arc<Logo>>,
}

#[derive(Clone)]
pub enum Source {
    Recipe(&'static Recipe),
    Text(usize),
    Own(PathBuf),
    Draft(Arc<Draft>),
}

#[derive(Clone)]
pub struct Entry {
    pub id: TemplateId,
    pub about: About,
    pub kind: Kind,
    pub source: Source,
    /// The sets of colors one can choose from.
    pub sets: Vec<(String, Colors)>,
    /// When an own one was written last.
    pub written: Option<SystemTime>,
}

impl Entry {
    pub fn is_own(&self) -> bool {
        matches!(self.source, Source::Own(_))
    }

    pub fn path(&self) -> Option<&Path> {
        match &self.source {
            Source::Own(path) => Some(path),
            _ => None,
        }
    }
}

/// Where Office keeps the templates of its user, so that both see the same.
pub fn usual_folder() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    PathBuf::from(home.unwrap_or_default())
        .join("Documents")
        .join("Custom Office Templates")
}

/// Those that come with Nexis: presentations, then the others.
pub fn ours() -> Vec<Entry> {
    let slides = ours::all().iter().map(|o| Entry {
        id: o.id(),
        about: o.about(),
        kind: Kind::Presentation,
        source: Source::Recipe(&o.recipe),
        sets: template::color_sets(&o.recipe),
        written: None,
    });
    let others = templates::rows()
        .into_iter()
        .enumerate()
        .map(|(i, t)| Entry {
            id: TemplateId(format!("{TEXT}{i}")),
            about: About {
                name: t.name.into(),
                description: t.note.into(),
                ..About::default()
            },
            kind: t.kind,
            source: Source::Text(i),
            sets: Vec::new(),
            written: None,
        });
    slides.chain(others).collect()
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    match fs::metadata(path) {
        Ok(m) if m.len() > LARGEST => Err("It is too large.".into()),
        _ => disk::read(path).map_err(|e| e.to_string()),
    }
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn about_of(path: &Path) -> Option<About> {
    let package = Package::open(&read(path).ok()?).ok()?;
    let said = ed_pptx::read_properties(&package);
    Some(About::of_properties(said, &stem(path)))
}

/// The number of a letter, budget and so on.
pub fn text_number(id: &TemplateId) -> Option<usize> {
    id.0.strip_prefix(TEXT)?.parse().ok()
}

fn own_id(path: &Path) -> TemplateId {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    TemplateId(format!("{OWN}{name}"))
}

/// The user's own, by name. A folder that is not there has none.
pub fn own(folder: &Path) -> Vec<Entry> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut out: Vec<Entry> = files
        .map(|f| f.path())
        .filter(|p| !stem(p).starts_with("~$"))
        .filter_map(|p| Some((form::template_kind(&p)?, p)))
        .take(MOST)
        .filter_map(|(kind, path)| {
            Some(Entry {
                id: own_id(&path),
                about: about_of(&path)?,
                kind,
                written: fs::metadata(&path).and_then(|m| m.modified()).ok(),
                source: Source::Own(path),
                sets: Vec::new(),
            })
        })
        .collect();
    out.sort_by_key(|e| e.about.name.to_lowercase());
    out
}

/// A name for a file from what the user calls the template.
fn file_name(name: &str) -> String {
    let bad = |c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c);
    let clean: String = name.chars().map(|c| if bad(c) { ' ' } else { c }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = clean.trim_matches(['.', ' ']);
    let short: String = clean.chars().take(80).collect();
    match short.trim() {
        "" => "Template".into(),
        // Names Windows keeps for itself.
        n if n.len() <= 4 && ["con", "prn", "aux", "nul"].contains(&&*n.to_lowercase()) => {
            format!("{n} template")
        }
        n => n.to_owned(),
    }
}

/// A place in the folder that is still free.
fn free(folder: &Path, name: &str, ext: &str) -> PathBuf {
    let name = file_name(name);
    let mut path = folder.join(format!("{name}.{ext}"));
    let mut n = 2;
    while path.exists() {
        path = folder.join(format!("{name} {n}.{ext}"));
        n += 1;
    }
    path
}

/// Writes the bytes of a file as a template that says this about itself.
pub fn keep(folder: &Path, kind: Kind, bytes: &[u8], about: &About) -> Result<PathBuf, String> {
    let ext = form::template_ext(kind).ok_or("A PDF file cannot be a template.")?;
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let bytes = told(&form::converted(bytes, true)?, about)?;
    let path = free(folder, &about.name, ext);
    disk::replace_safely(&path, &bytes, &mut RealIo).map_err(|e| e.to_string())?;
    Ok(path)
}

fn told(bytes: &[u8], about: &About) -> Result<Vec<u8>, String> {
    let mut package = Package::open(bytes).map_err(|e| e.to_string())?;
    ed_pptx::write_properties(&mut package, &about.to_properties()).map_err(|e| e.to_string())?;
    package.save().map_err(|e| e.to_string())
}

/// Lets an own template say something else about itself. With a new name its
/// file is called so too: Office lists templates by their files.
pub fn tell(path: &Path, about: &About) -> Result<PathBuf, String> {
    let before = about_of(path).map(|a| a.name);
    let bytes = told(&read(path)?, about)?;
    disk::replace_safely(path, &bytes, &mut RealIo).map_err(|e| e.to_string())?;
    let name = file_name(&about.name);
    let (folder, ext) = (path.parent(), path.extension().and_then(|e| e.to_str()));
    let (Some(folder), Some(ext)) = (folder, ext) else {
        return Ok(path.to_owned());
    };
    if before.as_ref() == Some(&about.name) || stem(path) == name {
        return Ok(path.to_owned());
    }
    let to = match stem(path).to_lowercase() == name.to_lowercase() {
        true => folder.join(format!("{name}.{ext}")),
        false => free(folder, &name, ext),
    };
    // The words are kept already; an old name for the file is no failure.
    Ok(match fs::rename(path, &to) {
        Ok(()) => to,
        Err(_) => path.to_owned(),
    })
}

/// The presentation of a recipe with the package to save it from.
pub fn made(recipe: &Recipe, set: usize) -> Result<template::Made, String> {
    template::make_with(recipe, set, None).map_err(|e| e.to_string())
}

/// The slides to show of a template; `None` for other files.
pub fn slides(source: &Source, set: usize) -> Option<Presentation> {
    match source {
        Source::Recipe(recipe) => made(recipe, set).ok().map(|m| m.pres),
        Source::Draft(d) => {
            let made = template::make_with(&d.recipe, d.set, d.logo.as_deref());
            made.ok().map(|m| m.pres)
        }
        Source::Own(path) if form::template_kind(path) == Some(Kind::Presentation) => {
            ed_pptx::open(&read(path).ok()?).ok().map(|o| o.0)
        }
        _ => None,
    }
}

/// A copy among the user's own.
pub fn copied(folder: &Path, entry: &Entry, set: usize, about: &About) -> Result<PathBuf, String> {
    let bytes = match &entry.source {
        Source::Recipe(recipe) => {
            let made = made(recipe, set)?;
            made.file.save(&made.pres).map_err(|e| e.to_string())?
        }
        Source::Own(path) => read(path)?,
        Source::Draft(_) => return Err("It is not finished yet.".into()),
        Source::Text(n) => {
            let blank = ed_docx::blank();
            templates::saved(templates::make(*n, blank, crate::shaper)?)?
        }
    };
    keep(folder, entry.kind, &bytes, about)
}

/// The place that knows all templates for presentations.
pub struct AllTemplates {
    pub folder: PathBuf,
    /// The package of the presentation that is open, which one to be kept
    /// may come from.
    pub open: Option<Arc<PptxFile>>,
}

impl AllTemplates {
    /// The file of one of the user's own.
    pub fn path(&self, id: &TemplateId) -> Option<PathBuf> {
        let name = id.0.strip_prefix(OWN)?;
        // A name, not a way to somewhere else.
        let plain = Path::new(name).file_name() == Some(name.as_ref());
        plain
            .then(|| self.folder.join(name))
            .filter(|p| p.is_file())
    }
}

impl AllTemplates {
    /// A template as the file of a presentation.
    pub fn file(&self, id: &TemplateId) -> Result<Vec<u8>, String> {
        if let Some(recipe) = ours::find(id) {
            let made = made(recipe, 0)?;
            return made.file.save(&made.pres).map_err(|e| e.to_string());
        }
        let path = self.path(id).ok_or("There is no such template.")?;
        form::converted(&read(&path)?, false)
    }

    /// A presentation needs the package its layouts are from.
    fn bytes(&self, pres: &Presentation) -> Result<Vec<u8>, String> {
        let text = |e: ed_pptx::Error| e.to_string();
        if let Some(bytes) = self.open.as_ref().and_then(|f| f.save(pres).ok()) {
            return Ok(bytes);
        }
        let name = pres.masters.values().next().map(|m| m.name.as_str());
        let ours = ours::all()
            .iter()
            .find(|o| Some(o.recipe.name.as_str()) == name);
        match ours {
            Some(o) => made(&o.recipe, 0)?.file.save(pres).map_err(text),
            None => ed_pptx::save_new(pres).map_err(text),
        }
    }
}

impl Templates for AllTemplates {
    fn list(&self) -> Vec<(TemplateId, About)> {
        let own = own(&self.folder);
        let own = own.into_iter().filter(|e| e.kind == Kind::Presentation);
        let ours = ours::all().iter().map(|o| (o.id(), o.about()));
        ours.chain(own.map(|e| (e.id, e.about))).collect()
    }

    fn make(&self, id: &TemplateId) -> Result<Presentation, TemplateError> {
        if let Some(recipe) = ours::find(id) {
            return Ok(template::make(recipe)?.pres);
        }
        let path = self.path(id).ok_or(TemplateError::Unknown(id.clone()))?;
        let bytes = read(&path).map_err(TemplateError::Failed)?;
        let opened = ed_pptx::open(&bytes);
        let (pres, _) = opened.map_err(|e| TemplateError::Failed(e.to_string()))?;
        Ok(pres)
    }

    fn save(&self, about: About, pres: &Presentation) -> Result<TemplateId, TemplateError> {
        let about = about.tidy();
        let bytes = self.bytes(pres).map_err(TemplateError::Failed)?;
        keep(&self.folder, Kind::Presentation, &bytes, &about)
            .map(|path| own_id(&path))
            .map_err(TemplateError::Failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::testdir::TestDir;

    fn about(name: &str) -> About {
        About {
            name: name.into(),
            description: "For the weekly lesson.".into(),
            good_for: vec!["lesson".into()],
            language: "en".into(),
            look: "green".into(),
        }
    }

    #[test]
    fn names_of_files_are_safe() {
        assert_eq!(file_name("Our: lesson / 5?"), "Our lesson 5");
        assert_eq!(file_name(" ... "), "Template");
        assert_eq!(file_name("con"), "con template");
        assert_eq!(file_name("कक्षा पाठ"), "कक्षा पाठ");
    }

    #[test]
    fn all_three_kinds_are_copied_told_and_found_again() {
        let dir = TestDir::new("shelf");
        let folder = dir.path().join("mine");
        assert!(own(&folder).is_empty());
        let all = ours();
        for kind in Kind::ALL {
            let entry = all.iter().find(|e| e.kind == kind).unwrap();
            copied(&folder, entry, 0, &about(&format!("Mine {kind:?}"))).unwrap();
        }
        let mine = own(&folder);
        assert_eq!(mine.len(), 3);
        for e in &mine {
            assert_eq!(e.about, about(&format!("Mine {:?}", e.kind)));
            let bytes = fs::read(e.path().unwrap()).unwrap();
            let plain = form::converted(&bytes, false).unwrap();
            assert_ne!(plain, bytes, "it is a template");
            match e.kind {
                Kind::Word => drop(ed_docx::open(&plain).unwrap()),
                Kind::Excel => drop(ed_xlsx::open(&plain).unwrap()),
                _ => drop(ed_pptx::open(&plain).unwrap()),
            }
        }
        // The same name again does not write over the first.
        copied(&folder, &all[0], 1, &about("Mine Presentation")).unwrap();
        assert_eq!(own(&folder).len(), 4);
        let path = own(&folder)[0].path().unwrap().to_owned();
        let now = tell(&path, &about("Another name")).unwrap();
        assert!(now.is_file() && !path.exists());
        assert_eq!(stem(&now), "Another name");
        assert!(own(&folder).iter().any(|e| e.about.name == "Another name"));
        // Other letters are not another file; other words leave the name.
        let now = tell(&now, &about("Another Name")).unwrap();
        assert_eq!(stem(&now), "Another Name");
        let mut words = about("Another Name");
        words.look = "red".into();
        assert_eq!(tell(&now, &words).unwrap(), now);
        assert_eq!(own(&folder).len(), 4);
    }

    #[test]
    fn a_set_of_colors_can_be_chosen() {
        let all = ours();
        let entry = &all[0];
        assert_eq!(entry.sets.len(), 4);
        let pres = slides(&entry.source, 2).unwrap();
        let theme = &pres.masters.values().next().unwrap().theme;
        assert_eq!(theme.colors, entry.sets[2].1);
    }

    #[test]
    fn the_place_for_others_makes_and_saves() {
        let dir = TestDir::new("shelf-all");
        let all = AllTemplates {
            folder: dir.path().join("mine"),
            open: None,
        };
        let first = all.list()[0].0.clone();
        let pres = all.make(&first).unwrap();
        let id = all.save(about("Kept"), &pres).unwrap();
        assert!(all.list().iter().any(|(i, a)| *i == id && a.name == "Kept"));
        let back = all.make(&id).unwrap();
        assert_eq!(back.slide_ids().len(), pres.slide_ids().len());
        for wrong in ["own:..\\x.potx", "own:none.potx", "nexis:none", "x"] {
            assert!(all.make(&TemplateId(wrong.into())).is_err(), "{wrong}");
        }
    }
}
