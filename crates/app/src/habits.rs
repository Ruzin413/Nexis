//! Keeps how the window is set up and what was used last, so that the next
//! start has them: see [`ed_ui::habits`].

use ed_ai_client::serde_json::{Value, json};
use ed_store::Store;
use ed_ui::habits::Habits;
use ed_ui::{colors, fonts, habits, symbols};
use gpui::{App, SharedString};

const KEY: &str = "app.habits";

/// More than any of the lists shows.
const MOST: usize = 20;

#[derive(Clone, Default, PartialEq)]
pub struct Kept {
    habits: Habits,
    colors: colors::Recent,
    fonts: fonts::Recent,
    symbols: symbols::Recent,
    /// Functions of the spreadsheet.
    functions: Vec<SharedString>,
}

impl Kept {
    /// As it is in the app now.
    pub fn now(cx: &App) -> Self {
        Self {
            habits: habits::habits(cx),
            colors: cx.try_global().cloned().unwrap_or_default(),
            fonts: cx.try_global().cloned().unwrap_or_default(),
            symbols: cx.try_global().cloned().unwrap_or_default(),
            functions: ed_grid::chosen_functions()
                .into_iter()
                .map(Into::into)
                .collect(),
        }
    }

    pub fn put_into_effect(self, cx: &mut App) {
        cx.set_global(self.habits);
        cx.set_global(self.colors);
        cx.set_global(self.fonts);
        cx.set_global(self.symbols);
        ed_grid::remember_functions(self.functions.iter().map(|f| f.as_ref()));
    }

    /// Anything odd in what was saved is left out.
    pub fn load(store: &Store) -> Self {
        let saved = store.get_setting(KEY).ok().flatten().unwrap_or(Value::Null);
        let list = |name: &str| {
            let list = saved[name].as_array().map(Vec::as_slice);
            list.unwrap_or_default().iter().take(MOST)
        };
        let words = |name: &str, longest: usize| -> Vec<SharedString> {
            list(name)
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty() && s.len() <= longest && !s.contains(char::is_control))
                .map(|s| s.to_owned().into())
                .collect()
        };
        Self {
            habits: Habits {
                ribbon_folded: saved["ribbon_folded"].as_bool().unwrap_or(false),
                side_width: saved["side_width"]
                    .as_f64()
                    .map(|w| w as f32)
                    .filter(|w| (200.0..=1000.0).contains(w))
                    .unwrap_or(Habits::default().side_width),
            },
            colors: colors::Recent(
                list("colors")
                    .filter_map(Value::as_u64)
                    .filter(|c| *c <= 0xff_ffff)
                    .map(|c| c as u32)
                    .collect(),
            ),
            fonts: fonts::Recent(words("fonts", 100)),
            symbols: symbols::Recent(words("symbols", 32)),
            functions: words("functions", 40),
        }
    }

    /// Not told when it fails: nobody misses it before the next start.
    pub fn save(&self, store: &mut Store) {
        let words =
            |list: &[SharedString]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
        let value = json!({
            "ribbon_folded": self.habits.ribbon_folded,
            "side_width": self.habits.side_width,
            "colors": self.colors.0,
            "fonts": words(&self.fonts.0),
            "symbols": words(&self.symbols.0),
            "functions": words(&self.functions),
        });
        let _ = store.set_setting(KEY, &value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_used_last_is_there_after_a_start() {
        let mut store = Store::in_memory().unwrap();
        assert!(Kept::load(&store) == Kept::default());
        let kept = Kept {
            habits: Habits {
                ribbon_folded: true,
                side_width: 420.5,
            },
            colors: colors::Recent(vec![0x123456, 0]),
            fonts: fonts::Recent(vec!["Kokila".into()]),
            symbols: symbols::Recent(vec!["रु".into(), "→".into()]),
            functions: vec!["VLOOKUP".into(), "SUM".into()],
        };
        kept.save(&mut store);
        assert!(Kept::load(&store) == kept);
    }

    #[test]
    fn odd_values_are_left_out() {
        let mut store = Store::in_memory().unwrap();
        let odd = json!({"ribbon_folded": "yes", "side_width": -4,
            "colors": [1, "x", 99_999_999_999u64], "fonts": {"a": 1},
            "symbols": ["", "a\u{0}b", "✓"]});
        store.set_setting(KEY, &odd).unwrap();
        let kept = Kept::load(&store);
        assert_eq!(kept.habits, Habits::default());
        assert_eq!(kept.colors.0, [1]);
        assert!(kept.fonts.0.is_empty());
        assert_eq!(kept.symbols.0, ["✓"]);
    }
}
