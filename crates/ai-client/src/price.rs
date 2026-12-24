//! What a question can cost at most. A service that passes requests on lists
//! the price of its cheapest company, and others take up to thirty times as
//! much. So the prices of all of them are read, the service is told the most
//! it may take, and the answer is only as long as the money pays for at that
//! price.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::client::list_runners;
use crate::config::Config;
use crate::key::ApiKey;
use crate::routing::{RunnerOffer, Wish};

/// Prices that were read serve so long.
const FRESH: Duration = Duration::from_secs(3600);
/// Nobody waits longer for them.
const WAIT: Duration = Duration::from_secs(6);
const MOST_KEPT: usize = 50;
/// So many companies stay to choose from, or a quarter of all if that is
/// more: not each of them takes every request.
const FEWEST: usize = 3;

/// Dollars for a token.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Price {
    pub prompt: f64,
    pub completion: f64,
}

impl Price {
    pub fn of(&self, prompt: u64, completion: u64) -> f64 {
        self.prompt * prompt as f64 + self.completion * completion as f64
    }

    fn or_more(self, other: Price) -> Price {
        Price {
            prompt: self.prompt.max(other.prompt),
            completion: self.completion.max(other.completion),
        }
    }
}

/// The prices of the companies that may run a request.
#[derive(Debug, Clone)]
pub(crate) struct Prices {
    all: Vec<Price>,
    /// Those the user chose have to be possible, whatever they take.
    chosen: Option<Price>,
    /// The service cannot be told a highest price.
    any: bool,
}

type Kept = (String, Instant, Vec<RunnerOffer>);
static KEPT: Mutex<Vec<Kept>> = Mutex::new(Vec::new());

/// The companies of the model, from memory or asked for now. None when they
/// cannot be known.
pub(crate) fn read(config: &Config, key: &ApiKey) -> Option<Prices> {
    let routing = config.provider.routing.as_ref()?;
    let name = format!("{} {}", config.provider.base_url, config.model.trim());
    let kept = |all: &mut Vec<Kept>| {
        all.retain(|k| k.1.elapsed() < FRESH);
        all.iter().find(|k| k.0 == name).map(|k| k.2.clone())
    };
    let known = KEPT.lock().ok().and_then(|mut all| kept(&mut all));
    let offers = match known {
        Some(offers) => offers,
        None => {
            let quick = Config {
                idle_timeout: WAIT.min(config.idle_timeout),
                connect_timeout: WAIT.min(config.connect_timeout),
                ..config.clone()
            };
            let offers = list_runners(&quick, key).ok()?;
            if let Ok(mut all) = KEPT.lock() {
                if all.len() >= MOST_KEPT {
                    all.remove(0);
                }
                all.push((name, Instant::now(), offers.clone()));
            }
            offers
        }
    };
    Prices::new(config, &offers, !routing.takes_most())
}

impl Prices {
    fn new(config: &Config, offers: &[RunnerOffer], any: bool) -> Option<Prices> {
        let choice = &config.runners;
        let own = choice.wish == Wish::Own;
        let is = |o: &RunnerOffer, id: &str| {
            let rest = o.id.strip_prefix(id);
            rest.is_some_and(|r| r.is_empty() || r.starts_with('/'))
        };
        let among =
            |o: &RunnerOffer, list: &[crate::routing::Runner]| list.iter().any(|r| is(o, &r.id));
        let price = |o: &RunnerOffer| {
            Some(Price {
                prompt: o.prompt_price?,
                completion: o.completion_price?,
            })
        };
        let used = offers.iter().filter(|o| own && among(o, &choice.used));
        let chosen = used.filter_map(price).reduce(Price::or_more);
        let alone = chosen.is_some() && !choice.others;
        let all: Vec<Price> = offers
            .iter()
            .filter(|o| !alone && !(own && among(o, &choice.never)))
            .filter_map(price)
            .collect();
        let all = if alone { Vec::from_iter(chosen) } else { all };
        (!all.is_empty()).then_some(Prices { all, chosen, any })
    }

    /// Whichever company takes it, as after a refusal.
    pub fn widen(&mut self) -> bool {
        !std::mem::replace(&mut self.any, true)
    }

    /// The most to pay for a token and the longest answer, for a question
    /// of `asked` tokens, an answer of up to `longest` and `left` dollars.
    pub fn most(&self, asked: u64, longest: u32, left: f64) -> (Price, u32) {
        let cost = |p: &Price| p.of(asked, u64::from(longest));
        let mut all = self.all.clone();
        all.sort_by(|a, b| cost(a).total_cmp(&cost(b)));
        let enough = FEWEST.max(all.len().div_ceil(4));
        let paid = all.iter().filter(|p| cost(p) <= left).count();
        let taken = match self.any {
            true => all.len(),
            false => paid.max(enough).min(all.len()),
        };
        let none = Price {
            prompt: 0.0,
            completion: 0.0,
        };
        let taken = all[..taken].iter().copied().chain(self.chosen);
        let most = taken.fold(none, Price::or_more);
        if most.completion <= 0.0 {
            return (most, longest);
        }
        let tokens = (left - most.of(asked, 0)) / most.completion;
        (most, longest.min(tokens.max(0.0) as u32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::Provider;
    use crate::routing::{Runner, RunnerChoice};

    fn offer(id: &str, prompt: f64, completion: f64) -> RunnerOffer {
        RunnerOffer {
            id: id.into(),
            name: id.into(),
            prompt_price: Some(prompt * 1e-6),
            completion_price: Some(completion * 1e-6),
            speed: None,
            start: None,
            uptime: None,
            bits: None,
            keeps_nothing: None,
        }
    }

    /// As OpenRouter listed a model on 2026-12-24, every other company left
    /// out: the listed price is the first one.
    fn offers() -> Vec<RunnerOffer> {
        let all = [
            (0.012, 0.12),
            (0.02, 0.1),
            (0.034, 0.46),
            (0.036, 0.3),
            (0.06, 0.24),
            (0.075, 0.3),
            (0.1, 0.4),
            (0.12, 0.48),
            (0.15, 0.6),
            (0.3, 1.2),
            (0.55, 1.4),
            (0.9, 3.65),
        ];
        let one = |(i, (p, c)): (usize, &(f64, f64))| offer(&format!("c{i}"), *p, *c);
        all.iter().enumerate().map(one).collect()
    }

    fn config(choice: RunnerChoice) -> Config {
        Config {
            runners: choice,
            ..Config::for_provider(Provider::openrouter(), "a/b")
        }
    }

    #[test]
    fn no_company_can_make_a_question_dearer_than_its_limit() {
        let prices = Prices::new(&config(RunnerChoice::default()), &offers(), false).unwrap();
        for left in [0.0005, 0.004, 0.006, 0.05, 1.0] {
            for asked in [500, 3_700, 12_000] {
                let (most, tokens) = prices.most(asked, 16_000, left);
                let dearest = most.of(asked, u64::from(tokens));
                assert!(dearest <= left * 1.0001 || tokens == 0, "{left} {asked}");
            }
        }
        // The case that cost more than it should: $0.004 were left. The
        // answer is shorter, and enough companies are there for it.
        let (most, tokens) = prices.most(12_000, 16_000, 0.004);
        assert!((3_000..16_000).contains(&tokens), "{tokens}");
        assert!(most.completion < 0.5e-6);
        // With the usual limit all but the dearest can take it, at length.
        let (most, tokens) = prices.most(12_000, 16_000, 0.05);
        assert_eq!(tokens, 16_000);
        assert!((most.completion - 1.4e-6).abs() < 1e-12);
    }

    #[test]
    fn chosen_companies_stay_possible() {
        let runner = |id: &str| Runner {
            id: id.into(),
            name: id.into(),
        };
        let own = |used: &[&str], never: &[&str], others| RunnerChoice {
            wish: Wish::Own,
            used: used.iter().map(|i| runner(i)).collect(),
            never: never.iter().map(|i| runner(i)).collect(),
            others,
            keep_nothing: false,
        };
        let most = |choice, left| {
            let prices = Prices::new(&config(choice), &offers(), false).unwrap();
            prices.most(1_000, 16_000, left)
        };
        let (price, tokens) = most(own(&["c11"], &[], false), 0.01);
        assert!((price.completion - 3.65e-6).abs() < 1e-12 && tokens < 3_000);
        let (price, _) = most(own(&["c11"], &[], true), 0.01);
        assert!((price.completion - 3.65e-6).abs() < 1e-12);
        let (price, _) = most(own(&[], &["c10", "c11"], true), 1.0);
        assert!((price.completion - 1.2e-6).abs() < 1e-12);
        // Nobody to ask: no prices, and free ones have no limit.
        assert!(Prices::new(&config(RunnerChoice::default()), &[], false).is_none());
        let free = [offer("f", 0.0, 0.0)];
        let free = Prices::new(&config(RunnerChoice::default()), &free, false).unwrap();
        assert_eq!(free.most(9_000, 16_000, 0.0).1, 16_000);
    }
}
