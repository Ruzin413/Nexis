//! Who runs the model: the choice as it is kept for each service and model,
//! the companies read from the service, and what the settings show of both.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use ed_ai_client::serde_json::{Map, Value, from_value, to_value};
use ed_ai_client::{
    ApiKey, Config, Error, Provider, Routing, Runner, RunnerChoice, RunnerOffer, Wish, list_runners,
};
use ed_store::Store;
use ed_ui::ai_runners::{Companies, CompanyList, CompanyRow, Mark, RunnerChange, Runners};

use super::settings::{explain, prices_text};

/// `{"openrouter": {"openai/gpt-4o": {"wish": "own", ...}}}`.
pub const RUNNERS: &str = "ai.runners";

fn all(store: &Store) -> Map<String, Value> {
    match store.get_setting(RUNNERS).ok().flatten() {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// The choice for a service's model; Automatic when there is none.
pub fn chosen(store: &Store, service: &str, model: &str) -> RunnerChoice {
    all(store)
        .get(service)
        .and_then(|models| models.get(model))
        .and_then(|choice| from_value(choice.clone()).ok())
        .unwrap_or_default()
}

pub fn choose(
    store: &mut Store,
    service: &str,
    model: &str,
    choice: &RunnerChoice,
) -> Result<(), String> {
    let mut map = all(store);
    let models = map
        .entry(service)
        .or_insert_with(|| Value::Object(Map::new()));
    if !models.is_object() {
        *models = Value::Object(Map::new());
    }
    if let Value::Object(models) = models {
        if *choice == RunnerChoice::default() {
            models.remove(model);
        } else {
            let choice = to_value(choice).map_err(|e| e.to_string())?;
            models.insert(model.to_owned(), choice);
        }
    }
    store
        .set_setting(RUNNERS, &Value::Object(map))
        .map_err(|e| format!("The choice of who runs the model could not be saved: {e}"))
}

/// The choice after a change in the settings. `offers` gives a company that
/// is chosen its name.
pub fn change(
    mut choice: RunnerChoice,
    change: &RunnerChange,
    routing: &Routing,
    offers: &[RunnerOffer],
) -> RunnerChoice {
    let runner = |id: &str| Runner {
        id: id.to_owned(),
        name: title(id, offers).unwrap_or_else(|| id.to_owned()),
    };
    let take = |list: &mut Vec<Runner>, id: &str| {
        let at = list.iter().position(|c| c.id == id);
        at.map(|at| list.remove(at))
    };
    match change {
        RunnerChange::Wish(at) => {
            if let Some(wish) = routing.wishes().get(*at) {
                choice.wish = *wish;
            }
        }
        RunnerChange::Use(id) => {
            let never = take(&mut choice.never, id);
            if take(&mut choice.used, id).is_none() {
                if !routing.takes_several() {
                    choice.used.clear();
                }
                choice.used.push(never.unwrap_or_else(|| runner(id)));
            }
        }
        RunnerChange::Never(id) => {
            let used = take(&mut choice.used, id);
            if take(&mut choice.never, id).is_none() {
                choice.never.push(used.unwrap_or_else(|| runner(id)));
            }
        }
        RunnerChange::Move { id, up } => {
            if let Some(at) = choice.used.iter().position(|c| c.id == *id) {
                let to = if *up { at.wrapping_sub(1) } else { at + 1 };
                if to < choice.used.len() {
                    choice.used.swap(at, to);
                }
            }
        }
        RunnerChange::Others(on) => choice.others = *on,
        RunnerChange::KeepNothing(on) => choice.keep_nothing = *on,
        RunnerChange::ReadAgain => {}
    }
    choice
}

/// A company's name. One that runs the model in several ways, such as in two
/// regions, is told apart by what follows its name in its id.
fn title(id: &str, offers: &[RunnerOffer]) -> Option<String> {
    let offer = offers.iter().find(|o| o.id == id)?;
    let same = offers.iter().filter(|o| o.name == offer.name).count();
    Some(match id.split_once('/') {
        Some((_, way)) if same > 1 => format!("{} ({way})", offer.name),
        _ => offer.name.clone(),
    })
}

/// "$0.03 in, $0.15 out per million tokens · 289 tokens a second · begins
/// after 0.2 s · up 99.9 % of the day · 4-bit".
fn detail(offer: &RunnerOffer) -> String {
    let short = |n: f64| {
        let text = format!("{n:.1}");
        text.strip_suffix(".0").map_or(text.clone(), str::to_owned)
    };
    let free = offer.prompt_price == Some(0.0) && offer.completion_price == Some(0.0);
    let price = if free {
        "Free".to_owned()
    } else {
        prices_text(offer.prompt_price, offer.completion_price)
    };
    // 99.96 is not 100.
    let uptime = |percent: f64| (percent * 10.0).floor() / 10.0;
    [
        Some(price).filter(|p| !p.is_empty()),
        offer.speed.map(|n| format!("{n:.0} tokens a second")),
        offer
            .start
            .map(|s| format!("begins after {} s", short(s.max(0.1)))),
        offer
            .uptime
            .map(|p| format!("up {} % of the day", short(uptime(p)))),
        offer.bits.map(|n| format!("{n}-bit")),
        (offer.keeps_nothing == Some(true)).then(|| "keeps nothing".to_owned()),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" \u{b7} ")
}

/// The companies of one model, as far as they were read.
#[derive(Default)]
struct List {
    offers: Vec<RunnerOffer>,
    /// `offers` is what the service said, not nothing.
    known: bool,
    reading: Option<Receiver<Result<Vec<RunnerOffer>, Error>>>,
    failed: Option<Error>,
}

/// The lists read since the start, by service and model.
#[derive(Default)]
pub struct Lists(HashMap<(String, String), List>);

impl Lists {
    pub fn offers(&self, service: &str, model: &str) -> &[RunnerOffer] {
        self.get(service, model)
            .map(|l| l.offers.as_slice())
            .unwrap_or_default()
    }

    fn get(&self, service: &str, model: &str) -> Option<&List> {
        self.0.get(&(service.to_owned(), model.to_owned()))
    }

    /// Asks the service on a thread of its own, unless it is being asked.
    pub fn read(&mut self, config: Config, key: ApiKey) {
        let name = (config.provider.id.clone(), config.model.clone());
        let list = self.0.entry(name).or_default();
        if list.reading.is_none() {
            let (tx, rx) = channel();
            thread::spawn(move || {
                let _ = tx.send(list_runners(&config, &key));
            });
            list.reading = Some(rx);
        }
    }

    /// Takes what has arrived. Returns whether that changed anything.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        for list in self.0.values_mut() {
            let Some(rx) = &list.reading else { continue };
            let answer = match rx.try_recv() {
                Ok(answer) => answer,
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => Err(Error::ConnectionLost),
            };
            list.reading = None;
            changed = true;
            match answer {
                Ok(offers) => {
                    *list = List {
                        offers,
                        known: true,
                        ..List::default()
                    }
                }
                // What was read before still helps.
                Err(e) => list.failed = Some(e),
            }
        }
        changed
    }

    pub fn is_reading(&self) -> bool {
        self.0.values().any(|l| l.reading.is_some())
    }

    /// What the settings show for a model, where the service has a choice.
    pub fn view(&self, provider: &Provider, model: &str, choice: &RunnerChoice) -> Option<Runners> {
        let routing = provider.routing.as_ref()?;
        let wishes = routing.wishes();
        // A wish the service does not take counts as none.
        let wish = wishes.iter().position(|w| *w == choice.wish).unwrap_or(0);
        let nothing = List::default();
        let list = self.get(&provider.id, model).unwrap_or(&nothing);
        let own = wishes[wish] == Wish::Own;
        let gone = |c: &Runner| list.known && list.offers.iter().all(|o| o.id != c.id);
        let alone = !(choice.others && routing.takes_several());
        let nobody = own && alone && !choice.used.is_empty() && choice.used.iter().all(gone);
        Some(Runners {
            wishes: wishes.iter().map(|w| wish_name(*w).into()).collect(),
            wish,
            about: about(wishes[wish], choice, routing, &provider.name).into(),
            warning: nobody.then(|| {
                "Nobody you chose runs this model any more, so requests will fail. Tick another one, or choose Automatic."
                    .into()
            }),
            companies: own.then(|| Companies {
                list: list.state(provider),
                rows: rows(list, choice, routing),
                others: routing.takes_several().then_some(choice.others),
                never: routing.takes_never(),
            }),
            keep_nothing: routing.takes_keep_nothing().then_some(choice.keep_nothing),
            keep_nothing_note: routing.keep_nothing_note.map(Into::into),
        })
    }
}

impl List {
    fn state(&self, provider: &Provider) -> CompanyList {
        if self.reading.is_some() {
            return CompanyList::Reading;
        }
        match &self.failed {
            Some(e) => {
                let why = match e {
                    Error::NotFound { .. } | Error::InvalidResponse { .. } => {
                        format!("{} does not say who runs this model.", provider.name)
                    }
                    e => explain(e, provider),
                };
                CompanyList::Failed(
                    format!(
                        "The companies could not be read, and your choice stays as it is. {why}"
                    )
                    .into(),
                )
            }
            None if !self.known => CompanyList::Read("Not read yet.".into()),
            None => {
                let names: HashSet<&str> = self.offers.iter().map(|o| o.name.as_str()).collect();
                CompanyList::Read(
                    match names.len() {
                        0 => format!("{} names nobody who runs this model.", provider.name),
                        1 => "1 company runs this model.".to_owned(),
                        n => format!("{n} companies run this model."),
                    }
                    .into(),
                )
            }
        }
    }
}

fn wish_name(wish: Wish) -> &'static str {
    match wish {
        Wish::Automatic => "Automatic",
        Wish::Cheapest => "Cheapest",
        Wish::Fastest => "Fastest",
        Wish::Quickest => "Quickest to begin",
        Wish::Own => "My choice",
    }
}

fn about(wish: Wish, choice: &RunnerChoice, routing: &Routing, name: &str) -> String {
    match wish {
        Wish::Automatic => format!(
            "{name} passes each request on to a company that runs the model, and picks a good one."
        ),
        Wish::Cheapest => "Companies with the lowest price are asked first.".into(),
        Wish::Fastest => "Companies that write the most words a second are asked first.".into(),
        Wish::Quickest => "Companies whose answers begin soonest are asked first.".into(),
        Wish::Own if choice.used.is_empty() => {
            format!("Tick the companies to use. Until then {name} picks one.")
        }
        Wish::Own if !routing.takes_several() => {
            "Only this company is asked. When it is down, the request fails.".into()
        }
        Wish::Own if choice.others => {
            format!(
                "Yours are asked first, in this order. When none can answer, {name} picks another one."
            )
        }
        Wish::Own => {
            "Only yours are asked, in this order. When none can answer, the request fails.".into()
        }
    }
}

/// The chosen companies in their order, then the others as the service lists
/// them, then those that are gone and marked as never.
fn rows(list: &List, choice: &RunnerChoice, routing: &Routing) -> Vec<CompanyRow> {
    let of = choice.used.len();
    let row = |id: &str, name: String, mark: Mark| {
        let offer = list.offers.iter().find(|o| o.id == id);
        CompanyRow {
            id: id.to_owned().into(),
            name: name.into(),
            detail: offer.map(detail).unwrap_or_default().into(),
            mark,
            gone: list.known && offer.is_none(),
        }
    };
    let name = |c: &Runner| title(&c.id, &list.offers).unwrap_or_else(|| c.name.clone());
    let never = |id: &str| routing.takes_never() && choice.never.iter().any(|c| c.id == id);
    let offered = |id: &str| list.offers.iter().any(|o| o.id == id);
    let used = choice.used.iter().enumerate();
    let used = used.map(|(place, c)| row(&c.id, name(c), Mark::Used { place, of }));
    let others = list
        .offers
        .iter()
        .filter(|o| choice.used.iter().all(|c| c.id != o.id))
        .map(|o| {
            let mark = if never(&o.id) {
                Mark::Never
            } else {
                Mark::None
            };
            let name = title(&o.id, &list.offers).unwrap_or_else(|| o.name.clone());
            row(&o.id, name, mark)
        });
    let gone = choice
        .never
        .iter()
        .filter(|c| never(&c.id) && !offered(&c.id))
        .map(|c| row(&c.id, name(c), Mark::Never));
    used.chain(others).chain(gone).collect()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::super::fake;
    use super::*;

    fn offer(id: &str, name: &str) -> RunnerOffer {
        RunnerOffer {
            id: id.into(),
            name: name.into(),
            prompt_price: Some(0.03e-6),
            completion_price: Some(0.15e-6),
            speed: Some(289.04),
            start: Some(0.22),
            uptime: Some(99.96),
            bits: Some(4),
            keeps_nothing: Some(true),
        }
    }

    fn router() -> Provider {
        Provider::openrouter()
    }

    fn press(
        choice: RunnerChoice,
        id: &str,
        service: &str,
        changes: &[RunnerChange],
    ) -> RunnerChoice {
        let routing = Provider::by_id(service).unwrap().routing.unwrap();
        let offers = [offer(id, "Company")];
        changes
            .iter()
            .fold(choice, |c, next| change(c, next, &routing, &offers))
    }

    fn ids(list: &[Runner]) -> Vec<&str> {
        list.iter().map(|c| c.id.as_str()).collect()
    }

    fn use_(id: &str) -> RunnerChange {
        RunnerChange::Use(id.into())
    }

    fn never(id: &str) -> RunnerChange {
        RunnerChange::Never(id.into())
    }

    #[test]
    fn companies_are_ticked_ordered_and_refused() {
        let up = |id: &str| RunnerChange::Move {
            id: id.into(),
            up: true,
        };
        let steps = [
            RunnerChange::Wish(4),
            use_("a"),
            use_("b"),
            use_("c"),
            up("c"),
        ];
        let c = press(RunnerChoice::default(), "a", "openrouter", &steps);
        assert_eq!(c.wish, Wish::Own);
        assert_eq!(ids(&c.used), ["a", "c", "b"]);
        assert_eq!(
            (c.used[0].name.as_str(), c.used[1].name.as_str()),
            ("Company", "c")
        );
        // The first goes no higher.
        let c = press(c, "a", "openrouter", &[up("a"), never("a"), use_("b")]);
        assert_eq!((ids(&c.used), ids(&c.never)), (vec!["c"], vec!["a"]));
        // Its name stays with it.
        let c = press(c, "x", "openrouter", &[use_("a")]);
        assert_eq!((ids(&c.used), c.never.len()), (vec!["c", "a"], 0));
        assert_eq!(c.used[1].name, "Company");
        let c = press(
            c,
            "x",
            "openrouter",
            &[never("b"), never("b"), RunnerChange::Wish(99)],
        );
        assert!(c.never.is_empty() && c.wish == Wish::Own);
        // Hugging Face takes one.
        let c = press(
            RunnerChoice::default(),
            "a",
            "huggingface",
            &[use_("a"), use_("b")],
        );
        assert_eq!(ids(&c.used), ["b"]);
    }

    #[test]
    fn a_choice_is_kept_for_each_service_and_model() {
        let mut store = Store::in_memory().unwrap();
        let steps = [
            RunnerChange::Wish(4),
            use_("a/fp4"),
            never("b"),
            RunnerChange::Others(false),
            RunnerChange::KeepNothing(true),
        ];
        let mine = press(RunnerChoice::default(), "a/fp4", "openrouter", &steps);
        choose(&mut store, "openrouter", "m/1", &mine).unwrap();
        let cheap = press(
            RunnerChoice::default(),
            "",
            "vercel",
            &[RunnerChange::Wish(1)],
        );
        choose(&mut store, "vercel", "m/1", &cheap).unwrap();
        assert_eq!(chosen(&store, "openrouter", "m/1"), mine);
        assert_eq!(chosen(&store, "vercel", "m/1").wish, Wish::Cheapest);
        assert_eq!(chosen(&store, "openrouter", "m/2"), RunnerChoice::default());
        let config = super::super::settings::config(&store, router(), "m/1");
        assert_eq!(config.runners, mine);
        choose(&mut store, "openrouter", "m/1", &RunnerChoice::default()).unwrap();
        assert_eq!(chosen(&store, "openrouter", "m/1"), RunnerChoice::default());
        assert_eq!(chosen(&store, "vercel", "m/1"), cheap);
        // Something else in its place is no choice.
        store.set_setting(RUNNERS, &"x".into()).unwrap();
        assert_eq!(chosen(&store, "vercel", "m/1"), RunnerChoice::default());
        choose(&mut store, "vercel", "m/1", &cheap).unwrap();
        assert_eq!(chosen(&store, "vercel", "m/1"), cheap);
    }

    #[test]
    fn a_company_in_plain_words() {
        assert_eq!(
            detail(&offer("a", "A")),
            "$0.03 in, $0.15 out per million tokens \u{b7} 289 tokens a second \u{b7} begins after 0.2 s \u{b7} up 99.9 % of the day \u{b7} 4-bit \u{b7} keeps nothing"
        );
        let silent = RunnerOffer {
            prompt_price: Some(0.0),
            completion_price: Some(0.0),
            speed: None,
            start: None,
            uptime: Some(100.0),
            bits: None,
            keeps_nothing: None,
            ..offer("a", "A")
        };
        assert_eq!(detail(&silent), "Free \u{b7} up 100 % of the day");
    }

    fn lists(list: List) -> Lists {
        Lists(HashMap::from([(("openrouter".into(), "m".into()), list)]))
    }

    #[test]
    fn what_was_chosen_stays_when_it_is_gone_or_not_known() {
        let steps = [
            RunnerChange::Wish(4),
            use_("old"),
            use_("base/us"),
            never("gone"),
            RunnerChange::Others(false),
        ];
        let choice = press(RunnerChoice::default(), "old", "openrouter", &steps);
        let offers = || {
            vec![
                offer("base", "Base"),
                offer("base/us", "Base"),
                offer("c", "C"),
            ]
        };
        let known = lists(List {
            offers: offers(),
            known: true,
            ..List::default()
        });
        let shown = |lists: &Lists, choice: &RunnerChoice| {
            let runners = lists.view(&router(), "m", choice).unwrap();
            let companies = runners.companies.clone().unwrap();
            let rows: Vec<(String, Mark, bool)> = companies
                .rows
                .iter()
                .map(|r| (r.name.to_string(), r.mark, r.gone))
                .collect();
            (rows, companies.list, runners)
        };
        let used = |place| Mark::Used { place, of: 2 };
        let row = |name: &str, mark, gone| (name.to_owned(), mark, gone);
        let (rows, _, runners) = shown(&known, &choice);
        assert_eq!(
            rows,
            [
                row("Company", used(0), true),
                row("Base (us)", used(1), false),
                row("Base", Mark::None, false),
                row("C", Mark::None, false),
                row("gone", Mark::Never, true),
            ]
        );
        assert_eq!(runners.warning, None);
        assert_eq!((runners.wish, runners.wishes.len()), (4, 5));

        // With only the one that is gone, requests would fail.
        let only_old = press(choice.clone(), "old", "openrouter", &[use_("base/us")]);
        assert!(shown(&known, &only_old).2.warning.is_some());
        let others = press(only_old, "old", "openrouter", &[RunnerChange::Others(true)]);
        assert_eq!(shown(&known, &others).2.warning, None);

        // Nothing read: nobody is called gone.
        let failed = lists(List {
            failed: Some(Error::NoConnection),
            ..List::default()
        });
        let (rows, state, runners) = shown(&failed, &choice);
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|r| !r.2) && runners.warning.is_none());
        let CompanyList::Failed(why) = state else {
            panic!("{state:?}")
        };
        assert!(
            why.contains("your choice stays") && why.contains("internet"),
            "{why}"
        );
        // Read before, and not again: the old list still shows.
        let stale = lists(List {
            offers: offers(),
            known: true,
            failed: Some(Error::Timeout),
            ..List::default()
        });
        assert_eq!(shown(&stale, &choice).0.len(), 5);
    }

    #[test]
    fn services_without_a_choice_show_none() {
        let openai = Provider::by_id("openai").unwrap();
        let none = Lists::default();
        assert!(none.view(&openai, "m", &RunnerChoice::default()).is_none());
        let face = Provider::by_id("huggingface").unwrap();
        let mine = press(RunnerChoice::default(), "a", "huggingface", &[use_("a")]);
        let mine = RunnerChoice {
            wish: Wish::Own,
            ..mine
        };
        let shown = none.view(&face, "m", &mine).unwrap();
        assert_eq!(shown.keep_nothing, None);
        let companies = shown.companies.unwrap();
        assert_eq!((companies.others, companies.never), (None, false));
        // A wish it does not take reads as Automatic, and is sent as that.
        let quickest = RunnerChoice {
            wish: Wish::Quickest,
            ..Default::default()
        };
        assert_eq!(none.view(&face, "m", &quickest).unwrap().wish, 0);
    }

    #[test]
    fn the_list_is_read_from_the_service() {
        let server = fake::start(Duration::ZERO).unwrap();
        let provider = Provider {
            base_url: server.base,
            ..router()
        };
        let mut lists = Lists::default();
        lists.read(
            Config::for_provider(provider, "fake/careful"),
            ApiKey::new("k"),
        );
        assert!(lists.is_reading());
        let began = Instant::now();
        while !lists.poll() {
            assert!(began.elapsed() < Duration::from_secs(20));
            thread::sleep(Duration::from_millis(5));
        }
        assert!(!lists.is_reading());
        let names: Vec<&str> = lists
            .offers("openrouter", "fake/careful")
            .iter()
            .map(|o| o.name.as_str())
            .collect();
        assert_eq!(names, fake::COMPANIES);
    }
}
