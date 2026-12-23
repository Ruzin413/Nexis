//! Templates: presentations made to start from, each saying what it is
//! good for. The app keeps them; here the model finds one, gives its look
//! to the open presentation, and keeps a design of its own as a new one.

use ed_model::history::Document;
use ed_model::slide_ops::{LayoutPage, MasterPages, SlideOp};
use ed_model::slides::{
    Background, ColorMap, Layout, LayoutId, Master, MasterId, Presentation, Shape, ShapeId,
    ShapeKind,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::pages::main_master;
use super::{SlideTools, place_name};
use crate::rewrite::{fresh_ids, short};
use crate::tools::{NoArgs, object};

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
    fn make(&self, id: &str) -> Result<Presentation, String>;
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
                "for": short(&about.description, 160),
                "good_for": short(&uses, 120),
                "look": about.look,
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
        let mut like = shelf.make(id)?;
        if like.size != self.scratch.size {
            let refused = |e| format!("The template cannot be used: {e}.");
            let op = like.resize_op(self.scratch.size, false).map_err(refused)?;
            like.apply(&op).map_err(refused)?;
        }
        let mut copy = self.scratch.clone();
        let next = copy.new_shape_id().0;
        copy.keep_ids_below(fresh_ids(next));
        let pages = dressed(&mut copy, &like).ok_or("This presentation has no layouts.")?;
        let refused = |e| format!("The template cannot be used here: {e}.");
        let mut ops = vec![SlideOp::SetPages(Box::new(pages))];
        copy.apply(&ops[0]).map_err(refused)?;
        // What slides hold goes to the places where they are now.
        for slide in copy.slide_ids().to_vec() {
            let Some(layout) = copy.slide(slide).map(|s| s.layout) else {
                continue;
            };
            for op in copy.layout_ops(slide, layout).map_err(refused)? {
                copy.apply(&op).map_err(refused)?;
                ops.push(op);
            }
        }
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

/// Theme colours that look under the names of `mine` as they did under
/// those of `theirs`.
fn colors_under(theirs: &Master, mine: ColorMap) -> Master {
    use ed_model::doc::ThemeColor as T;
    let mut out = theirs.clone();
    for name in [T::Background1, T::Text1, T::Background2, T::Text2] {
        let from = theirs.color_map.map(name).slot();
        out.theme.colors[mine.map(name).slot()] = theirs.theme.colors[from];
    }
    out.color_map = mine;
    out
}

/// A shape of another presentation, to be written anew here.
fn taken(pres: &mut Presentation, shape: &Shape) -> Shape {
    let mut out = shape.clone();
    pres.renew_shape_ids(&mut out);
    out.visit_mut(&mut |s| s.origin = None);
    out
}

/// What gives the masters and layouts of `pres` the look of `like`. Layouts
/// of the same name or kind change in place, so that slides keep them.
fn dressed(pres: &mut Presentation, like: &Presentation) -> Option<MasterPages> {
    let (mine, theirs) = (main_master(pres)?, main_master(like)?);
    let my_master = pres.masters.get(&mine)?.clone();
    let look = colors_under(like.masters.get(&theirs)?, my_master.color_map);

    let mut master = Master {
        name: my_master.name.clone(),
        layouts: my_master.layouts.clone(),
        source: my_master.source.clone(),
        ..look.clone()
    };
    // The places of the master stay the same ones and get the new look.
    let free = |s: &&Shape| s.placeholder.is_none();
    let drawn: Vec<Shape> = look.shapes.iter().filter(free).cloned().collect();
    master.shapes = drawn.iter().map(|s| taken(pres, s)).collect();
    for place in my_master.shapes.iter().filter(|s| s.placeholder.is_some()) {
        let mut place = place.clone();
        let ph = place.placeholder.as_ref()?;
        if let Some(new) = like.master_placeholder(&look, ph) {
            place.transform = new.transform.or(place.transform);
            (place.fill, place.fill_detail) = (new.fill.clone(), new.fill_detail.clone());
            place.outline = new.outline.clone();
            if let (ShapeKind::Auto(a), Some(text)) = (&mut place.kind, new.text()) {
                let own = a.text.get_or_insert_default();
                own.props = text.props.clone();
                own.list_style = text.list_style.clone();
            }
        }
        master.shapes.push(place);
    }

    let mut to = MasterPages::default();
    let mut used: Vec<LayoutId> = Vec::new();
    for id in &my_master.layouts {
        let own = pres.layouts.get(id)?.clone();
        let same = like.layout_like(&own, theirs).filter(|found| {
            let found = &like.layouts[found];
            let kind = own.kind.is_some() && found.kind == own.kind;
            kind || found.name.eq_ignore_ascii_case(&own.name)
        });
        match same.filter(|found| !used.contains(found)) {
            Some(found) => {
                used.push(found);
                let page = dressed_layout(pres, like, found, mine, &own);
                to.layouts.push((*id, Some(page)));
            }
            None if pres.layout_used(*id) => {
                let mut layout = own;
                layout.shapes.retain(|s| s.placeholder.is_some());
                layout.background = Background::Inherit;
                let background = None;
                to.layouts
                    .push((*id, Some(LayoutPage { layout, background })));
            }
            None => {
                master.layouts.retain(|l| l != id);
                to.layouts.push((*id, None));
            }
        }
    }
    let own = Layout {
        name: String::new(),
        kind: None,
        master: mine,
        background: Background::Inherit,
        shapes: Vec::new(),
        show_master_shapes: true,
        color_map: None,
        source: None,
    };
    for found in &like.masters.get(&theirs)?.layouts {
        if !used.contains(found) {
            let page = dressed_layout(pres, like, *found, mine, &own);
            let id = LayoutId(pres.new_slide_id().0);
            master.layouts.push(id);
            to.layouts.push((id, Some(page)));
        }
    }
    to.masters.push((mine, master));
    Some(to)
}

/// The layout `found` of another presentation in the place of `own`.
fn dressed_layout(
    pres: &mut Presentation,
    like: &Presentation,
    found: LayoutId,
    master: MasterId,
    own: &Layout,
) -> LayoutPage {
    let new = &like.layouts[&found];
    let mut layout = Layout {
        name: new.name.clone(),
        kind: own.kind.clone().or_else(|| new.kind.clone()),
        master,
        background: new.background.clone(),
        shapes: new.shapes.iter().map(|s| taken(pres, s)).collect(),
        show_master_shapes: new.show_master_shapes,
        color_map: own.color_map,
        source: own.source.clone(),
    };
    // What a slide shows without a name is no use to the model.
    for s in &mut layout.shapes {
        if s.name.trim().is_empty() {
            s.name = place_name(s).unwrap_or("Drawing").to_owned();
        }
    }
    LayoutPage {
        layout,
        background: like.layout_backgrounds.get(&found).cloned(),
    }
}

/// Names, descriptions and schemas of the tools here.
pub(super) fn schemas() -> Vec<(&'static str, String, Value)> {
    let text = |d: &str| json!({"type": "string", "description": d});
    vec![
        (
            "list_templates",
            "All templates with what each is good for.".into(),
            object(json!({}), &[]),
        ),
        (
            "use_template",
            "Give the presentation the design of a template; text is kept.".into(),
            object(
                json!({"template": text("Id from list_templates.")}),
                &["template"],
            ),
        ),
        (
            "save_template",
            "Keep the present design as a new template, once the user wants that.".into(),
            object(
                json!({
                    "name": text("Short, in the user's language."),
                    "description": text("One or two plain sentences in the user's language: what it is for, and for whom."),
                    "good_for": {"type": "array", "items": {"type": "string"}, "description": "2 to 8 short uses, such as wedding or thesis."},
                    "language": text("en, ne, or empty for any."),
                    "look": text("A few words: calm, dark green, serif."),
                }),
                &["name", "description", "good_for"],
            ),
        ),
    ]
}
