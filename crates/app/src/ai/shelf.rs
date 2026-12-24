//! The templates for the chat model: all that the gallery has. They work on
//! the package of the presentation that is open, which a new design adds to.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use ed_ai_tools::{Dressed, TemplateAbout, TemplateShelf};
use ed_model::doc::Media;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::Presentation;
use ed_pptx::PptxFile;
use ed_slides::template::{About, TemplateId, Templates, design_ops};

use super::given::{Look, Read};
use crate::gallery::shelf::AllTemplates;

/// Where a request finds templates.
#[derive(Clone, Default)]
pub struct Place {
    /// The user's own ones are here.
    pub folder: PathBuf,
    /// The package the presentation is saved from.
    pub base: Option<Arc<PptxFile>>,
    /// Files the user gave for the chat.
    pub given: Vec<Arc<Read>>,
}

/// What a new design brought: from now on the presentation must be saved
/// from `file`, whether the design is accepted or not.
pub struct Brought {
    /// The package it was made from; with another one it is of no use.
    pub from: Arc<PptxFile>,
    pub file: Arc<PptxFile>,
    pub media: BTreeMap<String, Media>,
}

pub struct Shelf {
    place: Place,
    brought: RefCell<Option<Brought>>,
}

fn told(a: About) -> TemplateAbout {
    TemplateAbout {
        name: a.name,
        description: a.description,
        good_for: a.good_for,
        language: a.language,
        look: a.look,
    }
}

impl Shelf {
    pub fn new(place: Place) -> Shelf {
        Shelf {
            place,
            brought: RefCell::default(),
        }
    }

    /// The package with what designs added so far.
    fn package(&self) -> Option<Arc<PptxFile>> {
        let brought = self.brought.borrow();
        let new = brought.as_ref().map(|b| b.file.clone());
        new.or_else(|| self.place.base.clone())
    }

    fn all(&self) -> AllTemplates {
        AllTemplates {
            folder: self.place.folder.clone(),
            open: self.package(),
        }
    }

    pub fn into_brought(self) -> Option<Brought> {
        self.brought.into_inner()
    }
}

impl TemplateShelf for Shelf {
    fn list(&self) -> Vec<(String, TemplateAbout)> {
        let all = self.all().list().into_iter();
        all.map(|(id, a)| (id.0, told(a))).collect()
    }

    fn dress(&self, id: &str, pres: &mut Presentation) -> Result<Vec<SlideOp>, String> {
        let like = self.all().file(&TemplateId(id.to_owned()))?;
        self.dress_in(&like, pres)
    }

    fn dress_like(&self, file: usize, pres: &mut Presentation) -> Result<Dressed, String> {
        let file = file.checked_sub(1).and_then(|i| self.place.given.get(i));
        let file = file.ok_or("There is no file with this number.")?;
        if let Look::Slides { bytes, .. } = &file.look {
            let ops = self.dress_in(bytes, pres)?;
            return Ok(Dressed { ops, note: None });
        }
        let new = file.look.theme();
        let mut ops = Vec::new();
        for (id, master) in &pres.masters {
            // Other fonts and colors in the same theme.
            let mut theme = master.theme.clone();
            theme.colors = new.colors;
            theme.color_name.clone_from(&new.name);
            theme.font_name.clone_from(&new.name);
            theme.major.latin.clone_from(&new.major.latin);
            theme.minor.latin.clone_from(&new.minor.latin);
            if theme != master.theme {
                ops.push(SlideOp::SetTheme {
                    master: *id,
                    theme: Box::new(theme),
                });
            }
        }
        let note = "Only its colors and fonts could be taken over, as it is no presentation.";
        Ok(Dressed {
            ops,
            note: Some(note.to_owned()),
        })
    }

    fn save(&self, about: &TemplateAbout, pres: &Presentation) -> Result<String, String> {
        let a = about.clone();
        let about = About {
            name: a.name,
            description: a.description,
            good_for: a.good_for,
            language: a.language,
            look: a.look,
        };
        let saved = self.all().save(about, pres);
        saved.map(|id| id.0).map_err(|e| e.to_string())
    }
}

impl Shelf {
    /// The design of the presentation in the file `like`.
    fn dress_in(&self, like: &[u8], pres: &mut Presentation) -> Result<Vec<SlideOp>, String> {
        let first = "The design needs the file of the presentation. Ask the user to save it first.";
        let from = self.place.base.clone().ok_or(first)?;
        let package = self.package().ok_or(first)?;
        let new = design_ops(pres, &package, like).map_err(|e| e.to_string())?;
        let mut brought = self.brought.borrow_mut();
        let mut media = brought.take().map(|b| b.media).unwrap_or_default();
        media.extend(new.media);
        *brought = Some(Brought {
            from,
            file: Arc::new(new.file),
            media,
        });
        Ok(new.ops)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::eyes::Eyes;
    use crate::files::slides_file::{blank, read_pptx};
    use ed_ai_tools::{SlideEyes, SlideTools};
    use ed_model::history::{Document, History};
    use ed_model::suggest::Suggestions;

    const SLIDES: &str = r#"{"slides": [
        {"layout": "Title Slide", "title": "Tea and hills", "content": ["Spring"]},
        {"title": "Why tea", "content": ["It warms", "It wakes"]}]}"#;

    fn titles(pres: &Presentation) -> Vec<String> {
        let ids = pres.slide_ids().iter();
        ids.filter_map(|i| pres.slide(*i)?.title()).collect()
    }

    fn folder(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("nexis-{name}-{}", std::process::id()))
    }

    /// Every template on a presentation of the user, as a suggestion: the
    /// text stays and can be read, and the file is saved and read again,
    /// also when the suggestion was not taken.
    #[test]
    fn every_template_dresses_an_open_presentation() {
        let (_, file) = blank();
        let place = Place {
            folder: folder("none"),
            base: file.base(),
            given: Vec::new(),
        };
        let all = Shelf::new(place.clone()).list();
        assert!(all.len() >= 20, "{}", all.len());
        for (id, about) in all {
            let (pres, mut file) = blank();
            let mut list = Suggestions::new();
            let shelf = Shelf::new(Place {
                base: file.base(),
                ..place.clone()
            });
            let mut tools = SlideTools::new(pres.clone(), &mut list, "AI").with_templates(&shelf);
            tools.call("add_slide", SLIDES).unwrap();
            let use_it = format!(r#"{{"template": "{id}"}}"#);
            let done = tools.call("use_template", &use_it);
            assert!(done.is_ok(), "{}: {done:?}", about.name);
            let new = tools.scratch().clone();
            let seen = Eyes::default().look(&new, new.slide_ids(), false);
            let bad = |p: &&String| p.contains("hard to read") || p.contains("covered");
            let bad: Vec<&String> = seen.problems.iter().flatten().filter(bad).collect();
            assert!(bad.is_empty(), "{}: {bad:?}", about.name);

            let brought = shelf.into_brought().unwrap();
            file.set_base(brought.file);
            let mut real = pres.clone();
            real.media.extend(brought.media);
            let refused = file.snapshot(&real).encode().unwrap();
            assert_eq!(read_pptx(&refused).unwrap().0.slide_ids().len(), 1);
            let mut history = History::new();
            list.accept_all(&mut real, &mut history).unwrap();
            assert_eq!(real, new, "{}", about.name);
            let back = read_pptx(&file.snapshot(&real).encode().unwrap())
                .unwrap()
                .0;
            assert_eq!(titles(&back), ["Tea and hills", "Why tea"]);
            assert_eq!(back.masters.len(), 1, "{}", about.name);
        }
    }

    /// A design the model made is kept with what it says, then found and
    /// used like the others.
    #[test]
    fn an_own_design_is_kept_and_found_again() {
        let (pres, file) = blank();
        let place = Place {
            folder: folder("kept"),
            base: file.base(),
            given: Vec::new(),
        };
        let shelf = Shelf::new(place.clone());
        let mut list = Suggestions::new();
        let mut tools = SlideTools::new(pres, &mut list, "AI").with_templates(&shelf);
        let hills = r#"{"layout": "master", "name": "Hills", "shapes": [
            {"path": "M0 563V480L500 430L1000 480V563Z", "fill": "accent1+60"}]}"#;
        tools.call("draw", hills).unwrap();
        let keep = r#"{"name": "पदयात्रा", "description": "Slides for a trekking company and its guests.",
            "good_for": ["trekking", "travel"], "language": "ne", "look": "hills, calm"}"#;
        tools.call("save_template", keep).unwrap();
        assert!(
            tools
                .call("save_template", keep)
                .unwrap_err()
                .contains("another name")
        );

        let (pres, file) = blank();
        let shelf = Shelf::new(Place {
            base: file.base(),
            ..place.clone()
        });
        let found = shelf.list().into_iter().find(|(_, a)| a.name == "पदयात्रा");
        let (id, about) = found.unwrap();
        assert_eq!(
            (about.good_for[0].as_str(), about.language.as_str()),
            ("trekking", "ne")
        );
        let mut copy = pres.clone();
        for op in shelf.dress(&id, &mut copy).unwrap() {
            copy.apply(&op).unwrap();
        }
        let master = copy.masters.values().next().unwrap();
        assert!(master.shapes.iter().any(|s| s.name == "Hills"));
        std::fs::remove_dir_all(&place.folder).unwrap();
    }
}
