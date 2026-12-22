//! AI settings kept in the app's data store: the services, the one in use
//! and each one's model. Keys are never here: see [`super::keys`].

use std::path::PathBuf;

use ed_ai_client::serde_json::{Map, Value, json};
use ed_ai_client::{
    Config, DEFAULT_MAX_OUTPUT_TOKENS, DEFAULT_PROVIDER, Error, ModelInfo, Provider,
};
use ed_store::Store;
use ed_ui::ai_settings::ModelRow;

use super::keys::KeyStore;

/// OpenRouter's model before there were other services. Read, never
/// written: see [`model_for`].
pub const MODEL: &str = "ai.model";

/// The store's file name inside the data folder.
pub const STORE_FILE: &str = "nexis.db";

/// `%LOCALAPPDATA%\Nexis`, or `None` when Windows does not say where local
/// app data goes.
pub fn data_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())?;
    Some(PathBuf::from(base).join("Nexis"))
}

/// Opens the store at `path`. When that fails the app still works, with
/// settings and chats kept only until it closes; the message says why.
pub fn open_store_at(path: Option<PathBuf>) -> (Store, Option<String>) {
    let opened = path
        .ok_or_else(|| "The local app data folder is not known.".to_owned())
        .and_then(|path| {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            Store::open(&path).map_err(|e| e.to_string())
        });
    match opened {
        Ok(store) => (store, None),
        Err(why) => {
            let problem = format!(
                "Settings and chats cannot be saved, so they last until Nexis closes: {why}"
            );
            match Store::in_memory() {
                Ok(store) => (store, Some(problem)),
                // An in-memory SQLite database failing means SQLite itself
                // is broken; nothing can be kept at all.
                Err(e) => panic!("cannot open an in-memory store: {e}"),
            }
        }
    }
}

/// The service in use: a preset id or `custom-...`.
pub const PROVIDER: &str = "ai.provider";
/// The model chosen for each service: `{"openai": "gpt-4o", ...}`.
pub const MODELS: &str = "ai.models";
/// The longest answer each service's chosen model can give, in tokens,
/// where its list says.
pub const OUTPUT_LIMITS: &str = "ai.output_limits";
/// Services the user added: `[{"id", "name", "base_url"}]`.
pub const CUSTOM: &str = "ai.custom_providers";

/// Every service: the presets, then the user's own.
pub fn services(store: &Store) -> Vec<Provider> {
    let mut all = Provider::presets();
    all.extend(custom_services(store));
    all
}

pub fn custom_services(store: &Store) -> Vec<Provider> {
    let Some(Value::Array(items)) = store.get_setting(CUSTOM).ok().flatten() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let text = |name: &str| item.get(name).and_then(Value::as_str);
            let id = text("id").filter(|id| id.starts_with("custom-"))?;
            Some(Provider::custom(
                id,
                text("name").unwrap_or(id),
                text("base_url")?,
            ))
        })
        .collect()
}

fn save_custom(store: &mut Store, services: &[Provider]) -> Result<(), String> {
    let items: Vec<Value> = services
        .iter()
        .map(|p| json!({"id": p.id, "name": p.name, "base_url": p.base_url}))
        .collect();
    store
        .set_setting(CUSTOM, &Value::Array(items))
        .map_err(|e| format!("The service could not be saved: {e}"))
}

/// The service with this id, if it is still set up.
pub fn service(store: &Store, id: &str) -> Option<Provider> {
    Provider::by_id(id).or_else(|| custom_services(store).into_iter().find(|p| p.id == id))
}

/// The service in use. OpenRouter when none was chosen or the chosen one
/// was removed.
pub fn current(store: &Store) -> Provider {
    store
        .get_setting(PROVIDER)
        .ok()
        .flatten()
        .and_then(|v| v.as_str().and_then(|id| service(store, id)))
        .unwrap_or_else(Provider::openrouter)
}

pub fn set_current(store: &mut Store, id: &str) -> Result<(), String> {
    store
        .set_setting(PROVIDER, &id.into())
        .map_err(|e| format!("The service could not be saved: {e}"))
}

fn map_entry(store: &Store, key: &str, id: &str) -> Option<Value> {
    store.get_setting(key).ok().flatten()?.get(id).cloned()
}

fn set_map_entry(store: &mut Store, key: &str, id: &str, value: Value) -> Result<(), String> {
    let mut map = match store.get_setting(key).ok().flatten() {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    };
    if value.is_null() {
        map.remove(id);
    } else {
        map.insert(id.to_owned(), value);
    }
    store
        .set_setting(key, &Value::Object(map))
        .map_err(|e| format!("The model could not be saved: {e}"))
}

/// The model chosen for a service. OpenRouter's model was kept under
/// [`MODEL`] before there were other services, and is still read there.
pub fn model_for(store: &Store, id: &str) -> Option<String> {
    let chosen = map_entry(store, MODELS, id).and_then(|v| v.as_str().map(str::to_owned));
    let legacy = || (id == DEFAULT_PROVIDER).then(|| model(store)).flatten();
    chosen.or_else(legacy).filter(|m| !m.trim().is_empty())
}

/// Chooses a model for a service; `max_output` is the model's answer limit
/// when its list said.
pub fn set_model_for(
    store: &mut Store,
    id: &str,
    model: &str,
    max_output: Option<u64>,
) -> Result<(), String> {
    set_map_entry(store, MODELS, id, model.into())?;
    let limit = max_output.map_or(Value::Null, |n| n.into());
    set_map_entry(store, OUTPUT_LIMITS, id, limit)
}

/// The answer limit to ask for, for services that need one.
pub fn output_limit(store: &Store, id: &str) -> u32 {
    map_entry(store, OUTPUT_LIMITS, id)
        .and_then(|v| v.as_u64())
        .map_or(DEFAULT_MAX_OUTPUT_TOKENS, |n| {
            n.clamp(1, u64::from(MAX_OUTPUT)) as u32
        })
}

/// Answers longer than this are not asked for, whatever the model allows.
const MAX_OUTPUT: u32 = 16_000;

/// The request settings for a service and model.
pub fn config(store: &Store, provider: Provider, model: &str) -> Config {
    Config {
        max_output_tokens: output_limit(store, &provider.id),
        ..Config::for_provider(provider, model)
    }
}

/// Adds a service the user set up. Its address is checked first.
pub fn add_custom(
    store: &mut Store,
    name: &str,
    address: &str,
    now: i64,
) -> Result<Provider, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the service a name.".into());
    }
    let mut services = custom_services(store);
    let mut n = now.max(0);
    while services.iter().any(|p| p.id == format!("custom-{n}")) {
        n += 1;
    }
    let provider = Provider::custom(&format!("custom-{n}"), name, address);
    provider.check().map_err(|e| e.to_string())?;
    services.push(provider.clone());
    save_custom(store, &services)?;
    Ok(provider)
}

/// What changed when a service was edited.
#[derive(Debug, PartialEq, Eq)]
pub struct Edited {
    pub provider: Provider,
    /// The address moved to another host, so its key was removed and must
    /// be entered again.
    pub key_removed: bool,
}

/// Renames a custom service or changes its address. A key belongs to the
/// host it was saved for: when the host changes, the key is removed.
pub fn edit_custom(
    store: &mut Store,
    keys: &dyn KeyStore,
    id: &str,
    name: &str,
    address: &str,
) -> Result<Edited, String> {
    let mut services = custom_services(store);
    let Some(slot) = services.iter().position(|p| p.id == id) else {
        return Err("This service is no longer set up.".into());
    };
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the service a name.".into());
    }
    let old = services[slot].clone();
    let new = Provider::custom(id, name, address);
    new.check().map_err(|e| e.to_string())?;
    let key_removed = old.host() != new.host() && keys.load(&old).ok().flatten().is_some();
    if old.host() != new.host() {
        keys.remove(&old)?;
    }
    services[slot] = new.clone();
    save_custom(store, &services)?;
    Ok(Edited {
        provider: new,
        key_removed,
    })
}

/// Removes a custom service, its key and its model choice.
pub fn remove_custom(store: &mut Store, keys: &dyn KeyStore, id: &str) -> Result<(), String> {
    let mut services = custom_services(store);
    let Some(slot) = services.iter().position(|p| p.id == id) else {
        return Ok(());
    };
    let removed = services.remove(slot);
    keys.remove(&removed)?;
    save_custom(store, &services)?;
    set_map_entry(store, MODELS, id, Value::Null)?;
    set_map_entry(store, OUTPUT_LIMITS, id, Value::Null)
}

/// A service and model as saved with a chat message: `provider::model`.
/// Messages saved before there were other services hold only the model,
/// which was OpenRouter's.
pub fn encode_used(provider: &str, model: &str) -> String {
    format!("{provider}::{model}")
}

pub fn decode_used(saved: &str) -> (String, String) {
    match saved.split_once("::") {
        Some((provider, model)) if is_provider_id(provider) => {
            (provider.to_owned(), model.to_owned())
        }
        _ => (DEFAULT_PROVIDER.to_owned(), saved.to_owned()),
    }
}

fn is_provider_id(id: &str) -> bool {
    Provider::by_id(id).is_some()
        || id
            .strip_prefix("custom-")
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// An error in plain words that name the service.
pub fn explain(error: &Error, p: &Provider) -> String {
    let name = &p.name;
    match error {
        Error::BadKey => {
            format!("{name} rejected the API key (401). Check or replace it in Settings.")
        }
        Error::MissingKey => format!("No API key is saved for {name}. Enter one in Settings."),
        Error::OutOfCredit if p.id == DEFAULT_PROVIDER => {
            "Your OpenRouter account is out of credit (402). Add credit to your OpenRouter account and try again.".into()
        }
        Error::OutOfCredit => format!(
            "Your {name} account is out of credit or needs billing set up (402). Check your account with {name} and try again."
        ),
        Error::NoConnection if p.is_local() => format!(
            "{name} is not running, or not at {}. Start it, then try again.",
            p.base_url
        ),
        Error::NoConnection => {
            format!("Could not reach {name}. Check your internet connection and try again.")
        }
        Error::RateLimited { retry_after } => match retry_after {
            Some(s) => format!("{name} is limiting requests right now (429). Try again in {s} seconds."),
            None => format!("{name} is limiting requests right now (429). Wait a moment and try again."),
        },
        Error::Timeout => format!("{name} took too long to respond. Try again."),
        Error::ModelUnavailable { status } => format!(
            "The chosen model or {name} is unavailable right now ({status}). Try again, or choose a different model in Settings."
        ),
        Error::NotFound { .. } => format!(
            "{name} could not find the model or address (404). Check the address, or choose another model in Settings."
        ),
        other => other.to_string(),
    }
}

/// What "Test connection" found when the list was read.
pub fn connected(list: &[ModelInfo], p: &Provider) -> String {
    match list.len() {
        0 => format!("Connected to {}, but it lists no models.", p.name),
        1 => format!("Connected to {}. 1 model.", p.name),
        n => format!("Connected to {}. {n} models.", p.name),
    }
}

/// The settings key for OpenRouter's model before there were other
/// services. Read only.
pub fn model(store: &Store) -> Option<String> {
    store
        .get_setting(MODEL)
        .ok()
        .flatten()
        .and_then(|v| v.as_str().map(str::to_owned))
        .filter(|m| !m.trim().is_empty())
}

/// Rows for the settings view, in the server's order.
pub fn model_rows(models: &[ModelInfo]) -> Vec<ModelRow> {
    models
        .iter()
        .map(|m| ModelRow {
            id: m.id.clone().into(),
            name: m.name.clone().into(),
            price: price_text(m).into(),
            context: context_text(m.context_length).into(),
            free: m.is_free(),
            tools: m.tools,
        })
        .collect()
}

/// "128K context", "1M context"; empty when unknown.
pub fn context_text(tokens: Option<u64>) -> String {
    match tokens.filter(|&n| n > 0) {
        None => String::new(),
        Some(n) if n >= 1_000_000 => {
            // 1,048,576 is called 1M, and 1,250,000 is 1.2M.
            let tenths = n / 100_000;
            match tenths % 10 {
                0 => format!("{}M context", tenths / 10),
                t => format!("{}.{t}M context", tenths / 10),
            }
        }
        // 131,072 is called 128K, and 128,000 is too.
        Some(n) if n >= 1024 && n % 1024 == 0 => format!("{}K context", n / 1024),
        Some(n) if n >= 1000 => format!("{}K context", n / 1000),
        Some(n) => format!("{n} tokens of context"),
    }
}

/// "$2.50 in, $10 out per million tokens"; empty when free or unknown.
pub fn price_text(m: &ModelInfo) -> String {
    if m.is_free() {
        return String::new();
    }
    match (m.prompt_price, m.completion_price) {
        (Some(input), Some(output)) => format!(
            "{} in, {} out per million tokens",
            dollars(input * 1e6),
            dollars(output * 1e6)
        ),
        _ => String::new(),
    }
}

/// Whole dollars without decimals, cents with two, smaller amounts with up
/// to four.
pub fn dollars(amount: f64) -> String {
    if amount == 0.0 {
        return "$0".to_owned();
    }
    if amount < 0.0001 {
        return "under $0.0001".to_owned();
    }
    if amount.fract() == 0.0 {
        return format!("${amount:.0}");
    }
    let text = format!("{amount:.4}");
    let text = text.trim_end_matches('0');
    let decimals = text.split('.').nth(1).map_or(0, str::len);
    if decimals < 2 {
        format!("${amount:.2}")
    } else {
        format!("${text}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, prompt: Option<f64>, completion: Option<f64>) -> ModelInfo {
        ModelInfo {
            prompt_price: prompt,
            completion_price: completion,
            ..ModelInfo::bare(id)
        }
    }

    #[test]
    fn prices_read_naturally() {
        let gpt = model("openai/gpt-4o", Some(0.0000025), Some(0.00001));
        assert_eq!(price_text(&gpt), "$2.50 in, $10 out per million tokens");
        let cheap = model("x/mini", Some(0.000000075), Some(0.0000003));
        assert_eq!(
            price_text(&cheap),
            "$0.075 in, $0.30 out per million tokens"
        );
        assert_eq!(price_text(&model("x/free:free", None, None)), "");
        assert_eq!(price_text(&model("x/zero", Some(0.0), Some(0.0))), "");
        assert_eq!(price_text(&model("x/unknown", None, Some(1e-6))), "");
        assert_eq!(dollars(0.0042), "$0.0042");
        assert_eq!(dollars(0.00001), "under $0.0001");
        assert_eq!(dollars(12.0), "$12");
    }

    #[test]
    fn context_sizes_have_their_usual_names() {
        for (tokens, text) in [
            (None, ""),
            (Some(0), ""),
            (Some(512), "512 tokens of context"),
            (Some(8192), "8K context"),
            (Some(128_000), "128K context"),
            (Some(131_072), "128K context"),
            (Some(200_000), "200K context"),
            (Some(1_000_000), "1M context"),
            (Some(1_048_576), "1M context"),
            (Some(1_250_000), "1.2M context"),
        ] {
            assert_eq!(context_text(tokens), text);
        }
    }

    #[test]
    fn rows_mark_free_models() {
        let rows = model_rows(&[
            model("a/paid", Some(1e-6), Some(2e-6)),
            model("b/free:free", Some(0.0), Some(0.0)),
        ]);
        assert!(!rows[0].free);
        assert_eq!(rows[0].price.as_ref(), "$1 in, $2 out per million tokens");
        assert!(rows[1].free);
        assert_eq!(rows[1].price.as_ref(), "");
    }

    #[test]
    fn each_service_keeps_its_model() {
        let mut store = Store::in_memory().unwrap();
        assert_eq!(model_for(&store, "openai"), None);
        set_model_for(&mut store, "openai", "gpt-4o", None).unwrap();
        set_model_for(&mut store, "anthropic", "claude-x", Some(64_000)).unwrap();
        assert_eq!(model_for(&store, "openai").as_deref(), Some("gpt-4o"));
        assert_eq!(model_for(&store, "anthropic").as_deref(), Some("claude-x"));
        assert_eq!(output_limit(&store, "anthropic"), 16_000);
        assert_eq!(output_limit(&store, "openai"), DEFAULT_MAX_OUTPUT_TOKENS);
        set_model_for(&mut store, "anthropic", "claude-y", None).unwrap();
        assert_eq!(output_limit(&store, "anthropic"), DEFAULT_MAX_OUTPUT_TOKENS);
    }

    #[test]
    fn settings_from_before_services_still_work() {
        // Written by the version that knew only OpenRouter.
        let mut store = Store::in_memory().unwrap();
        store
            .set_setting(MODEL, &"openai/gpt-4o-mini".into())
            .unwrap();
        assert_eq!(current(&store).id, "openrouter");
        assert_eq!(
            model_for(&store, "openrouter").as_deref(),
            Some("openai/gpt-4o-mini")
        );
        assert_eq!(model_for(&store, "openai"), None);
        // A new choice wins over the old setting.
        set_model_for(&mut store, "openrouter", "x/y", None).unwrap();
        assert_eq!(model_for(&store, "openrouter").as_deref(), Some("x/y"));
    }

    #[test]
    fn a_removed_service_falls_back_to_openrouter() {
        let mut store = Store::in_memory().unwrap();
        set_current(&mut store, "custom-5").unwrap();
        assert_eq!(current(&store).id, "openrouter");
        set_current(&mut store, "anthropic").unwrap();
        assert_eq!(current(&store).id, "anthropic");
    }

    #[test]
    fn custom_services_are_added_edited_and_removed() {
        use super::super::keys::MemoryKeys;
        use ed_ai_client::ApiKey;

        let mut store = Store::in_memory().unwrap();
        let keys = MemoryKeys::default();
        assert!(add_custom(&mut store, "", "https://a.example/v1", 1).is_err());
        let error = add_custom(&mut store, "Plain", "http://a.example/v1", 1).unwrap_err();
        assert!(error.contains("https://"), "{error}");
        let p = add_custom(
            &mut store,
            "कार्यालय",
            "https://ai.example.com/v1/chat/completions",
            7,
        )
        .unwrap();
        assert_eq!(p.id, "custom-7");
        assert_eq!(p.base_url, "https://ai.example.com/v1");
        let second = add_custom(&mut store, "Other", "http://localhost:8080/v1", 7).unwrap();
        assert_eq!(second.id, "custom-8");
        assert_eq!(services(&store).len(), Provider::presets().len() + 2);
        assert_eq!(service(&store, "custom-7").unwrap().name, "कार्यालय");

        keys.save(&p, &ApiKey::new("sk-office")).unwrap();
        set_model_for(&mut store, "custom-7", "local-model", None).unwrap();

        // Same host: the key stays.
        let edited = edit_custom(
            &mut store,
            &keys,
            "custom-7",
            "Office",
            "https://ai.example.com/v2",
        )
        .unwrap();
        assert!(!edited.key_removed);
        let key = keys.load(&edited.provider).unwrap().unwrap();
        assert_eq!(key.expose_secret(), "sk-office");
        assert_eq!(key.host(), Some("ai.example.com"));

        // Another host: the key is removed and must be entered again.
        let edited = edit_custom(
            &mut store,
            &keys,
            "custom-7",
            "Office",
            "https://other.example.org/v1",
        )
        .unwrap();
        assert!(edited.key_removed);
        assert_eq!(keys.load(&edited.provider).unwrap(), None);
        assert!(keys.accounts().is_empty());

        remove_custom(&mut store, &keys, "custom-7").unwrap();
        assert!(service(&store, "custom-7").is_none());
        assert_eq!(model_for(&store, "custom-7"), None);
        assert!(service(&store, "custom-8").is_some());
    }

    #[test]
    fn saved_chats_name_their_service() {
        assert_eq!(encode_used("anthropic", "claude-x"), "anthropic::claude-x");
        let cases = [
            ("anthropic::claude-x", ("anthropic", "claude-x")),
            ("custom-12::llama3.2:8b", ("custom-12", "llama3.2:8b")),
            ("openai/gpt-4o-mini", ("openrouter", "openai/gpt-4o-mini")),
            ("weird::thing", ("openrouter", "weird::thing")),
            ("x/y:free", ("openrouter", "x/y:free")),
        ];
        for (saved, (provider, model)) in cases {
            assert_eq!(
                decode_used(saved),
                (provider.to_owned(), model.to_owned()),
                "{saved}"
            );
        }
    }

    #[test]
    fn errors_name_the_service() {
        let ollama = Provider::by_id("ollama").unwrap();
        let text = explain(&Error::NoConnection, &ollama);
        assert!(text.contains("Ollama on this PC is not running"), "{text}");
        let openai = Provider::by_id("openai").unwrap();
        assert!(explain(&Error::BadKey, &openai).starts_with("OpenAI rejected the API key"));
        assert!(
            explain(&Error::OutOfCredit, &Provider::openrouter()).contains("OpenRouter account")
        );
        assert!(explain(&Error::NoConnection, &openai).contains("internet connection"));
    }
}
