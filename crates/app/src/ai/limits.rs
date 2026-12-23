//! What one question may cost and how long an answer may get, as the user
//! keeps it, and the prices of the models they chose.

use ed_ai_client::serde_json::json;
use ed_ai_client::{DEFAULT_ANSWER_TOKENS, ModelInfo, Money};
use ed_store::Store;

const LIMITS: &str = "ai.limits";
/// For each service the chosen model with its prices for a token.
const PRICES: &str = "ai.prices";
/// Dollars for one question at first.
const USUAL_MONEY: f64 = 0.05;
const MOST_MONEY: f64 = 100.0;
const LEAST_TOKENS: u32 = 500;
const MOST_TOKENS: u32 = 200_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// Dollars for one question.
    pub money: f64,
    /// Tokens of one answer, thinking included.
    pub answer: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            money: USUAL_MONEY,
            answer: DEFAULT_ANSWER_TOKENS,
        }
    }
}

pub fn chosen(store: &Store) -> Limits {
    let kept = store.get_setting(LIMITS).ok().flatten().unwrap_or_default();
    let money = kept["money"].as_f64().filter(|m| fine(*m));
    let answer = kept["answer"].as_u64().and_then(|n| u32::try_from(n).ok());
    Limits {
        money: money.unwrap_or(USUAL_MONEY),
        answer: answer
            .unwrap_or(DEFAULT_ANSWER_TOKENS)
            .clamp(LEAST_TOKENS, MOST_TOKENS),
    }
}

fn fine(money: f64) -> bool {
    money.is_finite() && money > 0.0 && money <= MOST_MONEY
}

/// Keeps the limits as they were typed, or says what is wrong.
pub fn choose(store: &mut Store, money: &str, answer: &str) -> Result<(), String> {
    let money = money.trim().trim_start_matches('$').replace(',', ".");
    let money = money.trim().parse::<f64>().ok().filter(|m| fine(*m));
    let money = money.ok_or("Type the dollars for one question, such as 0.05.")?;
    let answer = answer.replace([',', ' ', '.'], "").parse::<u32>().ok();
    let answer = answer.filter(|n| (LEAST_TOKENS..=MOST_TOKENS).contains(n));
    let answer = answer.ok_or("Type the longest answer in tokens, from 500 to 200,000.")?;
    let kept = store.set_setting(LIMITS, &json!({"money": money, "answer": answer}));
    kept.map_err(|e| format!("The limits could not be saved: {e}"))
}

/// Remembers what the chosen model of a service takes.
pub fn note_price(store: &mut Store, service: &str, model: &ModelInfo) {
    let kept = store.get_setting(PRICES).ok().flatten();
    let mut all = kept.filter(|k| k.is_object()).unwrap_or_else(|| json!({}));
    let new = json!([model.id, model.prompt_price, model.completion_price]);
    if all[service] != new {
        all[service] = new;
        let _ = store.set_setting(PRICES, &all);
    }
}

/// Whether the prices of this model were looked up, found or not.
pub fn is_known(store: &Store, service: &str, model: &str) -> bool {
    let kept = store.get_setting(PRICES).ok().flatten().unwrap_or_default();
    kept[service][0].as_str() == Some(model)
}

/// The limit for a question to this model. Without its prices only what the
/// service reports counts, between two steps.
pub fn money(store: &Store, service: &str, model: &str) -> Money {
    let kept = store.get_setting(PRICES).ok().flatten().unwrap_or_default();
    let kept = &kept[service];
    let known = kept[0].as_str() == Some(model);
    let price = |i: usize| {
        let price = kept[i].as_f64().filter(|_| known)?;
        (price.is_finite() && price >= 0.0).then_some(price)
    };
    Money {
        limit: chosen(store).money,
        prompt: price(1),
        completion: price(2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_are_kept_and_wrong_ones_explained() {
        let mut store = Store::in_memory().unwrap();
        assert_eq!(chosen(&store), Limits::default());
        choose(&mut store, " $0,20 ", "8,000").unwrap();
        let mine = Limits {
            money: 0.2,
            answer: 8_000,
        };
        assert_eq!(chosen(&store), mine);
        for (money, answer) in [
            ("0", "8000"),
            ("-1", "8000"),
            ("NaN", "8000"),
            ("1", "5"),
            ("1", "x"),
        ] {
            assert!(
                choose(&mut store, money, answer).is_err(),
                "{money} {answer}"
            );
        }
        assert_eq!(chosen(&store), mine);
    }

    #[test]
    fn a_price_counts_only_for_its_model() {
        let mut store = Store::in_memory().unwrap();
        let model = ModelInfo {
            prompt_price: Some(1e-7),
            completion_price: Some(2.4e-7),
            ..ModelInfo::bare("a/b")
        };
        note_price(&mut store, "openrouter", &model);
        let looked_up = |s: &Store, id| is_known(s, "openrouter", id);
        assert!(looked_up(&store, "a/b") && !looked_up(&store, "c"));
        let known = money(&store, "openrouter", "a/b");
        assert_eq!((known.prompt, known.completion), (Some(1e-7), Some(2.4e-7)));
        assert_eq!(known.limit, 0.05);
        assert_eq!(money(&store, "openrouter", "c").completion, None);
        assert_eq!(money(&store, "openai", "a/b").prompt, None);
    }
}
