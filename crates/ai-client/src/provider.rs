//! AI services the app can talk to: the presets and the user's own.
//!
//! Each preset was checked against the service's documentation on
//! 2026-12-16. A preset's address is fixed; only custom services can be
//! edited, so the request fields a preset sends always match its service.

use crate::config::check_endpoint;
use crate::error::Error;
use crate::routing::{self, Routing};

/// The shape of requests and streamed answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// `POST {base}/chat/completions`, as OpenAI defined it.
    OpenAi,
    /// Anthropic's `POST {base}/messages`.
    Anthropic,
}

/// How the key travels with a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyHeader {
    /// `Authorization: Bearer <key>`.
    Bearer,
    /// `x-api-key: <key>`, Anthropic's header.
    XApiKey,
}

/// Whether a key must be saved before the service can be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyNeed {
    Required,
    /// Sent when one is saved; the service works without.
    Optional,
    /// Never sent.
    None,
}

/// How the model list is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listing {
    /// `GET {base}/models`, `{"data": [{"id": ...}]}`.
    OpenAi,
    /// The same, from OpenRouter, which says what each model can do.
    OpenRouter,
    /// The same, from Vercel, whose prices are for one token.
    Vercel,
    /// Anthropic's paged `GET {base}/models`.
    Anthropic,
}

/// How a streamed answer reports tokens used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamUsage {
    /// The service always reports it; nothing is asked.
    Always,
    /// Only when asked with `stream_options: {"include_usage": true}`.
    Ask,
    /// The option is not documented, so it is not sent. Usage is read if it
    /// comes anyway.
    NotAsked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provider {
    /// Stable id: the preset's name, or `custom-...`. Part of the name the
    /// key is saved under.
    pub id: String,
    pub name: String,
    /// Such as `https://api.openai.com/v1`, without a trailing slash.
    pub base_url: String,
    pub format: Format,
    pub key_header: KeyHeader,
    pub key_need: KeyNeed,
    /// Where to get a key, or for a service on this PC where to download it.
    pub key_page: Option<String>,
    pub listing: Listing,
    pub stream_usage: StreamUsage,
    /// The name of the limit of an answer.
    pub answer_limit: AnswerLimit,
    /// The answer includes its cost in US dollars.
    pub reports_cost: bool,
    /// The service passes requests on, and can keep text away from
    /// companies that may train on it.
    pub privacy_routing: bool,
    /// What one can choose about the company that runs the model, at a
    /// service that passes requests on to several.
    pub routing: Option<Routing>,
    /// Added by the user; its name and address can be edited.
    pub custom: bool,
}

/// The field that limits an answer. A service that refuses the name is asked
/// with the other one, and then without.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerLimit {
    /// `max_tokens`, which most services know.
    MaxTokens,
    /// `max_completion_tokens`, OpenAI's newer name.
    MaxCompletionTokens,
    Nothing,
}

/// The preset ids, in the order the settings list shows them.
pub const PRESET_IDS: [&str; 22] = [
    "openrouter",
    "openai",
    "anthropic",
    "gemini",
    "deepseek",
    "mistral",
    "groq",
    "xai",
    "together",
    "fireworks",
    "cerebras",
    "huggingface",
    "vercel",
    "nvidia",
    "perplexity",
    "zai",
    "moonshot",
    "qwen",
    "deepinfra",
    "sambanova",
    "ollama",
    "lmstudio",
];

pub const DEFAULT_PROVIDER: &str = "openrouter";

impl Provider {
    fn preset(id: &str, name: &str, base_url: &str, key_page: &str) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            base_url: base_url.to_owned(),
            format: Format::OpenAi,
            key_header: KeyHeader::Bearer,
            key_need: KeyNeed::Required,
            key_page: Some(key_page.to_owned()),
            listing: Listing::OpenAi,
            stream_usage: StreamUsage::NotAsked,
            answer_limit: AnswerLimit::MaxTokens,
            reports_cost: false,
            privacy_routing: false,
            routing: None,
            custom: false,
        }
    }

    /// The preset with this id.
    pub fn by_id(id: &str) -> Option<Self> {
        Some(match id {
            // openrouter.ai/docs: usage, with cost, ends every stream.
            "openrouter" => Self {
                listing: Listing::OpenRouter,
                stream_usage: StreamUsage::Always,
                reports_cost: true,
                privacy_routing: true,
                routing: Some(routing::OPENROUTER),
                ..Self::preset(
                    "openrouter",
                    "OpenRouter",
                    "https://openrouter.ai/api/v1",
                    "https://openrouter.ai/keys",
                )
            },
            "openai" => Self {
                stream_usage: StreamUsage::Ask,
                answer_limit: AnswerLimit::MaxCompletionTokens,
                ..Self::preset(
                    "openai",
                    "OpenAI",
                    "https://api.openai.com/v1",
                    "https://platform.openai.com/settings/organization/api-keys",
                )
            },
            "anthropic" => Self {
                format: Format::Anthropic,
                key_header: KeyHeader::XApiKey,
                listing: Listing::Anthropic,
                stream_usage: StreamUsage::Always,
                ..Self::preset(
                    "anthropic",
                    "Anthropic",
                    "https://api.anthropic.com/v1",
                    "https://platform.claude.com/keys/api-keys",
                )
            },
            // The OpenAI compatibility layer; its streaming example asks
            // for usage with stream_options.
            "gemini" => Self {
                stream_usage: StreamUsage::Ask,
                ..Self::preset(
                    "gemini",
                    "Google Gemini",
                    "https://generativelanguage.googleapis.com/v1beta/openai",
                    "https://aistudio.google.com/apikey",
                )
            },
            "deepseek" => Self {
                stream_usage: StreamUsage::Ask,
                ..Self::preset(
                    "deepseek",
                    "DeepSeek",
                    "https://api.deepseek.com",
                    "https://platform.deepseek.com/api_keys",
                )
            },
            // stream_options is not in Mistral's request schema.
            "mistral" => Self::preset(
                "mistral",
                "Mistral",
                "https://api.mistral.ai/v1",
                "https://console.mistral.ai/api-keys",
            ),
            // Groq documents stream_options but not its include_usage.
            "groq" => Self::preset(
                "groq",
                "Groq",
                "https://api.groq.com/openai/v1",
                "https://console.groq.com/keys",
            ),
            // The services from here to Ollama were checked on 2026-12-22.
            "xai" => Self::preset(
                "xai",
                "xAI (Grok)",
                "https://api.x.ai/v1",
                "https://console.x.ai",
            ),
            "together" => Self::preset(
                "together",
                "Together AI",
                "https://api.together.ai/v1",
                "https://api.together.ai/settings/api-keys",
            ),
            // Usage comes with every stream unless it is turned off.
            "fireworks" => Self {
                stream_usage: StreamUsage::Always,
                ..Self::preset(
                    "fireworks",
                    "Fireworks AI",
                    "https://api.fireworks.ai/inference/v1",
                    "https://app.fireworks.ai/settings/users/api-keys",
                )
            },
            "cerebras" => Self::preset(
                "cerebras",
                "Cerebras",
                "https://api.cerebras.ai/v1",
                "https://cloud.cerebras.ai",
            ),
            "huggingface" => Self {
                stream_usage: StreamUsage::Ask,
                routing: Some(routing::HUGGING_FACE),
                ..Self::preset(
                    "huggingface",
                    "Hugging Face",
                    "https://router.huggingface.co/v1",
                    "https://huggingface.co/settings/tokens",
                )
            },
            // Checked on 2026-12-23; whether usage must be asked for in a
            // stream is not documented.
            "vercel" => Self {
                listing: Listing::Vercel,
                privacy_routing: true,
                routing: Some(routing::VERCEL),
                ..Self::preset(
                    "vercel",
                    "Vercel AI Gateway",
                    "https://ai-gateway.vercel.sh/v1",
                    "https://vercel.com/d?to=%2F%5Bteam%5D%2F%7E%2Fai-gateway%2Fapi-keys",
                )
            },
            "nvidia" => Self::preset(
                "nvidia",
                "NVIDIA",
                "https://integrate.api.nvidia.com/v1",
                "https://build.nvidia.com/settings/api-keys",
            ),
            // The Orchestrator API; `api.perplexity.ai/v1/models` lists the
            // models of another API, which cannot chat in this format.
            "perplexity" => Self {
                stream_usage: StreamUsage::Ask,
                ..Self::preset(
                    "perplexity",
                    "Perplexity",
                    "https://api.perplexity.ai/orchestrator/v1",
                    "https://www.perplexity.ai/account/api/keys",
                )
            },
            "zai" => Self::preset(
                "zai",
                "Z.AI (GLM)",
                "https://api.z.ai/api/paas/v4",
                "https://z.ai/manage-apikey/apikey-list",
            ),
            "moonshot" => Self {
                stream_usage: StreamUsage::Ask,
                ..Self::preset(
                    "moonshot",
                    "Moonshot (Kimi)",
                    "https://api.moonshot.ai/v1",
                    "https://platform.moonshot.ai/console/api-keys",
                )
            },
            // Alibaba now prefers an address with the user's workspace in
            // it, which a preset cannot know; this one still works. The
            // other can be added as a service of one's own.
            "qwen" => Self {
                stream_usage: StreamUsage::Ask,
                ..Self::preset(
                    "qwen",
                    "Qwen (Alibaba Cloud)",
                    "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
                    "https://modelstudio.console.alibabacloud.com",
                )
            },
            "deepinfra" => Self::preset(
                "deepinfra",
                "DeepInfra",
                "https://api.deepinfra.com/v1/openai",
                "https://deepinfra.com/dash/api_keys",
            ),
            "sambanova" => Self::preset(
                "sambanova",
                "SambaNova",
                "https://api.sambanova.ai/v1",
                "https://cloud.sambanova.ai/apis",
            ),
            // Ollama ignores the key and lists stream_options as supported.
            "ollama" => Self {
                key_need: KeyNeed::None,
                stream_usage: StreamUsage::Ask,
                ..Self::preset(
                    "ollama",
                    "Ollama on this PC",
                    "http://localhost:11434/v1",
                    "https://ollama.com/download",
                )
            },
            "lmstudio" => Self {
                key_need: KeyNeed::Optional,
                ..Self::preset(
                    "lmstudio",
                    "LM Studio on this PC",
                    "http://localhost:1234/v1",
                    "https://lmstudio.ai/download",
                )
            },
            _ => return None,
        })
    }

    pub fn openrouter() -> Self {
        Self::by_id(DEFAULT_PROVIDER).unwrap_or_else(|| Self::custom("openrouter", "", ""))
    }

    /// Every preset, in the settings list's order.
    pub fn presets() -> Vec<Self> {
        PRESET_IDS.iter().filter_map(|id| Self::by_id(id)).collect()
    }

    /// A service the user added, which speaks the OpenAI chat completions
    /// format. Only the fields every such server accepts are sent.
    pub fn custom(id: &str, name: &str, base_url: &str) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            base_url: normalize_base_url(base_url),
            format: Format::OpenAi,
            key_header: KeyHeader::Bearer,
            key_need: KeyNeed::Optional,
            key_page: None,
            listing: Listing::OpenAi,
            stream_usage: StreamUsage::NotAsked,
            answer_limit: AnswerLimit::MaxTokens,
            reports_cost: false,
            privacy_routing: false,
            routing: None,
            custom: true,
        }
    }

    /// The address chat requests go to.
    pub fn chat_url(&self) -> String {
        match self.format {
            Format::OpenAi => format!("{}/chat/completions", self.base_url),
            Format::Anthropic => format!("{}/messages", self.base_url),
        }
    }

    /// The address the model list is read from.
    pub fn models_url(&self) -> String {
        match self.listing {
            Listing::OpenAi | Listing::OpenRouter | Listing::Vercel => {
                format!("{}/models", self.base_url)
            }
            Listing::Anthropic => format!("{}/models?limit=1000", self.base_url),
        }
    }

    /// The host name requests go to, lower-cased; the key saved for this
    /// service belongs to it. `None` when the address is not valid.
    pub fn host(&self) -> Option<String> {
        host_of(&self.base_url)
    }

    /// Runs on this PC, so text never leaves it.
    pub fn is_local(&self) -> bool {
        self.host().is_some_and(|host| is_loopback(&host))
    }

    /// Checks the address without connecting.
    pub fn check(&self) -> Result<(), Error> {
        check_endpoint(&self.base_url).map(|_| ())
    }

    /// The account name the key is saved under in the credential store.
    /// A preset's address never changes, so its account is fixed; for
    /// OpenRouter it is the name used before there were other services. A
    /// custom service's account includes the host, so a key is never found
    /// for another address.
    pub fn key_account(&self) -> String {
        if self.custom {
            format!(
                "{}-api-key@{}",
                self.id,
                self.host().unwrap_or_else(|| "invalid".to_owned())
            )
        } else {
            format!("{}-api-key", self.id)
        }
    }

    /// One plain sentence on where document text goes, with
    /// [`crate::Config::deny_data_collection`] on.
    pub fn privacy_sentence(&self) -> String {
        self.privacy_sentence_for(true)
    }

    /// The same, saying what `deny_data_collection` changes.
    pub fn privacy_sentence_for(&self, deny_data_collection: bool) -> String {
        if self.privacy_routing && !deny_data_collection {
            format!(
                "Document text is sent to {} and the chosen model's provider, which may keep it or learn from it.",
                self.name
            )
        } else if self.privacy_routing {
            format!(
                "Document text is sent to {} and the chosen model's provider; providers that may train on it are excluded.",
                self.name
            )
        } else if self.is_local() {
            format!(
                "Document text goes to {} on this PC and stays on this PC.",
                self.name
            )
        } else {
            format!(
                "Document text is sent to {}, under its own terms.",
                self.name
            )
        }
    }
}

/// Trims spaces and trailing slashes, and drops a pasted
/// `/chat/completions` or `/messages`, so the address is the base.
pub fn normalize_base_url(url: &str) -> String {
    let mut url = url.trim().trim_end_matches('/').to_owned();
    for suffix in ["/chat/completions", "/messages"] {
        if let Some(base) = url.strip_suffix(suffix) {
            url = base.trim_end_matches('/').to_owned();
        }
    }
    url
}

pub(crate) fn host_of(url: &str) -> Option<String> {
    let uri: ureq::http::Uri = url.trim().parse().ok()?;
    let host = uri.authority()?.host().to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

pub(crate) fn is_loopback(host: &str) -> bool {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    host == "localhost"
        || bare
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_addresses() {
        let urls: Vec<(String, String)> = Provider::presets()
            .iter()
            .map(|p| (p.chat_url(), p.models_url()))
            .collect();
        let expected = [
            (
                "https://openrouter.ai/api/v1/chat/completions",
                "https://openrouter.ai/api/v1/models",
            ),
            (
                "https://api.openai.com/v1/chat/completions",
                "https://api.openai.com/v1/models",
            ),
            (
                "https://api.anthropic.com/v1/messages",
                "https://api.anthropic.com/v1/models?limit=1000",
            ),
            (
                "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
                "https://generativelanguage.googleapis.com/v1beta/openai/models",
            ),
            (
                "https://api.deepseek.com/chat/completions",
                "https://api.deepseek.com/models",
            ),
            (
                "https://api.mistral.ai/v1/chat/completions",
                "https://api.mistral.ai/v1/models",
            ),
            (
                "https://api.groq.com/openai/v1/chat/completions",
                "https://api.groq.com/openai/v1/models",
            ),
            (
                "https://api.x.ai/v1/chat/completions",
                "https://api.x.ai/v1/models",
            ),
            (
                "https://api.together.ai/v1/chat/completions",
                "https://api.together.ai/v1/models",
            ),
            (
                "https://api.fireworks.ai/inference/v1/chat/completions",
                "https://api.fireworks.ai/inference/v1/models",
            ),
            (
                "https://api.cerebras.ai/v1/chat/completions",
                "https://api.cerebras.ai/v1/models",
            ),
            (
                "https://router.huggingface.co/v1/chat/completions",
                "https://router.huggingface.co/v1/models",
            ),
            (
                "https://ai-gateway.vercel.sh/v1/chat/completions",
                "https://ai-gateway.vercel.sh/v1/models",
            ),
            (
                "https://integrate.api.nvidia.com/v1/chat/completions",
                "https://integrate.api.nvidia.com/v1/models",
            ),
            (
                "https://api.perplexity.ai/orchestrator/v1/chat/completions",
                "https://api.perplexity.ai/orchestrator/v1/models",
            ),
            (
                "https://api.z.ai/api/paas/v4/chat/completions",
                "https://api.z.ai/api/paas/v4/models",
            ),
            (
                "https://api.moonshot.ai/v1/chat/completions",
                "https://api.moonshot.ai/v1/models",
            ),
            (
                "https://dashscope-intl.aliyuncs.com/compatible-mode/v1/chat/completions",
                "https://dashscope-intl.aliyuncs.com/compatible-mode/v1/models",
            ),
            (
                "https://api.deepinfra.com/v1/openai/chat/completions",
                "https://api.deepinfra.com/v1/openai/models",
            ),
            (
                "https://api.sambanova.ai/v1/chat/completions",
                "https://api.sambanova.ai/v1/models",
            ),
            (
                "http://localhost:11434/v1/chat/completions",
                "http://localhost:11434/v1/models",
            ),
            (
                "http://localhost:1234/v1/chat/completions",
                "http://localhost:1234/v1/models",
            ),
        ];
        assert_eq!(urls.len(), expected.len());
        for ((chat, models), (want_chat, want_models)) in urls.iter().zip(expected) {
            assert_eq!(chat, want_chat);
            assert_eq!(models, want_models);
        }
        for p in Provider::presets() {
            assert!(p.check().is_ok(), "{}", p.id);
        }
    }

    #[test]
    fn only_services_that_can_promise_privacy_routing() {
        for p in Provider::presets() {
            let routes = p.id == "openrouter" || p.id == "vercel";
            assert_eq!(p.privacy_routing, routes, "{}", p.id);
            assert_eq!(p.reports_cost, p.id == "openrouter", "{}", p.id);
            let sentence = p.privacy_sentence();
            assert_eq!(sentence.contains("excluded"), routes);
            let shared = p.privacy_sentence_for(false);
            assert_eq!(shared.contains("may keep it"), routes);
            assert_eq!(
                sentence.contains("stays on this PC"),
                p.id == "ollama" || p.id == "lmstudio"
            );
        }
    }

    #[test]
    fn key_accounts() {
        assert_eq!(Provider::openrouter().key_account(), "openrouter-api-key");
        assert_eq!(
            Provider::by_id("openai").unwrap().key_account(),
            "openai-api-key"
        );
        let custom = Provider::custom("custom-7", "Mine", "https://AI.Example.com/v1/");
        assert_eq!(custom.base_url, "https://AI.Example.com/v1");
        assert_eq!(custom.key_account(), "custom-7-api-key@ai.example.com");
        let moved = Provider::custom("custom-7", "Mine", "https://other.example.org/v1");
        assert_ne!(custom.key_account(), moved.key_account());
    }

    #[test]
    fn pasted_full_addresses_become_the_base() {
        assert_eq!(
            normalize_base_url(" https://x.example/v1/chat/completions/ "),
            "https://x.example/v1"
        );
        assert_eq!(
            normalize_base_url("https://x.example/v1/messages"),
            "https://x.example/v1"
        );
        assert_eq!(
            normalize_base_url("http://localhost:8080"),
            "http://localhost:8080"
        );
    }

    #[test]
    fn local_services() {
        assert!(Provider::by_id("ollama").unwrap().is_local());
        assert!(Provider::custom("c", "x", "http://127.0.0.1:8080/v1").is_local());
        assert!(!Provider::custom("c", "x", "https://localhost.example.com/v1").is_local());
        assert!(!Provider::openrouter().is_local());
    }
}
