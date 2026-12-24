//! Watches an answer while it arrives: how long it gets, what it costs, and
//! whether the model goes in circles. A model that got stuck once wrote
//! 131,072 tokens in 273 seconds, all of them paid for and none of use.

use crate::client::{Event, Stream};
use crate::config::Config;
use crate::error::Error;
use crate::price::Price;
use crate::types::{Message, ToolDefinition, Usage};

/// New text between two looks, in bytes.
const STEP: usize = 1_000;
/// So much at the end of a text that repeats itself is a circle. In the
/// arguments of a tool more is needed: a table may have many equal cells.
const CIRCLE: usize = 2_000;
const CIRCLE_IN_ARGUMENTS: usize = 6_000;
/// The longest part whose repeating is seen.
const PART: usize = 500;
/// Bytes of a token, about; for Devanagari too, whose letters take three
/// bytes and about three quarters of a token.
const TOKEN: usize = 4;

/// Less than this is no answer at all.
pub(crate) const SHORTEST: u32 = 256;

/// Dollars one question may cost, and what the model takes for a token.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Money {
    pub limit: f64,
    pub prompt: Option<f64>,
    pub completion: Option<f64>,
}

impl Money {
    /// What some tokens cost, where the prices are known.
    fn price(&self, prompt: u64, completion: u64) -> Option<f64> {
        let cost = self.prompt? * prompt as f64 + self.completion? * completion as f64;
        (cost.is_finite() && cost >= 0.0).then_some(cost)
    }

    /// The longest answer the money left still pays for. The service keeps to
    /// it also with words it does not send: in the case that led to this
    /// watch most of what was billed never arrived.
    pub(crate) fn affords(&self, spent: f64, question: u64) -> Option<u32> {
        let each = self.completion.filter(|p| *p > 0.0)?;
        let asked = self.prompt.unwrap_or(0.0) * question as f64;
        let tokens = (self.limit - spent - asked) / each;
        Some((tokens.round().max(0.0) as u32).max(SHORTEST))
    }

    /// The prices as an answer showed them, when they are higher than those
    /// that were listed.
    pub(crate) fn learn(&mut self, usage: &Usage) {
        let thought = self.price(usage.prompt_tokens, usage.completion_tokens);
        if let Some(thought) = thought.filter(|t| usage.cost_reported && *t > 0.0) {
            let more = (usage.cost / thought).clamp(1.0, 100.0);
            self.prompt = self.prompt.map(|p| p * more);
            self.completion = self.completion.map(|p| p * more);
        }
    }

    /// Whether an answer that was cut off was cut for the money.
    pub(crate) fn is_used_up(&self, spent: f64) -> bool {
        spent >= self.limit * 0.9
    }

    /// What a finished answer cost: as the service says, else by the prices.
    pub(crate) fn of(&self, usage: &Usage) -> f64 {
        match usage.cost_reported {
            true => usage.cost,
            false => self
                .price(usage.prompt_tokens, usage.completion_tokens)
                .unwrap_or(0.0),
        }
    }
}

/// Tokens of a question, about: pictures take some hundreds each.
pub(crate) fn tokens(messages: &[Message], tools: &[ToolDefinition]) -> u64 {
    let calls = |m: &Message| -> usize {
        let calls = m.tool_calls.iter();
        calls.map(|c| c.function.arguments.len()).sum()
    };
    let words = messages.iter().map(|m| {
        let said = m.content.as_ref().map_or(0, String::len);
        (said + calls(m)) / TOKEN + 1_000 * m.pictures.len()
    });
    let tools = tools.iter().map(|t| {
        let f = &t.function;
        (f.description.len() + f.parameters.to_string().len()) / TOKEN
    });
    words.chain(tools).sum::<usize>() as u64
}

/// Whether the last `span` bytes are one short part again and again.
fn circles(text: &str, span: usize) -> bool {
    let Some(start) = text.len().checked_sub(span) else {
        return false;
    };
    let tail = &text.as_bytes()[start..];
    (1..=PART).any(|part| tail[part..] == tail[..span - part])
}

/// The watch over one answer.
pub(crate) struct Guard<'c> {
    config: &'c Config,
    /// Dollars spent in this run before.
    spent: f64,
    /// Tokens of the question, about.
    asked: u64,
    /// The longest answer that was asked for.
    longest: u64,
    looked: usize,
    /// What the dearest company allowed takes, where that is known.
    most: Option<Price>,
}

impl<'c> Guard<'c> {
    pub fn new(
        config: &'c Config,
        spent: f64,
        asked: u64,
        longest: u32,
        most: Option<Price>,
    ) -> Self {
        Self {
            config,
            spent,
            asked,
            longest: u64::from(longest),
            looked: 0,
            most,
        }
    }

    /// Looks at what came so far. An error ends the answer, and what it cost
    /// until then is reported.
    pub fn look(
        &mut self,
        answer: &dyn Stream,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<(), Error> {
        let parts = answer.growing();
        let heard: usize = parts.iter().map(|(text, _)| text.len()).sum();
        if heard < self.looked + STEP {
            return Ok(());
        }
        self.looked = heard;
        let tokens = (heard / TOKEN) as u64;
        let money = self.config.money;
        let cost = match self.most {
            Some(most) => Some(most.of(self.asked, tokens)),
            None => money.and_then(|m| m.price(self.asked, tokens)),
        };
        let circle = |(text, arguments): &(&str, bool)| {
            let span = if *arguments {
                CIRCLE_IN_ARGUMENTS
            } else {
                CIRCLE
            };
            circles(text, span)
        };
        // A service that keeps to the limit ends the answer itself; the
        // guess may be off by half.
        let endless = tokens > self.longest + self.longest / 2 + 500;
        let dear = money
            .zip(cost)
            .filter(|(m, cost)| self.spent + cost >= m.limit);
        let error = match dear {
            _ if endless || parts.iter().any(circle) => Error::Stuck,
            Some((money, _)) => Error::MoneyLimit { limit: money.limit },
            None => return Ok(()),
        };
        on_event(Event::Usage(Usage {
            prompt_tokens: self.asked,
            completion_tokens: tokens,
            total_tokens: self.asked + tokens,
            cost: cost.unwrap_or(0.0),
            cost_reported: cost.is_some(),
        }));
        Err(error)
    }
}

/// A smaller limit for the answer, from a refusal that says the one asked
/// for is too large.
pub(crate) fn smaller(message: &str, asked: u32) -> Option<u32> {
    let text = message.to_lowercase().replace(',', "");
    let large = [
        "at most",
        "maximum",
        "too large",
        "less than",
        "exceed",
        "greater than",
        "<=",
    ];
    if !large.iter().any(|w| text.contains(w)) {
        return None;
    }
    let numbers = text.split(|c: char| !c.is_ascii_digit());
    let numbers = numbers.filter_map(|n| n.parse::<u32>().ok());
    let least = 256;
    let largest = numbers.filter(|n| (least..asked).contains(n)).max()?;
    // The room is for the question too.
    let room = if text.contains("context") {
        largest / 2
    } else {
        largest
    };
    Some(room.max(least))
}

/// Whether a refusal is about the limit of the answer.
pub(crate) fn about_limit(message: &str) -> bool {
    [
        "max_tokens",
        "max_completion_tokens",
        "maximum context length",
    ]
    .iter()
    .any(|name| message.contains(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_circle_is_seen_and_a_table_is_not() {
        assert!(circles(&"I will do it. ".repeat(400), CIRCLE));
        assert!(circles(&format!("Well. {}", "ठीक छ। ".repeat(300)), CIRCLE));
        assert!(circles(&" ".repeat(7_000), CIRCLE_IN_ARGUMENTS));
        // Twice the same long thing is no circle, nor is counting.
        let long: String = (0..400).map(|n| format!("word{n} ")).collect();
        assert!(!circles(&long.repeat(2), CIRCLE));
        let count: String = (0..3_000).map(|n| format!("row {n}, ")).collect();
        assert!(!circles(&count, CIRCLE));
        // Three hundred empty cells of a sheet.
        assert!(!circles(&r#""","#.repeat(300), CIRCLE_IN_ARGUMENTS));
        assert!(!circles("short", CIRCLE));
    }

    #[test]
    fn refusals_name_a_smaller_limit() {
        let large = "max_tokens is too large: 16000. This model supports at most 4096 completion tokens, whereas you provided 16000.";
        assert_eq!(smaller(large, 16_000), Some(4096));
        let context = "This model's maximum context length is 8,192 tokens. However, you requested 16100 tokens (100 in the messages, 16000 in the completion).";
        assert_eq!(smaller(context, 16_000), Some(4096));
        let name = "Unsupported parameter: 'max_tokens' is not supported with this model. Use 'max_completion_tokens' instead.";
        assert!(about_limit(name) && smaller(name, 16_000).is_none());
        assert!(!about_limit("The model is overloaded."));
    }

    #[test]
    fn what_an_answer_cost() {
        let money = Money {
            limit: 1.0,
            prompt: Some(1e-6),
            completion: Some(2e-6),
        };
        let mut usage = Usage {
            prompt_tokens: 1_000,
            completion_tokens: 500,
            ..Usage::default()
        };
        assert!((money.of(&usage) - 0.002).abs() < 1e-12);
        // Another company answered, at three times the price.
        let mut learned = money;
        learned.learn(&Usage {
            cost: 0.006,
            cost_reported: true,
            ..usage
        });
        assert!((learned.completion.unwrap() - 6e-6).abs() < 1e-12);
        learned.learn(&usage);
        assert!((learned.completion.unwrap() - 6e-6).abs() < 1e-12);
        // One dollar pays for half a million tokens here, a free model for
        // any number.
        assert_eq!(money.affords(0.0, 0), Some(500_000));
        assert_eq!(money.affords(0.9, 0), Some(50_000));
        assert_eq!(money.affords(2.0, 0), Some(SHORTEST));
        let free = Money {
            completion: Some(0.0),
            ..money
        };
        assert_eq!(free.affords(0.0, 0), None);
        (usage.cost, usage.cost_reported) = (0.5, true);
        assert_eq!(money.of(&usage), 0.5);
    }
}
