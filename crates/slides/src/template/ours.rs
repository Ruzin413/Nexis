//! The templates of Nexis. They cannot be changed, only copied.

use std::sync::LazyLock;

use super::recipe::Recipe;
use super::{About, TemplateId, colors};
use crate::design::Colors;

pub struct Ours {
    pub id: &'static str,
    pub recipe: Recipe,
}

macro_rules! recipes {
    ($($id:literal),* $(,)?) => {
        [$(($id, include_str!(concat!("recipes/", $id, ".json")))),*]
    };
}

/// In the order of the gallery.
const RECIPES: [(&str, &str); 20] = recipes![
    "business-plan",
    "pitch",
    "proposal",
    "company-profile",
    "quarterly-report",
    "roadmap",
    "marketing",
    "strategy",
    "meeting",
    "training",
    "thesis",
    "lesson-en",
    "lesson-ne",
    "group-project",
    "portfolio",
    "about-me",
    "photo-album",
    "event-ne",
    "certificate",
    "celebration",
];

/// Before the name of one of ours, in its [`TemplateId`].
const OURS: &str = "nexis:";

/// Read when they are asked for the first time.
pub fn all() -> &'static [Ours] {
    static ALL: LazyLock<Vec<Ours>> = LazyLock::new(|| {
        let one = |(id, text): &(&'static str, &str)| {
            // A test reads them all.
            let recipe = Recipe::read(text).ok()?;
            Some(Ours { id, recipe })
        };
        RECIPES.iter().filter_map(one).collect()
    });
    &ALL
}

impl Ours {
    pub fn id(&self) -> TemplateId {
        TemplateId(format!("{OURS}{}", self.id))
    }

    pub fn about(&self) -> About {
        self.recipe.about()
    }
}

/// The recipe of one of ours.
pub fn find(id: &TemplateId) -> Option<&'static Recipe> {
    let name = id.0.strip_prefix(OURS)?;
    all().iter().find(|o| o.id == name).map(|o| &o.recipe)
}

/// The sets of colors of the template that has this one.
pub(crate) fn sets_with(now: &Colors) -> Option<&'static [Colors]> {
    static SETS: LazyLock<Vec<Vec<Colors>>> = LazyLock::new(|| {
        let sets = |o: &Ours| {
            let clean = colors::clean(&o.recipe.colors);
            clean.iter().map(|s| colors::numbers(&s.1)).collect()
        };
        all().iter().map(sets).collect()
    });
    SETS.iter().find(|s| s.contains(now)).map(Vec::as_slice)
}
