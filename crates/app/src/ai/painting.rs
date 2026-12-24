//! What the user chose for pictures by AI, and what each file has cost.
//! Works without a window. Keys are never here: see [`super::keys`].

use std::path::Path;

use ed_ai_client::serde_json::{Map, Value, json};
use ed_ai_client::{PaintModel, Provider, fingerprint, paint_service};
use ed_store::Store;

const CHOSEN: &str = "ai.paint";
/// Dollars by the fingerprint of the file's path.
const SPENT: &str = "ai.paint.spent";
const MOST_FILES: usize = 500;
/// Dollars one file may cost until the user says something else.
const USUAL_LIMIT: f64 = 0.50;
const HIGHEST_LIMIT: f64 = 1_000.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    /// The service, once the user chose one.
    pub service: Option<String>,
    /// It has a key of its own, not the one the chat uses.
    pub own_key: bool,
    /// The model of each service, with the price it had last.
    pub models: Vec<(String, PaintModel)>,
    pub limit: f64,
    /// How many are painted to choose one from.
    pub tries: usize,
}

/// What the user can choose for that.
pub const TRIES: [usize; 3] = [1, 2, 4];

impl Default for Chosen {
    fn default() -> Self {
        Self {
            service: None,
            own_key: false,
            models: Vec::new(),
            limit: USUAL_LIMIT,
            tries: 1,
        }
    }
}

fn sound_limit(limit: f64) -> Option<f64> {
    (limit.is_finite() && (0.0..=HIGHEST_LIMIT).contains(&limit)).then_some(limit)
}

/// Dollars as the user types them.
pub fn read_limit(text: &str) -> Option<f64> {
    let text = text.trim().trim_start_matches('$').replace(',', ".");
    sound_limit(text.trim().parse().ok()?)
}

pub fn chosen(store: &Store) -> Chosen {
    let kept = store.get_setting(CHOSEN).ok().flatten().unwrap_or_default();
    let models = kept["models"].as_object().into_iter().flatten();
    let models = models.filter_map(|(id, m)| {
        let mut m: PaintModel = ed_ai_client::serde_json::from_value(m.clone()).ok()?;
        m.price = m.price.filter(|p| p.is_finite() && *p >= 0.0);
        Some((id.clone(), m))
    });
    Chosen {
        service: kept["service"].as_str().map(str::to_owned),
        own_key: kept["own_key"].as_bool().unwrap_or(false),
        models: models.collect(),
        limit: kept["limit"]
            .as_f64()
            .and_then(sound_limit)
            .unwrap_or(USUAL_LIMIT),
        tries: TRIES
            .into_iter()
            .find(|n| kept["tries"].as_u64() == Some(*n as u64))
            .unwrap_or(1),
    }
}

pub fn choose(store: &mut Store, chosen: &Chosen) -> Result<(), String> {
    let models = chosen.models.iter();
    let models: Map<String, Value> = models.map(|(id, m)| (id.clone(), json!(m))).collect();
    let kept = json!({
        "service": chosen.service,
        "own_key": chosen.own_key,
        "models": models,
        "limit": chosen.limit,
        "tries": chosen.tries,
    });
    let kept = store.set_setting(CHOSEN, &kept);
    kept.map_err(|e| format!("The choice could not be saved: {e}"))
}

impl Chosen {
    pub fn model(&self, service: &str) -> Option<&PaintModel> {
        self.models.iter().find(|m| m.0 == service).map(|m| &m.1)
    }

    pub fn set_model(&mut self, service: &str, model: PaintModel) {
        self.models.retain(|m| m.0 != service);
        self.models.push((service.to_owned(), model));
    }

    /// The service that paints: the one chosen, else the first of those that
    /// can and have a key, else the first that can.
    pub fn provider(
        &self,
        services: &[Provider],
        has_key: impl Fn(&Provider) -> bool,
    ) -> Option<Provider> {
        let paints = || {
            let can = |p: &&Provider| paint_service(&p.id, p.custom).is_some();
            services.iter().filter(can)
        };
        let named = self.service.as_deref();
        let found = named.and_then(|id| paints().find(|p| p.id == id));
        found
            // Whether a server of the user's own paints is not known.
            .or_else(|| paints().find(|p| !p.custom && has_key(p)))
            .or_else(|| paints().next())
            .cloned()
    }

    /// Whose key is used: the service's as the chat has it, or one that is
    /// kept beside it under a name of its own.
    pub fn key_of(&self, provider: &Provider) -> Provider {
        let mut of = provider.clone();
        if self.own_key {
            of.id = format!("pictures-{}", provider.id);
        }
        of
    }
}

pub fn spent(store: &Store, file: &Path) -> f64 {
    let kept = store.get_setting(SPENT).ok().flatten().unwrap_or_default();
    let spent = kept[fingerprint(&file.to_string_lossy())].as_f64();
    spent
        .filter(|s| s.is_finite() && *s >= 0.0)
        .unwrap_or_default()
}

pub fn set_spent(store: &mut Store, file: &Path, dollars: f64) -> Result<(), String> {
    let kept = store.get_setting(SPENT).ok().flatten();
    let mut all = kept
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let name = fingerprint(&file.to_string_lossy());
    if all.len() >= MOST_FILES && !all.contains_key(&name) {
        // The one that cost least is the smallest loss.
        let cost = |v: &Value| v.as_f64().unwrap_or(0.0);
        let least = all.iter().min_by(|a, b| cost(a.1).total_cmp(&cost(b.1)));
        if let Some(least) = least.map(|l| l.0.clone()) {
            all.remove(&least);
        }
    }
    all.insert(name, json!(dollars.max(0.0)));
    let kept = store.set_setting(SPENT, &Value::Object(all));
    kept.map_err(|e| format!("The cost could not be saved: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, price: Option<f64>) -> PaintModel {
        PaintModel {
            id: id.into(),
            name: id.into(),
            price,
        }
    }

    #[test]
    fn choices_are_kept() {
        let mut store = Store::in_memory().unwrap();
        assert_eq!(chosen(&store), Chosen::default());
        let mut mine = Chosen {
            service: Some("xai".into()),
            own_key: true,
            limit: 2.0,
            ..Chosen::default()
        };
        mine.set_model("xai", model("a", None));
        mine.set_model("xai", model("grok-imagine-image", Some(0.02)));
        choose(&mut store, &mine).unwrap();
        let back = chosen(&store);
        assert_eq!(back, mine);
        assert_eq!(back.model("xai").unwrap().price, Some(0.02));
        assert_eq!(back.models.len(), 1);
    }

    #[test]
    fn the_key_of_the_chat_or_one_beside_it() {
        let all: Vec<Provider> = ["anthropic", "openai", "openrouter", "gemini"]
            .iter()
            .map(|id| Provider::by_id(id).unwrap())
            .collect();
        let mut c = Chosen::default();
        // Anthropic does not paint; of the others OpenAI has no key.
        let has = |p: &Provider| p.id != "openai";
        assert_eq!(c.provider(&all, has).unwrap().id, "openrouter");
        c.service = Some("gemini".into());
        let gemini = c.provider(&all, has).unwrap();
        assert_eq!(c.key_of(&gemini).key_account(), "gemini-api-key");
        c.own_key = true;
        let own = c.key_of(&gemini);
        assert_eq!(own.key_account(), "pictures-gemini-api-key");
        // A key goes to the host of its service and nowhere else.
        assert_eq!(own.host(), gemini.host());
        c.service = Some("anthropic".into());
        assert_eq!(c.provider(&all, has).unwrap().id, "openrouter");
    }

    #[test]
    fn what_a_file_cost_is_remembered() {
        let mut store = Store::in_memory().unwrap();
        let (a, b) = (Path::new("C:/a.pptx"), Path::new("C:/b.pptx"));
        assert_eq!(spent(&store, a), 0.0);
        set_spent(&mut store, a, 0.03).unwrap();
        assert_eq!((spent(&store, a), spent(&store, b)), (0.03, 0.0));
        for i in 0..MOST_FILES + 5 {
            let path = format!("C:/{i}.docx");
            set_spent(&mut store, Path::new(&path), 0.01).unwrap();
        }
        assert_eq!(spent(&store, a), 0.03);
        let kept = store.get_setting(SPENT).unwrap().unwrap();
        assert_eq!(kept.as_object().unwrap().len(), MOST_FILES);
        // The path itself is not written down.
        assert!(!kept.to_string().contains("docx"));
    }

    #[test]
    fn limits_as_they_are_typed() {
        assert_eq!(read_limit(" $0,25 "), Some(0.25));
        assert_eq!(read_limit("3"), Some(3.0));
        for wrong in ["", "-1", "NaN", "inf", "5000", "a lot"] {
            assert_eq!(read_limit(wrong), None, "{wrong}");
        }
    }
}
