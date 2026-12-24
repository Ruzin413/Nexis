//! Who runs the model, at services that pass requests on to several
//! companies.
//!
//! What a service offers here is data in its preset: which wishes it takes,
//! how they travel with a request, and where it lists the companies. Another
//! such service needs an entry like those below and no code. All three were
//! checked against their documentation on 2026-12-23. Service tiers do not
//! count: they change the price, not the company.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::config::Config;
use crate::error::{Error, NoRunner, redact};
use crate::price::Price;

/// Most companies read for one model.
pub(crate) const MAX_RUNNERS: usize = 100;
/// Longest name or id of a company, in characters.
const MAX_NAME: usize = 80;

/// What one wants of the company that runs the model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Wish {
    /// The service decides.
    #[default]
    Automatic,
    Cheapest,
    /// The most words a second.
    Fastest,
    /// The shortest wait for the first word.
    Quickest,
    /// The companies in [`RunnerChoice::used`] and [`RunnerChoice::never`].
    Own,
}

/// A company as it was chosen. The name is kept to show it when the service
/// no longer lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Runner {
    pub id: String,
    pub name: String,
}

/// The user's choice for one model. What the service does not offer is not
/// sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunnerChoice {
    pub wish: Wish,
    /// In the order they are asked.
    pub used: Vec<Runner>,
    pub never: Vec<Runner>,
    /// When none of `used` can answer, the service may ask another one.
    pub others: bool,
    /// Only companies that keep nothing of what is sent.
    pub keep_nothing: bool,
}

impl Default for RunnerChoice {
    fn default() -> Self {
        Self {
            wish: Wish::Automatic,
            used: Vec::new(),
            never: Vec::new(),
            others: true,
            keep_nothing: false,
        }
    }
}

/// A company that runs a model, with what the service says of it.
#[derive(Debug, Clone, PartialEq)]
pub struct RunnerOffer {
    /// What a request calls it.
    pub id: String,
    pub name: String,
    /// US dollars per token.
    pub prompt_price: Option<f64>,
    pub completion_price: Option<f64>,
    /// Tokens a second.
    pub speed: Option<f64>,
    /// Seconds until the first token.
    pub start: Option<f64>,
    /// Percent of the last day.
    pub uptime: Option<f64>,
    /// Bits of the model's numbers: 16, 8, 4.
    pub bits: Option<u32>,
    /// Keeps nothing of what is sent.
    pub keeps_nothing: Option<bool>,
}

/// What a service lets one choose. Kept in its preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Routing {
    /// The service's word for each wish, if it takes it.
    pub cheapest: Option<&'static str>,
    pub fastest: Option<&'static str>,
    pub quickest: Option<&'static str>,
    pub travels: Travels,
    pub list: RunnerList,
    /// Where an answer names the company that ran it: JSON pointers into a
    /// streamed chunk or a whole answer.
    pub told_in: &'static [&'static str],
    /// What to know before asking for companies that keep nothing.
    pub keep_nothing_note: Option<&'static str>,
}

/// How the choice travels with a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Travels {
    Fields(Fields),
    /// After the model's id: `model:cheapest`, `model:company`. So there is
    /// one company at most, and none takes over for it.
    ModelSuffix,
}

/// Fields of an object in the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fields {
    /// The names that lead to the object.
    pub path: &'static [&'static str],
    /// Sent with every request.
    pub always: &'static [(&'static str, Plain)],
    /// Sent unless [`Config::deny_data_collection`] is off.
    pub private: &'static [(&'static str, Plain)],
    /// Sent when it is off.
    pub shared: &'static [(&'static str, Plain)],
    pub sort: &'static str,
    pub order: &'static str,
    pub stay: Stay,
    pub never: Option<&'static str>,
    pub keep_nothing: Option<&'static str>,
    /// An object with the most to pay for a million tokens of each kind.
    pub most: Option<&'static str>,
}

/// How a request says that no other company may take over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stay {
    /// This field is false.
    Off(&'static str),
    /// This field lists the companies once more.
    List(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plain {
    Yes,
    Text(&'static str),
}

impl Plain {
    fn value(self) -> Value {
        match self {
            Plain::Yes => Value::Bool(true),
            Plain::Text(text) => text.into(),
        }
    }
}

/// Where the companies of a model are listed, and where each entry says
/// what: JSON pointers, empty where the service does not say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunnerList {
    pub place: ListPlace,
    pub id: &'static str,
    pub name: &'static str,
    pub prompt_price: &'static str,
    pub completion_price: &'static str,
    /// The prices are for so many tokens.
    pub price_for: u32,
    pub speed: &'static str,
    /// In milliseconds.
    pub start: &'static str,
    pub uptime: &'static str,
    pub precision: &'static str,
    pub keeps_nothing: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListPlace {
    /// `GET {base}/models/{model}/endpoints`,
    /// `{"data": {"endpoints": [...]}}`.
    Endpoints,
    /// `GET {base}/models`, in the model's entry under this name.
    ModelList(&'static str),
}

/// openrouter.ai/docs/guides/routing/provider-selection
pub(crate) const OPENROUTER: Routing = Routing {
    cheapest: Some("price"),
    fastest: Some("throughput"),
    quickest: Some("latency"),
    travels: Travels::Fields(Fields {
        path: &["provider"],
        always: &[("require_parameters", Plain::Yes)],
        private: &[("data_collection", Plain::Text("deny"))],
        shared: &[("data_collection", Plain::Text("allow"))],
        sort: "sort",
        order: "order",
        stay: Stay::Off("allow_fallbacks"),
        never: Some("ignore"),
        keep_nothing: Some("zdr"),
        most: Some("max_price"),
    }),
    // Speed and latency come only with a key.
    list: RunnerList {
        place: ListPlace::Endpoints,
        id: "/tag",
        name: "/provider_name",
        prompt_price: "/pricing/prompt",
        completion_price: "/pricing/completion",
        price_for: 1,
        speed: "/throughput_last_30m/p50",
        start: "/latency_last_30m/p50",
        uptime: "/uptime_last_1d",
        precision: "/quantization",
        keeps_nothing: "",
    },
    told_in: &["/provider"],
    keep_nothing_note: Some(
        "Google may still keep what its safety checks flag, for up to 90 days, unless the privacy settings of your OpenRouter account say \u{201c}ZDR only\u{201d}.",
    ),
};

/// huggingface.co/docs/inference-providers/routing
pub(crate) const HUGGING_FACE: Routing = Routing {
    cheapest: Some("cheapest"),
    fastest: Some("fastest"),
    quickest: None,
    travels: Travels::ModelSuffix,
    list: RunnerList {
        place: ListPlace::ModelList("providers"),
        id: "/provider",
        name: "/provider_name",
        prompt_price: "/pricing/input",
        completion_price: "/pricing/output",
        price_for: 1_000_000,
        speed: "/throughput",
        start: "/first_token_latency_ms",
        uptime: "/uptime_last_day_percent",
        precision: "/quantization",
        keeps_nothing: "",
    },
    // Not documented; OpenRouter, which it passes requests to, says it so.
    told_in: &["/provider"],
    keep_nothing_note: None,
};

/// vercel.com/docs/ai-gateway/models-and-providers/provider-filtering-and-ordering
pub(crate) const VERCEL: Routing = Routing {
    cheapest: Some("cost"),
    fastest: Some("tps"),
    quickest: Some("ttft"),
    travels: Travels::Fields(Fields {
        path: &["providerOptions", "gateway"],
        always: &[],
        private: &[("disallowPromptTraining", Plain::Yes)],
        shared: &[],
        sort: "sort",
        order: "order",
        stay: Stay::List("only"),
        never: None,
        keep_nothing: Some("zeroDataRetention"),
        most: None,
    }),
    list: RunnerList {
        place: ListPlace::Endpoints,
        id: "/provider_name",
        name: "/provider_name",
        prompt_price: "/pricing/prompt",
        completion_price: "/pricing/completion",
        price_for: 1,
        speed: "/throughput_last_1h/p50",
        start: "/latency_last_1h/p50",
        uptime: "/uptime_last_1d",
        precision: "/quantization",
        keeps_nothing: "/has_zdr",
    },
    // The documentation shows `gateway.routing` and names the object
    // differently from page to page.
    told_in: &[
        "/choices/0/delta/provider_metadata/gateway/routing/finalProvider",
        "/choices/0/message/provider_metadata/gateway/routing/finalProvider",
        "/providerMetadata/gateway/routing/finalProvider",
        "/provider_metadata/gateway/routing/finalProvider",
    ],
    keep_nothing_note: Some("Vercel allows this only to accounts that pay or have bought credit."),
};

impl Routing {
    /// The wishes the service takes, the usual one first.
    pub fn wishes(&self) -> Vec<Wish> {
        [
            (Wish::Automatic, true),
            (Wish::Cheapest, self.cheapest.is_some()),
            (Wish::Fastest, self.fastest.is_some()),
            (Wish::Quickest, self.quickest.is_some()),
            (Wish::Own, true),
        ]
        .into_iter()
        .filter_map(|(wish, offered)| offered.then_some(wish))
        .collect()
    }

    fn fields(&self) -> Option<&Fields> {
        match &self.travels {
            Travels::Fields(fields) => Some(fields),
            Travels::ModelSuffix => None,
        }
    }

    /// Several companies can be used, in an order, and others may take over.
    /// Otherwise it is one company, alone.
    pub fn takes_several(&self) -> bool {
        self.fields().is_some()
    }

    /// Companies can be marked as never used.
    pub fn takes_never(&self) -> bool {
        self.fields().is_some_and(|f| f.never.is_some())
    }

    pub fn takes_keep_nothing(&self) -> bool {
        self.fields().is_some_and(|f| f.keep_nothing.is_some())
    }

    pub(crate) fn takes_most(&self) -> bool {
        self.fields().is_some_and(|f| f.most.is_some())
    }

    fn word(&self, wish: Wish) -> Option<&'static str> {
        match wish {
            Wish::Cheapest => self.cheapest,
            Wish::Fastest => self.fastest,
            Wish::Quickest => self.quickest,
            Wish::Automatic | Wish::Own => None,
        }
    }
}

/// The model's id as the request says it.
pub(crate) fn model_name(config: &Config) -> String {
    let model = config.model.trim();
    let choice = &config.runners;
    let suffix = match &config.provider.routing {
        // A suffix the user typed stays.
        Some(r) if r.travels == Travels::ModelSuffix && !model.contains(':') => match choice.wish {
            Wish::Own => choice.used.first().map(|c| c.id.as_str()),
            wish => r.word(wish),
        },
        _ => None,
    };
    match suffix {
        Some(suffix) => format!("{model}:{suffix}"),
        None => model.to_owned(),
    }
}

/// The fields a request gets for the choice, for privacy and for the most
/// a company may take.
pub(crate) fn request_fields(config: &Config, most: Option<Price>) -> Map<String, Value> {
    let routing = config.provider.routing.as_ref();
    let Some((routing, fields)) = routing.and_then(|r| Some((r, r.fields()?))) else {
        return Map::new();
    };
    let choice = &config.runners;
    let ids = |list: &[Runner]| -> Value { list.iter().map(|c| c.id.as_str()).collect() };
    let privacy = if config.deny_data_collection {
        fields.private
    } else {
        fields.shared
    };
    let mut object: Map<String, Value> = fields
        .always
        .iter()
        .chain(privacy)
        .map(|(name, plain)| ((*name).to_owned(), plain.value()))
        .collect();
    let mut set = |name: &str, value: Value| object.insert(name.to_owned(), value);
    if let Some(word) = routing.word(choice.wish) {
        set(fields.sort, word.into());
    }
    if choice.wish == Wish::Own {
        if !choice.used.is_empty() {
            set(fields.order, ids(&choice.used));
            match fields.stay {
                _ if choice.others => None,
                Stay::Off(name) => set(name, false.into()),
                Stay::List(name) => set(name, ids(&choice.used)),
            };
        }
        if let Some(name) = fields.never.filter(|_| !choice.never.is_empty()) {
            set(name, ids(&choice.never));
        }
    }
    if let Some(name) = fields.keep_nothing.filter(|_| choice.keep_nothing) {
        set(name, true.into());
    }
    if let Some((name, most)) = fields.most.zip(most) {
        // Rounded up, or the dearest company allowed would be left out.
        let million = |p: f64| (p * 1e12 - 1e-3).ceil() / 1e6;
        let most = json!({
            "prompt": million(most.prompt),
            "completion": million(most.completion),
        });
        set(name, most);
    }
    if object.is_empty() {
        return object;
    }
    let mut names = fields.path.iter().rev();
    let last = names.next().copied().unwrap_or_default();
    let mut whole = Map::from_iter([(last.to_owned(), Value::Object(object))]);
    for name in names {
        whole = Map::from_iter([((*name).to_owned(), Value::Object(whole))]);
    }
    whole
}

/// Where the companies that run the chosen model are read.
pub(crate) fn list_url(config: &Config, list: &RunnerList) -> String {
    match list.place {
        ListPlace::ModelList(_) => config.provider.models_url(),
        ListPlace::Endpoints => {
            let parts: Vec<String> = config
                .model
                .trim()
                .split('/')
                .map(crate::client::query_escape)
                .collect();
            format!(
                "{}/models/{}/endpoints",
                config.provider.base_url,
                parts.join("/")
            )
        }
    }
}

/// Text from outside, fit to be shown in a line.
fn clean(text: &str) -> Option<String> {
    let text: String = text
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    (!text.is_empty()).then_some(text)
}

/// Reads the companies that run `model`. Entries that cannot be asked for
/// are skipped; every other field may be missing.
pub(crate) fn parse_runners(
    body: &[u8],
    model: &str,
    list: &RunnerList,
) -> Result<Vec<RunnerOffer>, Error> {
    let bad = |message: &str| Error::InvalidResponse {
        message: message.to_owned(),
    };
    let value: Value = serde_json::from_slice(body)
        .map_err(|_| bad("The list of companies could not be read."))?;
    let entries = match list.place {
        ListPlace::Endpoints => value.pointer("/data/endpoints"),
        ListPlace::ModelList(name) => value
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| bad("The server's answer has no model list."))?
            .iter()
            .find(|entry| entry.get("id").and_then(Value::as_str) == Some(model.trim()))
            .and_then(|entry| entry.get(name)),
    };
    let entries = entries
        .and_then(Value::as_array)
        .ok_or_else(|| bad("The answer names no companies for this model."))?;
    let mut offers: Vec<RunnerOffer> = Vec::new();
    for entry in entries {
        if offers.len() == MAX_RUNNERS {
            break;
        }
        if let Some(offer) = offer(entry, list)
            && offers.iter().all(|o| o.id != offer.id)
        {
            offers.push(offer);
        }
    }
    Ok(offers)
}

fn offer(entry: &Value, list: &RunnerList) -> Option<RunnerOffer> {
    let at = |pointer: &str| {
        (!pointer.is_empty())
            .then(|| entry.pointer(pointer))
            .flatten()
    };
    let text = |pointer: &str| at(pointer).and_then(Value::as_str);
    let number = |pointer: &str| {
        let number = match at(pointer)? {
            Value::Number(n) => n.as_f64()?,
            Value::String(s) => s.trim().parse().ok()?,
            _ => return None,
        };
        (number.is_finite() && number >= 0.0).then_some(number)
    };
    // It goes back into requests, so nothing but the letters ids have.
    let id = text(list.id).filter(|id| {
        (1..=MAX_NAME).contains(&id.len())
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b))
    })?;
    if text("/status") == Some("error") {
        return None;
    }
    let price = |pointer: &str| number(pointer).map(|p| p / f64::from(list.price_for));
    Some(RunnerOffer {
        id: id.to_owned(),
        name: text(list.name).and_then(clean).unwrap_or(id.to_owned()),
        prompt_price: price(list.prompt_price),
        completion_price: price(list.completion_price),
        speed: number(list.speed),
        start: number(list.start).map(|ms| ms / 1000.0),
        uptime: number(list.uptime).filter(|percent| *percent <= 100.0),
        bits: text(list.precision).and_then(bits),
        keeps_nothing: at(list.keeps_nothing).and_then(Value::as_bool),
    })
}

/// 4 for "fp4", "int4" and "mxfp4", 16 for "bf16".
fn bits(precision: &str) -> Option<u32> {
    let digits = precision.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    digits.parse().ok().filter(|n| (1..=64).contains(n))
}

/// The company that ran an answer, if this piece of it says so.
pub(crate) fn told(answer: &Value, places: &[&str]) -> Option<String> {
    places
        .iter()
        .find_map(|place| answer.pointer(place)?.as_str())
        .and_then(clean)
}

/// What OpenRouter says when its rules leave no company:
/// `...removed during routing: Filter by Data Policy removed a/fp4, b;
/// Filter by Fallback removed c.`
pub(crate) const STEPS: &str = "removed during routing";

/// The companies that the steps with one of these words in their name
/// removed. `message` is in small letters.
fn removed_by<'a>(message: &'a str, words: &[&str]) -> Vec<&'a str> {
    let steps = message.split_once(STEPS).map_or("", |(_, steps)| steps);
    steps
        .split(';')
        .filter_map(|step| step.split_once(" removed "))
        .filter(|(name, _)| words.iter().any(|w| name.contains(w)))
        .flat_map(|(_, ids)| ids.split([',', ' ']))
        .map(|id| id.trim_end_matches('.'))
        .filter(|id| !id.is_empty())
        .collect()
}

/// A refusal because the choice leaves no company says so. The words are
/// those of the services, which use the same status for other things.
pub(crate) fn no_runner(error: Error, config: &Config) -> Error {
    match (why_nobody(&error, config), error) {
        (Some(known), _) => known,
        // Kept whole until here, to be read above.
        (None, Error::NotFound { message }) => Error::NotFound {
            message: redact(&message, ""),
        },
        (None, error) => error,
    }
}

fn why_nobody(error: &Error, config: &Config) -> Option<Error> {
    let routing = config.provider.routing.as_ref()?;
    let choice = &config.runners;
    let own = choice.wish == Wish::Own;
    let alone = own && !choice.used.is_empty() && !(choice.others && routing.takes_several());
    let chosen = alone || (own && routing.takes_never() && !choice.never.is_empty());
    let nothing = routing.takes_keep_nothing() && choice.keep_nothing;
    let (message, status) = match error {
        Error::ModelUnavailable { status } if alone => {
            return Some(Error::NoRunner {
                why: NoRunner::Down,
                status: *status,
            });
        }
        Error::NotFound { message } => (message.to_lowercase(), 404),
        Error::BadRequest { message, status } => (message.to_lowercase(), *status),
        _ => return None,
    };
    let says = |words: &[&str]| words.iter().any(|w| message.contains(w));
    // Whether one of the chosen companies is among these.
    let mine = |ids: &[&str]| {
        choice.used.iter().any(|c| {
            let id = c.id.to_lowercase();
            ids.iter().any(|i| {
                i.strip_prefix(&id)
                    .is_some_and(|r| r.is_empty() || r.starts_with('/'))
            })
        })
    };
    let private = removed_by(&message, &["data policy", "zdr", "zero data"]);
    let unable = removed_by(&message, &["tool", "parameter"]);
    let nobody = says(&[
        "allowed providers",
        "no endpoints",
        "no providers",
        "providers have been ignored",
        "not supported by provider",
    ]);
    let why = if says(&[STEPS]) {
        if alone && mine(&private) && nothing {
            NoRunner::ChosenKeep
        } else if alone && mine(&unable) {
            NoRunner::Tools
        } else if !private.is_empty() && nothing && !alone {
            NoRunner::KeepNothing
        } else if !private.is_empty() && (!alone || mine(&private)) {
            return Some(Error::DataPolicy);
        } else if chosen {
            NoRunner::Chosen
        } else {
            return None;
        }
    } else if says(&["disallow prompt training"]) {
        return Some(Error::DataPolicy);
    } else if says(&["zero data retention", "zdr"]) {
        NoRunner::KeepNothing
    } else if nobody && chosen && says(&["tool", "function"]) {
        NoRunner::Tools
    } else if nobody && chosen {
        NoRunner::Chosen
    } else {
        return None;
    };
    Some(Error::NoRunner { why, status })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::provider::Provider;

    fn company(id: &str) -> Runner {
        Runner {
            id: id.into(),
            name: id.to_uppercase(),
        }
    }

    fn config(service: &str, choice: RunnerChoice) -> Config {
        Config {
            runners: choice,
            ..Config::for_provider(Provider::by_id(service).unwrap(), "maker/model")
        }
    }

    fn own(used: &[&str], never: &[&str], others: bool) -> RunnerChoice {
        RunnerChoice {
            wish: Wish::Own,
            used: used.iter().map(|id| company(id)).collect(),
            never: never.iter().map(|id| company(id)).collect(),
            others,
            keep_nothing: false,
        }
    }

    #[test]
    fn only_services_that_pass_requests_on_have_a_choice() {
        let with: Vec<String> = Provider::presets()
            .into_iter()
            .filter(|p| p.routing.is_some())
            .map(|p| p.id)
            .collect();
        assert_eq!(with, ["openrouter", "huggingface", "vercel"]);
        for id in with {
            let routing = Provider::by_id(&id).unwrap().routing.unwrap();
            assert_eq!(routing.wishes()[0], Wish::Automatic);
            assert_eq!(routing.wishes().last(), Some(&Wish::Own));
        }
        assert!(
            Provider::custom("c", "x", "https://x.example")
                .routing
                .is_none()
        );
        assert_eq!(HUGGING_FACE.wishes().len(), 4);
        assert!(!HUGGING_FACE.takes_several() && !HUGGING_FACE.takes_keep_nothing());
        assert!(!VERCEL.takes_never() && OPENROUTER.takes_never());
    }

    #[test]
    fn what_a_service_does_not_offer_is_not_sent() {
        let quickest = RunnerChoice {
            wish: Wish::Quickest,
            keep_nothing: true,
            ..Default::default()
        };
        let face = config("huggingface", quickest.clone());
        assert_eq!(model_name(&face), "maker/model");
        assert!(request_fields(&face, None).is_empty());
        let vercel = Value::Object(request_fields(
            &config("vercel", own(&["a"], &["b"], true)),
            None,
        ));
        assert_eq!(
            vercel,
            json!({"providerOptions": {"gateway": {
                "disallowPromptTraining": true, "order": ["a"]}}})
        );
        let openai = config("openai", quickest);
        assert!(request_fields(&openai, None).is_empty());
        assert_eq!(model_name(&openai), "maker/model");
        // The most a company may take, for a million tokens.
        let most = Price {
            prompt: 0.12e-6,
            completion: 0.48e-6,
        };
        let open = config("openrouter", RunnerChoice::default());
        let sent = request_fields(&open, Some(most));
        let want = json!({"prompt": 0.12, "completion": 0.48});
        assert_eq!(sent["provider"]["max_price"], want);
        let none = config("vercel", RunnerChoice::default());
        assert_eq!(
            request_fields(&none, Some(most)),
            request_fields(&none, None)
        );
        // Nothing to say, so no empty object.
        let mut shared = config("vercel", RunnerChoice::default());
        shared.deny_data_collection = false;
        assert!(request_fields(&shared, None).is_empty());
    }

    #[test]
    fn a_suffix_that_was_typed_stays() {
        let mut face = config("huggingface", own(&["novita"], &[], true));
        assert_eq!(model_name(&face), "maker/model:novita");
        face.model = "maker/model:groq".into();
        assert_eq!(model_name(&face), "maker/model:groq");
    }

    #[test]
    fn refusals_say_which_choice_left_nobody() {
        let not_found = |message: &str| Error::NotFound {
            message: message.into(),
        };
        let why = |error: Error, choice: RunnerChoice| match no_runner(
            error,
            &config("openrouter", choice),
        ) {
            Error::NoRunner { why, .. } => Some(why),
            _ => None,
        };
        // From openrouter.ai/docs/guides/routing/routers/router-metadata.
        let allowed = not_found(
            "No allowed providers are available for the selected model. Providers serving openai/gpt-4o-mini: openai, but your request's provider.only preference permits only: azure.",
        );
        assert_eq!(
            why(allowed.clone(), own(&["azure"], &[], false)),
            Some(NoRunner::Chosen)
        );
        // Without a choice of one's own it is about something else.
        assert_eq!(why(allowed, RunnerChoice::default()), None);
        assert_eq!(
            why(
                not_found("No endpoints found that support tool use."),
                own(&["a"], &[], false)
            ),
            Some(NoRunner::Tools)
        );
        assert_eq!(
            why(
                not_found("No endpoints found matching your data policy (Zero data retention)."),
                RunnerChoice {
                    keep_nothing: true,
                    ..Default::default()
                }
            ),
            Some(NoRunner::KeepNothing)
        );
        let down = Error::ModelUnavailable { status: 503 };
        assert_eq!(
            why(down.clone(), own(&["a"], &[], false)),
            Some(NoRunner::Down)
        );
        assert_eq!(why(down, own(&["a"], &[], true)), None);
        let unknown = not_found("maker/model is not a valid model ID");
        assert_eq!(why(unknown, own(&["a"], &[], false)), None);
        // From vercel.com/docs/ai-gateway/security-and-compliance/disallow-prompt-training.
        let training = Error::BadRequest {
            status: 400,
            message: "No providers that disallow prompt training available for model: example/model-name. Providers considered: provider-a, provider-b.".into(),
        };
        assert_eq!(
            no_runner(training, &config("vercel", RunnerChoice::default())),
            Error::DataPolicy
        );
    }

    /// The answer to a real request on 2026-12-23, with fewer companies.
    #[test]
    fn the_steps_of_a_refusal_are_read() {
        let real = "No endpoints found for deepseek/deepseek-v4.1-flash-1214. Every candidate endpoint was removed during routing: Filter by Tier Endpoint Rows removed fireworks/ultrafast (Excluded tier endpoint rows the request did not opt into); Filter by Data Policy removed hyperbolic/fp4, siliconflow/fp8, deepseek; Filter by Fallback removed ornn/fp8, relace/prime, wafer/us.";
        assert_eq!(
            removed_by(&real.to_lowercase(), &["data policy"]),
            ["hyperbolic/fp4", "siliconflow/fp8", "deepseek"]
        );
        let ask = |choice: RunnerChoice| {
            let error = Error::NotFound {
                message: real.into(),
            };
            no_runner(error, &config("openrouter", choice))
        };
        let kept = |choice: RunnerChoice| RunnerChoice {
            keep_nothing: true,
            ..choice
        };
        let nobody = |why| Error::NoRunner { why, status: 404 };
        // It keeps what is sent, which the user does not want.
        let choice = kept(own(&["hyperbolic/fp4"], &[], false));
        assert_eq!(ask(choice), nobody(NoRunner::ChosenKeep));
        assert_eq!(
            ask(kept(own(&["hyperbolic"], &[], false))),
            nobody(NoRunner::ChosenKeep)
        );
        // It learns from what is sent.
        assert_eq!(ask(own(&["deepseek"], &[], false)), Error::DataPolicy);
        // It is gone, whatever happened to the others.
        assert_eq!(
            ask(kept(own(&["deep"], &[], false))),
            nobody(NoRunner::Chosen)
        );
        assert_eq!(ask(own(&["gone"], &[], false)), nobody(NoRunner::Chosen));
        // Nobody was chosen, so the rule itself leaves none.
        assert_eq!(
            ask(kept(RunnerChoice::default())),
            nobody(NoRunner::KeepNothing)
        );
        assert_eq!(ask(RunnerChoice::default()), Error::DataPolicy);
        // Without the rule in it, it stays an unknown error, and short.
        let long = format!(
            "Every one was removed during routing: Filter by X removed {}",
            "a, ".repeat(900)
        );
        let error = no_runner(
            Error::NotFound { message: long },
            &config("openrouter", RunnerChoice::default()),
        );
        let Error::NotFound { message } = error else {
            panic!("{error:?}")
        };
        assert_eq!(message.chars().count(), 501);
    }

    #[test]
    fn precision_in_bits() {
        let cases = [
            ("fp4", Some(4)),
            ("mxfp4", Some(4)),
            ("bf16", Some(16)),
            ("int8", Some(8)),
            ("unknown", None),
            ("fp99999999999", None),
            ("", None),
        ];
        for (text, want) in cases {
            assert_eq!(bits(text), want, "{text}");
        }
    }

    #[test]
    fn long_and_odd_lists_are_cut_to_what_can_be_used() {
        let entry = |tag: Value| json!({"tag": tag, "provider_name": "x\n".repeat(200)});
        let mut entries = vec![
            entry(json!("bad id\r\n")),
            entry(json!("a".repeat(81))),
            entry(json!("")),
            entry(json!(7)),
            json!("no object"),
            entry(json!("same")),
            entry(json!("same")),
        ];
        entries.extend((0..500).map(|i| entry(json!(format!("c{i}")))));
        let body = json!({"data": {"endpoints": entries}}).to_string();
        let offers = parse_runners(body.as_bytes(), "", &OPENROUTER.list).unwrap();
        assert_eq!(offers.len(), MAX_RUNNERS);
        assert_eq!(
            (offers[0].id.as_str(), offers[1].id.as_str()),
            ("same", "c0")
        );
        assert_eq!(offers[0].name, "x".repeat(MAX_NAME));
    }

    fn any_json() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::from),
            any::<f64>().prop_map(Value::from),
            any::<i64>().prop_map(Value::from),
            "\\PC{0,12}".prop_map(Value::from),
            "-?[0-9.e]{0,8}".prop_map(Value::from),
        ];
        let name = prop::sample::select(vec![
            "data",
            "endpoints",
            "providers",
            "id",
            "tag",
            "provider",
            "provider_name",
            "pricing",
            "prompt",
            "input",
            "quantization",
            "status",
            "uptime_last_1d",
            "throughput_last_30m",
            "p50",
            "has_zdr",
        ]);
        leaf.prop_recursive(5, 60, 6, move |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..5).prop_map(Value::from),
                prop::collection::vec((name.clone(), inner), 0..7).prop_map(|fields| {
                    fields.into_iter().map(|(n, v)| (n.to_owned(), v)).collect()
                }),
            ]
        })
    }

    fn check_all(body: &[u8]) -> Result<(), TestCaseError> {
        for routing in [OPENROUTER, HUGGING_FACE, VERCEL] {
            let Ok(offers) = parse_runners(body, "m", &routing.list) else {
                continue;
            };
            prop_assert!(offers.len() <= MAX_RUNNERS);
            for o in offers {
                prop_assert!((1..=MAX_NAME).contains(&o.id.len()));
                prop_assert!((1..=MAX_NAME).contains(&o.name.chars().count()));
                let numbers = [
                    o.prompt_price,
                    o.completion_price,
                    o.speed,
                    o.start,
                    o.uptime,
                ];
                prop_assert!(numbers.iter().flatten().all(|n| n.is_finite() && *n >= 0.0));
            }
        }
        Ok(())
    }

    proptest! {
        #[test]
        fn any_bytes_are_read_without_a_panic(body in prop::collection::vec(any::<u8>(), 0..300)) {
            check_all(&body)?;
        }

        #[test]
        fn any_json_is_read_without_a_panic(entries in prop::collection::vec(any_json(), 0..6)) {
            let entries = Value::from(entries);
            check_all(json!({"data": {"endpoints": entries.clone()}}).to_string().as_bytes())?;
            check_all(json!({"data": [{"id": "m", "providers": entries.clone()}]}).to_string().as_bytes())?;
            check_all(entries.to_string().as_bytes())?;
            let _ = told(&entries, VERCEL.told_in);
        }
    }
}
