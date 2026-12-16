//! AI settings kept in the app's data store, and how models are listed.
//! The API key is never here: see [`super::keys`].

use std::path::PathBuf;

use ed_ai_client::ModelInfo;
use ed_store::Store;
use ed_ui::chat::ModelRow;

/// The chosen model's id, such as `openai/gpt-4o-mini`.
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

pub fn model(store: &Store) -> Option<String> {
    store
        .get_setting(MODEL)
        .ok()
        .flatten()
        .and_then(|v| v.as_str().map(str::to_owned))
        .filter(|m| !m.trim().is_empty())
}

pub fn set_model(store: &mut Store, id: &str) -> Result<(), String> {
    store
        .set_setting(MODEL, &id.to_owned().into())
        .map_err(|e| format!("The model could not be saved: {e}"))
}

/// Rows for the settings view, in the server's order.
pub fn model_rows(models: &[ModelInfo]) -> Vec<ModelRow> {
    models
        .iter()
        .map(|m| ModelRow {
            id: m.id.clone().into(),
            name: m.name.clone().into(),
            price: price_text(m).into(),
            free: m.is_free(),
        })
        .collect()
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
            id: id.into(),
            name: id.into(),
            context_length: None,
            prompt_price: prompt,
            completion_price: completion,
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
    fn the_model_is_kept_in_the_store() {
        let mut store = Store::in_memory().unwrap();
        assert_eq!(super::model(&store), None);
        set_model(&mut store, "openai/gpt-4o").unwrap();
        assert_eq!(super::model(&store).as_deref(), Some("openai/gpt-4o"));
    }
}
