//! The templates the chat model can choose from.

use ed_ai_tools::{TemplateAbout, TemplateShelf};
use ed_model::slides::Presentation;
use ed_slides::template::{self, About, TemplateError, TemplateId, Templates};

/// The templates of Nexis, until the gallery knows the user's own too.
#[derive(Default)]
pub struct Ours;

impl Templates for Ours {
    fn list(&self) -> Vec<(TemplateId, About)> {
        let id = |o: &template::ours::Ours| TemplateId(format!("nexis:{}", o.id));
        let all = template::ours::all().iter();
        // Whatever the ids look like, `make` must know them.
        all.map(|o| (id(o), o.recipe.about())).collect()
    }

    fn make(&self, id: &TemplateId) -> Result<Presentation, TemplateError> {
        let name = id.0.strip_prefix("nexis:").unwrap_or(&id.0);
        let found = template::ours::all().iter().find(|o| o.id == name);
        let found = found.ok_or_else(|| TemplateError::Unknown(id.clone()))?;
        Ok(template::make(&found.recipe)?.pres)
    }

    fn save(&self, _: About, _: &Presentation) -> Result<TemplateId, TemplateError> {
        let why = "Templates cannot be kept from the chat yet. The user can save one under File, Save As.";
        Err(TemplateError::Failed(why.into()))
    }
}

/// Any templates in the form the tools take.
pub struct Shelf<T>(pub T);

impl<T: Templates> TemplateShelf for Shelf<T> {
    fn list(&self) -> Vec<(String, TemplateAbout)> {
        let all = self.0.list().into_iter();
        let about = |a: About| TemplateAbout {
            name: a.name,
            description: a.description,
            good_for: a.good_for,
            language: a.language,
            look: a.look,
        };
        all.map(|(id, a)| (id.0, about(a))).collect()
    }

    fn make(&self, id: &str) -> Result<Presentation, String> {
        let made = self.0.make(&TemplateId(id.to_owned()));
        made.map_err(|e| e.to_string())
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
        let saved = self.0.save(about.tidy(), pres);
        saved.map(|id| id.0).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::eyes::Eyes;
    use ed_ai_tools::{SlideEyes, SlideTools};
    use ed_model::suggest::Suggestions;

    /// Every template of Nexis on a presentation of the user: the text is
    /// there, can be read, and the file can be saved and read again.
    #[test]
    fn every_template_dresses_an_open_presentation() {
        let shelf = Shelf(Ours);
        assert!(shelf.list().len() >= 10);
        for (id, about) in shelf.list() {
            let (pres, file) = crate::files::slides_file::blank();
            let mut list = Suggestions::new();
            let mut tools = SlideTools::new(pres, &mut list, "AI").with_templates(&shelf);
            let slides = r#"{"slides": [
                {"layout": "Title Slide", "title": "Tea and hills", "content": ["Spring"]},
                {"title": "Why tea", "content": ["It warms", "It wakes"]}]}"#;
            tools.call("add_slide", slides).unwrap();
            let use_it = format!(r#"{{"template": "{id}"}}"#);
            let done = tools.call("use_template", &use_it);
            assert!(done.is_ok(), "{}: {done:?}", about.name);
            let new = tools.scratch().clone();
            let ids = new.slide_ids().to_vec();
            let seen = Eyes::default().look(&new, &ids, false);
            let bad = |p: &&String| p.contains("hard to read") || p.contains("covered");
            let bad: Vec<&String> = seen.problems.iter().flatten().filter(bad).collect();
            assert!(bad.is_empty(), "{}: {bad:?}", about.name);
            let bytes = file.snapshot(&new).encode().unwrap();
            let back = crate::files::slides_file::read_pptx(&bytes).unwrap().0;
            let titles = back
                .slide_ids()
                .iter()
                .filter_map(|i| back.slide(*i)?.title());
            assert_eq!(titles.collect::<Vec<_>>(), ["Tea and hills", "Why tea"]);
            assert_eq!(back.layouts.len(), new.layouts.len(), "{}", about.name);
        }
    }
}
