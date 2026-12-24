//! The pictures the chat or the user asks for: the cards that bring them,
//! who paints, and what may be spent.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use ed_ai_client::{
    ApiKey, Config, Error, KeyNeed, PaintModel, Provider, paint_models, paint_service,
    usual_paint_model,
};
use ed_ai_tools::Wishes;
use ed_ui::Kind;
use ed_ui::ai_pictures::{PaintChange, PaintModels, PaintRow, PaintServiceRow, PaintState};
use ed_ui::ai_settings::KeyState;
use ed_ui::dialog::{Dialog, Input, Row};
use gpui::{Context, Entity, Focusable, SharedString, Subscription, Window, prelude::*};

use super::{Assistant, place};
use crate::ai::painting::{self, Chosen};
use crate::ai::settings;
use crate::wanted::{self, Desk, DeskEvent, Offer, Pages, within};

enum List {
    Loading(Receiver<Result<Vec<PaintModel>, Error>>),
    Failed(Error),
    Loaded(Vec<PaintModel>),
}

/// A card and what listens to it.
struct Card {
    desk: Entity<Desk>,
    _listens: Subscription,
}

#[derive(Default)]
pub(super) struct Painting {
    /// The card in the chat of each kind of file.
    cards: [Option<Card>; 4],
    /// The one of Insert > Picture, and the kind of its file.
    alone: Option<(Kind, Card)>,
    /// The models of a service, once asked for.
    list: Option<(String, List)>,
    /// Whether the key is there; read once, as it is asked for often.
    key: Option<(String, KeyState)>,
    /// Dollars spent on the open files.
    spent: [f64; 4],
    /// What was wrong with a change in the settings.
    problem: Option<String>,
    stop: Arc<AtomicBool>,
}

impl Drop for Painting {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Painting {
    pub(super) fn is_reading(&self) -> bool {
        matches!(self.list, Some((_, List::Loading(_))))
    }
}

impl Assistant {
    fn painter(&self) -> Option<(Chosen, Provider)> {
        let chosen = painting::chosen(&self.setup.store);
        let provider = chosen.provider(&self.services, |p| self.has_key(p))?;
        Some((chosen, provider))
    }

    fn paint_key(&mut self, chosen: &Chosen, provider: &Provider) -> KeyState {
        if !chosen.own_key {
            return self.keys.get(&provider.id).cloned().unwrap_or_default();
        }
        let of = chosen.key_of(provider);
        if let Some((id, state)) = &self.painting.key
            && *id == of.id
        {
            return state.clone();
        }
        let state = match self.setup.keys.load(&of) {
            Ok(Some(_)) => KeyState::Saved,
            Ok(None) => KeyState::Missing,
            Err(e) => KeyState::Failed(e.into()),
        };
        self.painting.key = Some((of.id, state.clone()));
        state
    }

    /// Who would paint and for how much, or why nobody can.
    fn paint_offer(&mut self) -> Result<Offer, String> {
        let Some((chosen, provider)) = self.painter() else {
            return Err("None of the services paints.".into());
        };
        let key = self.paint_key(&chosen, &provider);
        if provider.key_need == KeyNeed::Required && key != KeyState::Saved {
            return Err(format!("Needs a key for {}.", provider.name));
        }
        let model = chosen.model(&provider.id).cloned().or_else(|| {
            let list = match &self.painting.list {
                Some((id, List::Loaded(list))) if *id == provider.id => list,
                _ => return None,
            };
            usual_paint_model(list).cloned()
        });
        match (model, &self.painting.list) {
            (Some(m), _) => Ok(Offer {
                model: m.name,
                price: m.price,
                limit: chosen.limit,
                tries: chosen.tries,
            }),
            (None, Some((_, List::Loading(_)))) => Err("Looking for its models\u{2026}".into()),
            (None, _) => Err(format!("Choose a picture model of {}.", provider.name)),
        }
    }

    /// Asks for the models that paint and their prices.
    fn load_paint_models(&mut self, again: bool) {
        let Some((chosen, provider)) = self.painter() else {
            return;
        };
        let known = matches!(&self.painting.list, Some((id, list))
            if *id == provider.id && !(again && !matches!(list, List::Loading(_))));
        let key = self.paint_key(&chosen, &provider);
        let missing = provider.key_need == KeyNeed::Required && key != KeyState::Saved;
        if known || missing {
            return;
        }
        let key = self.setup.keys.load(&chosen.key_of(&provider));
        let key = key.ok().flatten().unwrap_or_else(|| ApiKey::new(""));
        let id = provider.id.clone();
        let config = Config::for_provider(provider, String::new());
        let (tx, rx) = channel();
        let stop = Arc::clone(&self.painting.stop);
        std::thread::spawn(move || {
            let _ = tx.send(paint_models(&config, &key, &stop));
        });
        self.painting.list = Some((id, List::Loading(rx)));
        self.polling_needed = true;
    }

    /// Reads what arrived. Returns whether something did.
    pub(super) fn poll_painting(&mut self) -> bool {
        let Some((id, list)) = &mut self.painting.list else {
            return false;
        };
        let List::Loading(rx) = list else {
            return false;
        };
        let new = match rx.try_recv() {
            Ok(Ok(models)) => List::Loaded(models),
            Ok(Err(e)) => List::Failed(e),
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => List::Failed(Error::ConnectionLost),
        };
        // The price of the chosen one may be another by now.
        if let List::Loaded(models) = &new {
            let mut chosen = painting::chosen(&self.setup.store);
            let now = chosen.model(id).and_then(|m| {
                let now = models.iter().find(|n| n.id == m.id)?;
                (now != m).then(|| now.clone())
            });
            if let Some(now) = now {
                chosen.set_model(id, now);
                let _ = painting::choose(&mut self.setup.store, &chosen);
            }
        }
        *list = new;
        true
    }

    // ---- The cards ----

    fn new_card(&mut self, kind: Kind, alone: bool, cx: &mut Context<Self>) -> Card {
        let pages = Pages {
            shell: self.shell.clone(),
            slides: self.deck.clone(),
            document: self.document.clone(),
            sheet: self.sheet.clone(),
        };
        let desk = cx.new(|cx| Desk::new(pages, kind, alone, cx));
        let _listens = cx.subscribe(&desk, move |this, desk, event, cx| {
            this.on_desk(kind, alone, &desk, event, cx);
        });
        Card { desk, _listens }
    }

    /// The model would like pictures: the card below the chat asks.
    pub(super) fn want_pictures(&mut self, kind: Kind, wishes: Wishes, cx: &mut Context<Self>) {
        let at = place(kind);
        if self.painting.cards[at].is_none() {
            let card = self.new_card(kind, false, cx);
            self.painting.cards[at] = Some(card);
        }
        self.load_paint_models(false);
        if let Some(card) = &self.painting.cards[at] {
            card.desk.update(cx, |d, cx| d.want(wishes, cx));
        }
    }

    /// Insert > Picture.
    pub(super) fn ask_picture(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        let card = self.new_card(kind, true, cx);
        let desk = card.desk.clone();
        self.painting.alone = Some((kind, card));
        self.load_paint_models(false);
        desk.update(cx, |d, cx| d.want_here(cx));
        self.refresh(cx);
        let (shown, stopped, entered) = (desk.clone(), desk.clone(), desk.clone());
        let form = Dialog::new(wanted::TITLE)
            .width(500.)
            .only_close()
            .beside_the_page()
            .on_cancel(move |_, _, cx| stopped.update(cx, |d, cx| d.stop(cx)))
            // The button "Close" is not what Enter means here.
            .on_enter(move |window, cx| entered.update(cx, |d, cx| d.enter(window, cx)))
            .rows([Row::wide(Input::own(move |_, _, _| shown.clone()))])
            .open(window, cx);
        let close = form.clone();
        window
            .subscribe(&desk, cx, move |_, event: &DeskEvent, window, cx| {
                if matches!(event, DeskEvent::Over | DeskEvent::Close) {
                    close.update(cx, |form, cx| form.close(window, cx));
                }
            })
            .detach();
        window.focus(&desk.focus_handle(cx), cx);
    }

    fn on_desk(
        &mut self,
        kind: Kind,
        alone: bool,
        desk: &Entity<Desk>,
        event: &DeskEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            DeskEvent::Paint(ids) => self.paint(kind, desk, ids, cx),
            DeskEvent::Spent(dollars) => {
                let spent = &mut self.painting.spent[place(kind)];
                *spent = (*spent + dollars).max(0.0);
                let spent = *spent;
                if let Some(path) = &self.documents[place(kind)].path
                    && let Err(e) = painting::set_spent(&mut self.setup.store, path, spent)
                {
                    self.setup.store_problem = Some(e);
                }
            }
            DeskEvent::Tries(n) => {
                let mut chosen = painting::chosen(&self.setup.store);
                chosen.tries = *n;
                if let Err(e) = painting::choose(&mut self.setup.store, &chosen) {
                    self.setup.store_problem = Some(e);
                }
            }
            DeskEvent::Turned => return self.chat.update(cx, |chat, _| chat.show_top_of_below()),
            DeskEvent::Over => {}
            DeskEvent::Close if !alone => self.painting.cards[place(kind)] = None,
            DeskEvent::Close => {}
        }
        self.refresh(cx);
    }

    /// The user said yes to the price of these.
    fn paint(&mut self, kind: Kind, desk: &Entity<Desk>, ids: &[u64], cx: &mut Context<Self>) {
        let offer = self.paint_offer();
        let Some((chosen, provider)) = self.painter() else {
            return;
        };
        let spent = self.painting.spent[place(kind)];
        let count = ids.len() * chosen.tries;
        let fits = |o: &Offer| within(o.limit, spent, count, o.price);
        if !offer.is_ok_and(|o| fits(&o)) {
            return;
        }
        let model = chosen.model(&provider.id).cloned();
        let model = model.or_else(|| match &self.painting.list {
            Some((_, List::Loaded(list))) => usual_paint_model(list).cloned(),
            _ => None,
        });
        let key = self.setup.keys.load(&chosen.key_of(&provider));
        let key = key.ok().flatten().unwrap_or_else(|| ApiKey::new(""));
        let Some(model) = model else {
            return;
        };
        let config = settings::config(&self.setup.store, provider, &model.id);
        desk.update(cx, |d, cx| d.paint(ids, &config, &key, cx));
    }

    /// Another file is open: its cards go, and it has its own costs.
    pub(super) fn forget_pictures(&mut self, kind: Kind) {
        self.painting.cards[place(kind)] = None;
        if self.painting.alone.as_ref().is_some_and(|a| a.0 == kind) {
            self.painting.alone = None;
        }
    }

    /// The file of this kind is another one, or has a name now.
    pub(super) fn count_costs(&mut self, kind: Kind, had_name: bool) {
        let at = place(kind);
        let Some(path) = &self.documents[at].path else {
            self.painting.spent[at] = 0.0;
            return;
        };
        let known = painting::spent(&self.setup.store, path);
        let now = &mut self.painting.spent[at];
        // What a new file cost before it was saved belongs to it.
        *now = if had_name || known > 0.0 { known } else { *now };
        let now = *now;
        if now != known {
            let _ = painting::set_spent(&mut self.setup.store, path, now);
        }
    }

    /// Tells the cards who paints, and shows the one of this page.
    pub(super) fn show_pictures(&mut self, cx: &mut Context<Self>) {
        let offer = match self.painting.cards.iter().any(Option::is_some)
            || self.painting.alone.is_some()
        {
            true => self.paint_offer(),
            false => return self.show_card_of(None, cx),
        };
        let spent = self.painting.spent;
        for kind in [Kind::Word, Kind::Excel, Kind::Presentation, Kind::Pdf] {
            let at = place(kind);
            let alone = self.painting.alone.as_ref().filter(|a| a.0 == kind);
            for card in self.painting.cards[at].iter().chain(alone.map(|a| &a.1)) {
                let offer = offer.clone();
                card.desk
                    .update(cx, |d, cx| d.set_offer(offer, spent[at], cx));
            }
        }
        let here = self.painting.cards[place(self.kind)].as_ref();
        self.show_card_of(here.map(|c| c.desk.clone()), cx);
    }

    fn show_card_of(&self, desk: Option<Entity<Desk>>, cx: &mut Context<Self>) {
        let below = desk.map(|d| (d.clone().into(), d.focus_handle(cx)));
        self.chat.update(cx, |chat, cx| chat.set_below(below, cx));
    }

    // ---- The settings ----

    pub(super) fn paint_state(&mut self) -> PaintState {
        let Some((chosen, provider)) = self.painter() else {
            return PaintState::default();
        };
        let key = self.paint_key(&chosen, &provider);
        let painters = self.services.iter();
        let painters = painters.filter(|p| paint_service(&p.id, p.custom).is_some());
        let services = painters.map(|p| PaintServiceRow {
            id: p.id.clone().into(),
            name: p.name.clone().into(),
            chosen: p.id == provider.id,
        });
        let models = match &self.painting.list {
            Some((id, list)) if *id == provider.id => match list {
                List::Loading(_) => PaintModels::Loading,
                List::Failed(e) => PaintModels::Failed(settings::explain(e, &provider).into()),
                List::Loaded(list) => {
                    let row = |m: &PaintModel| PaintRow {
                        id: m.id.clone().into(),
                        name: m.name.clone().into(),
                        price: match m.price {
                            Some(0.0) => "Free".into(),
                            Some(p) => format!("about {} a picture", settings::dollars(p)).into(),
                            None => "price not known".into(),
                        },
                    };
                    PaintModels::Loaded(list.iter().map(row).collect())
                }
            },
            _ => PaintModels::NotLoaded,
        };
        let usual = match &self.painting.list {
            Some((id, List::Loaded(list))) if *id == provider.id => usual_paint_model(list),
            _ => None,
        };
        let model = chosen.model(&provider.id).or(usual);
        let note = paint_service(&provider.id, provider.custom).and_then(|s| s.note);
        PaintState {
            services: services.collect(),
            service: provider.name.clone().into(),
            own_key: chosen.own_key,
            key,
            note: note.map(SharedString::from),
            models,
            selected: model.map(|m| m.id.clone().into()),
            limit: format!("{:.2}", chosen.limit).into(),
            problem: self.painting.problem.clone().map(Into::into),
        }
    }

    pub(super) fn change_painting(&mut self, change: &PaintChange) {
        let mut chosen = painting::chosen(&self.setup.store);
        self.painting.problem = None;
        let provider = self.painter().map(|p| p.1);
        let mut read = false;
        match change {
            PaintChange::Shown => read = true,
            PaintChange::Again => return self.load_paint_models(true),
            PaintChange::Service(id) => {
                chosen.service = Some(id.clone());
                read = true;
            }
            PaintChange::OwnKey(on) => {
                chosen.own_key = *on;
                self.painting.list = None;
                read = true;
            }
            PaintChange::SaveKey(key) => {
                let key = ApiKey::new(key.as_str());
                if let Some(provider) = provider.filter(|_| !key.is_empty()) {
                    let of = chosen.key_of(&provider);
                    if let Err(e) = self.setup.keys.save(&of, &key) {
                        self.painting.problem = Some(e);
                    }
                }
                self.painting.key = None;
                self.painting.list = None;
                read = true;
            }
            PaintChange::RemoveKey => {
                // The key of the chat is not taken away from here.
                if let Some(provider) = provider.filter(|_| chosen.own_key) {
                    let of = chosen.key_of(&provider);
                    if let Err(e) = self.setup.keys.remove(&of) {
                        self.painting.problem = Some(e);
                    }
                }
                self.painting.key = None;
                self.painting.list = None;
            }
            PaintChange::Model(id) => {
                let found = match (&provider, &self.painting.list) {
                    (Some(p), Some((of, List::Loaded(list)))) if *of == p.id => {
                        list.iter().find(|m| m.id == *id).cloned()
                    }
                    _ => None,
                };
                if let (Some(p), Some(model)) = (&provider, found) {
                    chosen.set_model(&p.id, model);
                }
            }
            PaintChange::Limit(text) => match painting::read_limit(text) {
                Some(limit) => chosen.limit = limit,
                None => {
                    self.painting.problem =
                        Some("Type the most a file may cost in dollars, such as 0.50.".into());
                }
            },
        }
        if let Err(e) = painting::choose(&mut self.setup.store, &chosen) {
            self.painting.problem = Some(e);
        }
        if read {
            self.load_paint_models(false);
        }
    }
}
