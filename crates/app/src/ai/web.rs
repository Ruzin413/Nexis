//! Whether the model may search the web, as the user keeps it.

use ed_ai_client::serde_json::json;
use ed_ai_client::{MOST_SEARCHES, Provider, USUAL_SEARCHES, WebSearch, web_offer};
use ed_store::Store;
use ed_ui::ai_web::WebState;

const CHOSEN: &str = "ai.web";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chosen {
    /// For chats where the user says nothing else.
    pub on: bool,
    pub thorough: bool,
    pub most: u32,
}

impl Default for Chosen {
    fn default() -> Self {
        Self {
            on: false,
            thorough: false,
            most: USUAL_SEARCHES,
        }
    }
}

pub fn chosen(store: &Store) -> Chosen {
    let kept = store.get_setting(CHOSEN).ok().flatten().unwrap_or_default();
    let most = kept["most"].as_u64().and_then(|n| u32::try_from(n).ok());
    Chosen {
        on: kept["on"].as_bool().unwrap_or(false),
        thorough: kept["thorough"].as_bool().unwrap_or(false),
        most: most.unwrap_or(USUAL_SEARCHES).clamp(1, MOST_SEARCHES),
    }
}

pub fn choose(store: &mut Store, chosen: Chosen) -> Result<(), String> {
    let kept = json!({"on": chosen.on, "thorough": chosen.thorough,
                      "most": chosen.most.clamp(1, MOST_SEARCHES)});
    let kept = store.set_setting(CHOSEN, &kept);
    kept.map_err(|e| format!("The choice could not be saved: {e}"))
}

/// What a request may do: nothing unless it is on here and the service can.
/// `here` is what the user said in this chat.
pub fn for_request(store: &Store, provider: &Provider, here: Option<bool>) -> Option<WebSearch> {
    let chosen = chosen(store);
    let on = here.unwrap_or(chosen.on) && web_offer(provider).is_ok();
    on.then_some(WebSearch {
        thorough: chosen.thorough,
        most: chosen.most,
    })
}

/// What the chat and the settings show.
pub fn state(store: &Store, provider: &Provider, here: Option<bool>) -> WebState {
    let chosen = chosen(store);
    let offer = web_offer(provider);
    let price = |dollars: f64| super::settings::dollars(dollars);
    WebState {
        service: provider.name.clone().into(),
        on: chosen.on,
        here: here.unwrap_or(chosen.on) && offer.is_ok(),
        thorough: chosen.thorough,
        most: chosen.most,
        limit: MOST_SEARCHES,
        missing: offer.err().map(Into::into),
        cost: offer.ok().map(|o| {
            let one = if chosen.thorough { o.thorough } else { o.fast };
            let all = price(one * f64::from(chosen.most));
            let more = match o.has_depth {
                true => "",
                false => " It may search once more to finish an answer.",
            };
            format!(
                "One search costs about {}, so a question at most about {all}, besides the words of the model.{more}",
                price(one)
            )
            .into()
        }),
        has_depth: offer.is_ok_and(|o| o.has_depth),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_off_until_the_user_says_so_and_only_where_it_works() {
        let mut store = Store::in_memory().unwrap();
        let (router, openai) = (Provider::openrouter(), Provider::by_id("openai").unwrap());
        assert_eq!(for_request(&store, &router, None), None);
        let once = for_request(&store, &router, Some(true)).unwrap();
        assert_eq!((once.thorough, once.most), (false, 5));
        let mine = Chosen {
            on: true,
            thorough: true,
            most: 3,
        };
        choose(&mut store, mine).unwrap();
        assert_eq!(chosen(&store), mine);
        assert_eq!(for_request(&store, &router, None).unwrap().most, 3);
        assert_eq!(for_request(&store, &router, Some(false)), None);
        assert_eq!(for_request(&store, &openai, Some(true)), None);
        let s = state(&store, &openai, None);
        assert!(!s.here && s.missing.is_some() && s.cost.is_none());
        choose(&mut store, Chosen { most: 900, ..mine }).unwrap();
        assert_eq!(chosen(&store).most, MOST_SEARCHES);
    }
}
