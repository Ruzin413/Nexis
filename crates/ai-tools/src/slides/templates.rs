//! Templates: presentations made to start from, each saying what it is
//! good for. The app keeps them; here the model finds one, gives its look
//! to the open presentation, and keeps a design of its own as a new one.

use ed_model::slide_ops::SlideOp;
use ed_model::slides::Presentation;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::SlideTools;
use crate::rewrite::{fresh_ids, short};
use crate::tools::NoArgs;

/// Most templates listed in one answer.
const MAX_LISTED: usize = 80;

/// What a template says about itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateAbout {
    pub name: String,
    pub description: String,
    pub good_for: Vec<String>,
    /// "en", "ne", or empty for any.
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub look: String,
}

/// Where the app keeps templates. Errors are written for the user.
pub trait TemplateShelf {
    fn list(&self) -> Vec<(String, TemplateAbout)>;
    /// What gives `pres` the design of a template. `pres` gets the pictures
    /// the design needs and stays as it is otherwise.
    fn dress(&self, id: &str, pres: &mut Presentation) -> Result<Vec<SlideOp>, String>;
    /// Keeps `pres` as a new template and returns its id.
    fn save(&self, about: &TemplateAbout, pres: &Presentation) -> Result<String, String>;
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UseArgs {
    template: String,
}

fn words(text: &str) -> usize {
    text.split_whitespace().count()
}

impl SlideTools<'_> {
    pub(super) fn list_templates(&self, _: NoArgs) -> Result<Value, String> {
        let shelf = self.shelf.ok_or("There are no templates here.")?;
        let all = shelf.list();
        let count = all.len();
        let listed = all.into_iter().take(MAX_LISTED).map(|(id, about)| {
            let uses = about.good_for.join(", ");
            let mut out = json!({
                "id": id,
                "name": about.name,
                "for": short(&about.description, 70),
                "good_for": short(&uses, 70),
                "look": short(&about.look, 30),
            });
            if !about.language.is_empty() {
                out["language"] = json!(about.language);
            }
            out
        });
        let mut out = json!({"templates": listed.collect::<Vec<_>>()});
        if count > MAX_LISTED {
            out["not_listed"] = json!(count - MAX_LISTED);
        }
        Ok(out)
    }

    pub(super) fn use_template(&mut self, args: UseArgs) -> Result<Value, String> {
        let shelf = self.shelf.ok_or("There are no templates here.")?;
        let all = shelf.list();
        let wanted = args.template.trim().to_lowercase();
        let found = all
            .iter()
            .find(|(id, _)| id.to_lowercase() == wanted)
            .or_else(|| all.iter().find(|(_, a)| a.name.to_lowercase() == wanted));
        let (id, about) =
            found.ok_or("There is no such template. Take an id from list_templates.")?;
        let mut copy = self.scratch.clone();
        let next = copy.new_shape_id().0;
        copy.keep_ids_below(fresh_ids(next));
        let ops = shelf.dress(id, &mut copy)?;
        // Pictures are no edit: they are there before the operations.
        self.scratch.media = copy.media;
        let label = format!("Use the design \u{201c}{}\u{201d}", short(&about.name, 40));
        let mut out = self.propose(label, ops, Vec::new(), json!({}))?;
        let outline = self.outline();
        out["layouts"] = outline["layouts"].clone();
        out["note"] = json!(
            "The slides have this look now, and their text is kept. Do not draw or set colors over it; add slides from these layouts."
        );
        Ok(out)
    }

    pub(super) fn save_template(&mut self, args: TemplateAbout) -> Result<Value, String> {
        let shelf = self.shelf.ok_or("Templates cannot be kept here.")?;
        if args.name.trim().is_empty() || words(&args.description) < 5 || args.good_for.is_empty() {
            return Err("Say what the template is: a short name, a description of one or two plain sentences about what it is for and for whom, and in good_for a few short uses such as \"wedding\" or \"thesis\".".into());
        }
        let name = args.name.trim().to_lowercase();
        if shelf
            .list()
            .iter()
            .any(|(_, a)| a.name.to_lowercase() == name)
        {
            return Err("There is a template with this name, and none is ever replaced. Choose another name.".into());
        }
        let id = shelf.save(&args, &self.scratch)?;
        Ok(
            json!({"saved": args.name.trim(), "id": id, "note": "The user finds it under File, New."}),
        )
    }
}
