//! Image models: which services have them, what a picture costs, and one
//! picture from a few words.
//!
//! What a service offers is data in [`PAINT_SERVICES`]. All were checked
//! against their documentation on 2026-12-23. Together AI and Fireworks AI
//! document no picture models one can call without a server of one's own, so
//! they are not here.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::client::ask_json;
use crate::config::Config;
use crate::error::Error;
use crate::key::ApiKey;
use crate::photos::{LARGEST_PICTURE, is_picture, picture_from};

const LARGEST_ANSWER: usize = LARGEST_PICTURE / 3 * 4 + 64 * 1024;
const LARGEST_LIST: usize = 8 * 1024 * 1024;
/// Most models whose prices are asked for, and how many at a time.
const MOST_MODELS: usize = 80;
const AT_ONCE: usize = 6;
const LONGEST_PROMPT: usize = 2_000;
/// A price above this is a mistake of whoever wrote it.
const HIGHEST_PRICE: f64 = 100.0;

/// A service that paints.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaintService {
    /// The id of its preset; empty for an address of the user's own.
    pub id: &'static str,
    /// After the address of the service.
    path: &'static str,
    models: Models,
    shape: Shape,
    /// The value of `response_format` that brings the picture itself.
    whole: Option<&'static str>,
    /// What to know before using it.
    pub note: Option<&'static str>,
}

/// Where the models and their prices come from.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Models {
    /// OpenRouter's list, and a list of prices for each model.
    Listed,
    /// From the documentation: id, name and dollars for one picture.
    Known(&'static [(&'static str, &'static str, Option<f64>)]),
}

/// How the form of the picture is asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Shape {
    /// `"aspect_ratio": "16:9"`.
    Ratio,
    /// `"size": "1360x768"`, in steps of 16 dots.
    Dots,
    /// The service decides.
    Free,
}

pub const PAINT_SERVICES: [PaintService; 4] = [
    PaintService {
        id: "openrouter",
        path: "/images",
        models: Models::Listed,
        shape: Shape::Ratio,
        whole: Some("b64_json"),
        note: None,
    },
    PaintService {
        id: "openai",
        path: "/images/generations",
        models: Models::Known(&[
            ("gpt-image-2.6-flare", "GPT Image 2.6 Flare", None),
            ("gpt-image-2.6-sunburst", "GPT Image 2.6 Sunburst", None),
        ]),
        shape: Shape::Dots,
        whole: None,
        note: Some("OpenAI counts pictures in tokens, so what one costs is known only afterwards."),
    },
    PaintService {
        id: "gemini",
        path: "/images/generations",
        models: Models::Known(&[
            ("gemini-nano-banana-3", "Nano Banana 3", Some(0.0336)),
            (
                "gemini-3.1-flash-lite-image",
                "Gemini 3.1 Flash Lite Image",
                Some(0.0336),
            ),
            (
                "gemini-3.1-flash-image",
                "Gemini 3.1 Flash Image",
                Some(0.067),
            ),
            ("gemini-3-pro-image", "Gemini 3 Pro Image", Some(0.134)),
        ]),
        shape: Shape::Ratio,
        whole: Some("b64_json"),
        note: Some("Prices are those of Google's page on 2026-12-23."),
    },
    PaintService {
        id: "xai",
        path: "/images/generations",
        models: Models::Known(&[
            ("grok-imagine-image", "Grok Imagine", Some(0.02)),
            ("grok-imagine-image-2.0", "Grok Imagine 2.0", Some(0.04)),
        ]),
        shape: Shape::Free,
        whole: None,
        note: Some("Prices are those of xAI's page on 2026-12-23."),
    },
];

/// An address of the user's own is asked as OpenAI is.
const OWN: PaintService = PaintService {
    id: "",
    path: "/images/generations",
    models: Models::Known(&[]),
    shape: Shape::Dots,
    whole: None,
    note: Some("What a picture costs there is not known here."),
};

/// The picture models tried first when the service has them: cheap ones that
/// do well.
const GOOD: [&str; 2] = ["meta/muse-image-2", "recraft/recraft-v4.1-flash"];

/// What is known of the picture models of a service; `None` for a preset
/// that has none.
pub fn paint_service(id: &str, custom: bool) -> Option<PaintService> {
    if custom {
        return Some(OWN);
    }
    PAINT_SERVICES.iter().find(|s| s.id == id).copied()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaintModel {
    pub id: String,
    pub name: String,
    /// US dollars for one picture of ordinary size, if the service says.
    pub price: Option<f64>,
}

/// A picture that was painted.
#[derive(Debug, Clone, PartialEq)]
pub struct Painted {
    pub bytes: Vec<u8>,
    /// What it cost, if the service says.
    pub cost: Option<f64>,
}

fn unreadable() -> Error {
    Error::InvalidResponse {
        message: "The image service sent an answer that could not be read.".to_owned(),
    }
}

fn sound(price: f64) -> Option<f64> {
    (price.is_finite() && (0.0..=HIGHEST_PRICE).contains(&price)).then_some(price)
}

/// The dearest a picture of ordinary size may be: which company paints is
/// not known before. `None` when one of them does not say.
fn price_of(answer: &Value) -> Option<f64> {
    let companies = answer["endpoints"].as_array()?;
    let one = |company: &Value| {
        let lines = company["pricing"].as_array()?.iter();
        let mut prices = lines.filter_map(|l| {
            if l["billable"].as_str() != Some("output_image") {
                return None;
            }
            let price = sound(l["cost_usd"].as_f64()?)?;
            // An ordinary picture has about a million dots. Tokens tell
            // nothing.
            matches!(l["unit"].as_str(), Some("image" | "megapixel")).then_some(price)
        });
        // Larger ones cost more; the ordinary one is the cheapest.
        let first = prices.next()?;
        Some(prices.fold(first, f64::min))
    };
    let all: Option<Vec<f64>> = companies.iter().map(one).collect();
    all?.into_iter().reduce(f64::max)
}

/// The picture models of a service, the cheapest first and those without a
/// price last.
pub fn paint_models(
    config: &Config,
    key: &ApiKey,
    cancel: &AtomicBool,
) -> Result<Vec<PaintModel>, Error> {
    let provider = &config.provider;
    let service = paint_service(&provider.id, provider.custom).ok_or_else(|| Error::Config {
        message: format!("{} has no picture models.", provider.name),
    })?;
    let mut all = match service.models {
        Models::Known(list) => list
            .iter()
            .map(|(id, name, price)| PaintModel {
                id: (*id).to_owned(),
                name: (*name).to_owned(),
                price: *price,
            })
            .collect(),
        Models::Listed => {
            let url = format!("{}{}/models", base(config), service.path);
            let bytes = ask_json(config, key, &url, None, LARGEST_LIST, cancel)?;
            let answer: Value = serde_json::from_slice(&bytes).map_err(|_| unreadable())?;
            let models = read_models(&answer);
            with_prices(config, key, &service, models, cancel)
        }
    };
    all.sort_by(|a, b| {
        let price = |m: &PaintModel| m.price.unwrap_or(f64::MAX);
        price(a).total_cmp(&price(b)).then(a.name.cmp(&b.name))
    });
    Ok(all)
}

fn base(config: &Config) -> &str {
    config.provider.base_url.trim_end_matches('/')
}

fn read_models(answer: &Value) -> Vec<PaintModel> {
    let entries = answer["data"].as_array().into_iter().flatten();
    let one = |e: &Value| {
        let id = e["id"].as_str().map(str::trim).filter(|id| {
            let fine = |c: char| c.is_ascii_alphanumeric() || "/-_.:~".contains(c);
            !id.is_empty() && id.len() <= 120 && id.chars().all(fine) && !id.contains("..")
        })?;
        let name = e["name"].as_str().unwrap_or(id);
        Some(PaintModel {
            id: id.to_owned(),
            name: name.chars().take(80).collect(),
            price: None,
        })
    };
    entries.filter_map(one).take(MOST_MODELS).collect()
}

/// Asks for the price of each model, a few at a time. One that does not
/// answer stays without.
fn with_prices(
    config: &Config,
    key: &ApiKey,
    service: &PaintService,
    models: Vec<PaintModel>,
    cancel: &AtomicBool,
) -> Vec<PaintModel> {
    let next = AtomicUsize::new(0);
    let done = Mutex::new(models.clone());
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE.min(models.len()) {
            scope.spawn(|| {
                while !cancel.load(Ordering::Relaxed) {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(model) = models.get(i) else { break };
                    let url = format!(
                        "{}{}/models/{}/endpoints",
                        base(config),
                        service.path,
                        model.id
                    );
                    let answer = ask_json(config, key, &url, None, LARGEST_LIST, cancel);
                    let answer = answer.ok().and_then(|b| serde_json::from_slice(&b).ok());
                    let price = answer.and_then(|v: Value| price_of(&v));
                    if let Ok(mut done) = done.lock() {
                        done[i].price = price;
                    }
                }
            });
        }
    });
    done.into_inner().unwrap_or(models)
}

/// The model to begin with: a good cheap one, else the cheapest with a
/// price, else the first.
pub fn usual_paint_model(models: &[PaintModel]) -> Option<&PaintModel> {
    let good = |id: &&str| models.iter().find(|m| m.id == **id);
    let priced = || models.iter().find(|m| m.price.is_some_and(|p| p > 0.0));
    let found = GOOD.iter().find_map(|id| good(&id));
    found.or_else(priced).or_else(|| models.first())
}

/// The name of the form nearest to width by height.
fn nearest_ratio(ratio: f64) -> &'static str {
    const ALL: [(&str, f64); 10] = [
        ("1:1", 1.0),
        ("16:9", 16.0 / 9.0),
        ("9:16", 9.0 / 16.0),
        ("3:2", 1.5),
        ("2:3", 2.0 / 3.0),
        ("4:3", 4.0 / 3.0),
        ("3:4", 0.75),
        ("5:4", 1.25),
        ("4:5", 0.8),
        ("21:9", 21.0 / 9.0),
    ];
    let far = |r: f64| (r.ln() - ratio.max(0.01).ln()).abs();
    let best = ALL.iter().min_by(|a, b| far(a.1).total_cmp(&far(b.1)));
    best.map_or("1:1", |b| b.0)
}

/// About a million dots of this form, in steps of 16.
fn dots(ratio: f64) -> String {
    let ratio = ratio.clamp(1.0 / 3.0, 3.0);
    let step = |v: f64| ((v / 16.0).round() as u32 * 16).clamp(16, 3840);
    let wide = (1_048_576.0 * ratio).sqrt();
    // Rounding must not leave the forms that are allowed.
    let (w, h) = (step(wide), step(wide / ratio));
    format!("{}x{}", w.min(3 * h), h.min(3 * w))
}

fn request(service: &PaintService, model: &str, prompt: &str, ratio: f64) -> Value {
    let prompt: String = prompt.chars().take(LONGEST_PROMPT).collect();
    let mut out = Map::new();
    out.insert("model".into(), json!(model));
    out.insert("prompt".into(), json!(prompt));
    out.insert("n".into(), json!(1));
    if let Some(whole) = service.whole {
        out.insert("response_format".into(), json!(whole));
    }
    match service.shape {
        Shape::Ratio => out.insert("aspect_ratio".into(), json!(nearest_ratio(ratio))),
        Shape::Dots => out.insert("size".into(), json!(dots(ratio))),
        Shape::Free => None,
    };
    Value::Object(out)
}

/// Paints one picture about as wide as `ratio` times its height.
pub fn paint(
    config: &Config,
    key: &ApiKey,
    prompt: &str,
    ratio: f64,
    cancel: &AtomicBool,
) -> Result<Painted, Error> {
    let provider = &config.provider;
    let service = paint_service(&provider.id, provider.custom).ok_or_else(|| Error::Config {
        message: format!("{} has no picture models.", provider.name),
    })?;
    if config.model.trim().is_empty() {
        return Err(Error::Config {
            message: "No picture model is selected. Choose one in Settings first.".to_owned(),
        });
    }
    let mut body = request(&service, config.model.trim(), prompt, ratio);
    if provider.privacy_routing {
        let kept = if config.deny_data_collection {
            "deny"
        } else {
            "allow"
        };
        body["provider"] = json!({"data_collection": kept});
    }
    let url = format!("{}{}", base(config), service.path);
    let bytes = ask_json(
        config,
        key,
        &url,
        Some(body.to_string()),
        LARGEST_ANSWER,
        cancel,
    )?;
    let answer: Value = serde_json::from_slice(&bytes).map_err(|_| unreadable())?;
    let cost = answer["usage"]["cost"].as_f64().and_then(sound);
    let first = &answer["data"][0];
    let bytes = if let Some(code) = first["b64_json"].as_str() {
        from_base64(code).ok_or_else(unreadable)?
    } else {
        let url = first["url"].as_str().ok_or_else(unreadable)?;
        picture_from(url, cancel)?
    };
    match bytes.len() <= LARGEST_PICTURE && is_picture(&bytes) {
        true => Ok(Painted { bytes, cost }),
        false => Err(unreadable()),
    }
}

/// `None` for anything that is not base64. Line ends inside are allowed.
fn from_base64(code: &str) -> Option<Vec<u8>> {
    let code = code.split_once(";base64,").map_or(code, |c| c.1);
    let mut out = Vec::with_capacity(code.len() / 4 * 3);
    let (mut bits, mut count) = (0u32, 0);
    for b in code.bytes().filter(|b| !b.is_ascii_whitespace()) {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => return None,
        };
        bits = bits << 6 | u32::from(v);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pictures::base64;

    #[test]
    fn prices_as_the_documentation_shows_them() {
        // The example of OpenRouter's page for one model.
        let one = json!({"billable": "output_image", "cost_usd": 0.05, "unit": "image"});
        let answer = |lines: Value| json!({"endpoints": [{"pricing": lines}]});
        assert_eq!(price_of(&answer(json!([one]))), Some(0.05));
        let sizes = json!([
            {"billable": "input_image", "cost_usd": 0.001, "unit": "image"},
            {"billable": "output_image", "cost_usd": 0.04, "unit": "image", "variant": "4k"},
            {"billable": "output_image", "cost_usd": 0.01, "unit": "image", "variant": "1k"},
        ]);
        assert_eq!(price_of(&answer(sizes)), Some(0.01));
        // Which company paints is not known, so the dearest counts.
        let two = json!({"endpoints": [{"pricing": [one]},
            {"pricing": [{"billable": "output_image", "cost_usd": 0.08, "unit": "megapixel"}]}]});
        assert_eq!(price_of(&two), Some(0.08));
        for strange in [
            json!([{"billable": "output_image", "cost_usd": -1, "unit": "image"}]),
            json!([{"billable": "output_image", "cost_usd": "0.05", "unit": "image"}]),
            json!([{"billable": "output_image", "cost_usd": 0.00003, "unit": "token"}]),
            json!([{"billable": "output_image", "cost_usd": 1e9, "unit": "image"}]),
            json!([]),
            json!(null),
        ] {
            assert_eq!(price_of(&answer(strange.clone())), None, "{strange}");
        }
    }

    #[test]
    fn requests_ask_for_the_form_of_the_place() {
        let of = |id: &str, ratio: f64| {
            let service = paint_service(id, false).unwrap();
            request(&service, "m", "tea", ratio)
        };
        assert_eq!(
            of("openrouter", 1.7),
            json!({"model": "m", "prompt": "tea", "n": 1, "response_format": "b64_json", "aspect_ratio": "16:9"})
        );
        assert_eq!(of("openrouter", 0.68)["aspect_ratio"], "2:3");
        // Dots: multiples of 16, no wider than three to one.
        for ratio in [0.01, 0.4, 1.0, 1.78, 3.0, 50.0] {
            let size = of("openai", ratio)["size"].as_str().unwrap().to_owned();
            let (w, h) = size.split_once('x').unwrap();
            let (w, h): (u32, u32) = (w.parse().unwrap(), h.parse().unwrap());
            assert!(
                w % 16 == 0 && h % 16 == 0 && w <= 3 * h && h <= 3 * w,
                "{size}"
            );
        }
        assert!(of("xai", 1.0).get("size").is_none());
        assert_eq!(paint_service("together", false), None);
        assert!(paint_service("custom-1", true).is_some());
    }

    #[test]
    fn a_good_cheap_model_is_the_usual_one() {
        let model = |id: &str, price: Option<f64>| PaintModel {
            id: id.into(),
            name: id.into(),
            price,
        };
        let mut all = vec![
            model("free", Some(0.0)),
            model("a", Some(0.02)),
            model("b", None),
        ];
        assert_eq!(usual_paint_model(&all).unwrap().id, "a");
        all.push(model(GOOD[1], Some(0.03)));
        assert_eq!(usual_paint_model(&all).unwrap().id, GOOD[1]);
        assert_eq!(usual_paint_model(&[]), None);
    }

    proptest::proptest! {
        #[test]
        fn base64_comes_back(bytes in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..200), text in ".{0,80}") {
            proptest::prop_assert_eq!(from_base64(&base64(&bytes)), Some(bytes));
            let _ = from_base64(&text);
        }

        #[test]
        fn strange_lists_never_panic(text in "[\\[\\]{}\":,a-z0-9/. -]{0,300}") {
            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                read_models(&v);
                price_of(&v);
            }
        }
    }
}
