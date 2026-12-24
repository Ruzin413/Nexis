//! New versions of Nexis: when to look for one, what the card says about it,
//! and when it is put in place. How that is done is in [`ed_update`].

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use ed_ui::updates::{Offer, OfferEvent, UpdateCard};
use ed_update::{Build, Error, Latest, Lock, Source, written_date};
use gpui::{App, AppContext, Context, Entity, EventEmitter, Global, SharedString, Task};

use crate::options::{ATTEMPT_OPTION, Options};

/// The first look waits until the window has its things together.
const AFTER_START: Duration = Duration::from_secs(5);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// How often the line of the download moves.
const STEP: Duration = Duration::from_millis(100);
/// An old program needs a moment to end before it can be taken away.
const LET_OLD_END: Duration = Duration::from_secs(10);
/// Of the options Nexis was started with, those that a restart keeps.
const KEPT: [&str; 3] = ["--data-dir=", "--update-from=", "--fake-ai"];
/// Given to the old program that is in its place again.
pub const WENT_BACK: &str = "--went-back";
pub const WENT_BACK_TEXT: &str =
    "The new version of Nexis did not start, so the one before is back. Nothing was lost.";

/// "build 1234, 24 December 2026"; empty for a program made by hand.
pub fn build_text() -> String {
    Build::this().map_or(String::new(), |b| text_of(b.number, b.date))
}

fn text_of(build: u32, date: &str) -> String {
    match written_date(date) {
        date if date.is_empty() => format!("build {build}"),
        date => format!("build {build}, {date}"),
    }
}

/// Where this program and its notes are.
#[derive(Clone)]
struct Place {
    program: PathBuf,
    data: PathBuf,
}

impl Place {
    fn of(data: Option<PathBuf>) -> Option<Self> {
        Some(Self {
            program: std::env::current_exe().ok()?,
            data: data?,
        })
    }

    fn folder(&self) -> &Path {
        self.program.parent().unwrap_or(Path::new("."))
    }
}

/// A new version that is here and is to be put in place.
#[derive(Clone)]
pub struct Waiting {
    place: Place,
    new: PathBuf,
    build: u32,
}

impl Waiting {
    /// Takes about a second: the new program is asked first whether it runs.
    pub fn put_in_place(&self) -> Result<(), Error> {
        let _lock = Lock::take(self.place.folder())?;
        let place = &self.place;
        ed_update::exchange(&place.program, &self.new, self.build, &place.data)
    }

    /// Starts what is in place now. This Nexis is about to end.
    pub fn start(&self) -> bool {
        let is_kept = |arg: &str| KEPT.iter().any(|kept| arg.starts_with(kept));
        start(&self.place.program, is_kept, None)
    }
}

/// Starts Nexis with those options of this one that `is_kept` takes.
fn start(program: &Path, is_kept: impl Fn(&str) -> bool, more: Option<&str>) -> bool {
    let options = std::env::args_os().skip(1);
    let kept = options.filter(|arg| is_kept(&arg.to_string_lossy()));
    Command::new(program).args(kept).args(more).spawn().is_ok()
}

/// It is put in place once the last window is closed.
struct AtClose(Waiting);

impl Global for AtClose {}

/// The last window is closed.
pub fn at_close(cx: &mut App) {
    if cx.has_global::<AtClose>() {
        let waiting = cx.remove_global::<AtClose>().0;
        // Nobody is there to read why not: the next look offers it again.
        let _ = waiting.put_in_place();
    }
}

/// What the first steps of a start have to do with a new version.
pub struct Start {
    place: Option<Place>,
    is_new: bool,
}

/// To be asked before anything that can fail. A new version that did not
/// start twice gives way to the old one, and this does not return.
pub fn starting(data: Option<PathBuf>) -> Start {
    let place = Place::of(data);
    let own = Build::this().map(|b| b.number);
    let state = place.as_ref().map_or(ed_update::Start::Usual, |place| {
        ed_update::starting(&place.program, own, &place.data)
    });
    if let (ed_update::Start::GoBack(_), Some(place)) = (state, &place)
        && start(
            &place.program,
            |arg| !arg.starts_with(ATTEMPT_OPTION),
            Some(WENT_BACK),
        )
    {
        std::process::exit(0);
    }
    Start {
        place,
        is_new: state == ed_update::Start::New,
    }
}

impl Start {
    /// The window stands with all that is in it.
    pub fn went_well(self, cx: &App) {
        let Some(place) = self.place else { return };
        let executor = cx.background_executor().clone();
        cx.background_spawn(async move {
            if self.is_new {
                ed_update::started_well(&place.program, &place.data);
            }
            executor.timer(LET_OLD_END).await;
            ed_update::tidy(&place.program, &place.data);
        })
        .detach();
    }
}

/// What the rest of the app hears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdatesEvent {
    /// The user said whether to look by itself.
    Look(bool),
    /// For the settings: what came of looking.
    Line(SharedString),
}

pub struct Updates {
    source: Source,
    own: u32,
    place: Place,
    /// Else there is only the way to the download page.
    can_install: bool,
    card: Entity<UpdateCard>,
    latest: Option<Latest>,
    waiting: Option<Waiting>,
    stop: Arc<AtomicBool>,
    looks: Task<()>,
}

impl EventEmitter<UpdatesEvent> for Updates {}

impl Updates {
    /// Nothing for a program that nobody made on GitHub: it has no number.
    pub fn new(options: &Options, data: Option<PathBuf>, cx: &mut App) -> Option<Entity<Self>> {
        let build = Build::this()?;
        let source = match &options.update_from {
            Some(address) => Source::local(address)?,
            None => build.source()?,
        };
        let place = Place::of(data)?;
        Some(cx.new(|cx| Self::with(source, build.number, place, cx)))
    }

    fn with(source: Source, own: u32, place: Place, cx: &mut Context<Self>) -> Self {
        let card = cx.new(|_| UpdateCard::default());
        cx.subscribe(&card, |this, _, event, cx| this.answer(*event, cx))
            .detach();
        Self {
            can_install: cfg!(windows) && ed_update::is_installed(&place.program),
            source,
            own,
            place,
            card,
            latest: None,
            waiting: None,
            stop: Arc::default(),
            looks: Task::ready(()),
        }
    }

    pub fn card(&self) -> Entity<UpdateCard> {
        self.card.clone()
    }

    /// What was downloaded and waits.
    pub fn waiting(&self) -> Option<Waiting> {
        self.waiting.clone()
    }

    fn show(&self, offer: Offer, cx: &mut Context<Self>) {
        self.card.update(cx, |card, cx| card.set(offer, cx));
    }

    pub fn failed(&self, error: &Error, cx: &mut Context<Self>) {
        self.show(Offer::Failed(error.to_string().into()), cx);
    }

    pub fn working(&self, cx: &mut Context<Self>) {
        self.show(Offer::Working, cx);
    }

    /// Back to the choice of when: the user did not want to close now.
    pub fn is_ready(&self, cx: &mut Context<Self>) {
        self.show(Offer::Ready, cx);
    }

    /// What the settings say: look by itself, do not, or ask first.
    pub fn set_looks(&mut self, look: Option<bool>, cx: &mut Context<Self>) {
        self.looks = match look {
            Some(true) => cx.spawn(async move |this, cx| {
                let mut wait = AFTER_START;
                loop {
                    cx.background_executor().timer(wait).await;
                    if this.update(cx, |this, cx| this.look(false, cx)).is_err() {
                        break;
                    }
                    wait = DAY;
                }
            }),
            _ => Task::ready(()),
        };
        let is_asking = *self.card.read(cx).offer() == Offer::Ask;
        match look {
            None => self.show(Offer::Ask, cx),
            Some(_) if is_asking => self.show(Offer::None, cx),
            Some(_) => {}
        }
    }

    /// Asks GitHub for the newest version. `by_hand` says also what is
    /// otherwise not worth a word.
    pub fn look(&mut self, by_hand: bool, cx: &mut Context<Self>) {
        let is_under_way = matches!(
            self.card.read(cx).offer(),
            Offer::Loading(_) | Offer::Ready | Offer::Waits | Offer::Working
        );
        if is_under_way {
            if by_hand {
                self.say("A new version is on its way already.", cx);
            }
            return;
        }
        if by_hand {
            self.say("Looking\u{2026}", cx);
        }
        let (source, own) = (self.source.clone(), self.own);
        let data = self.place.data.clone();
        let asked = cx.background_spawn(async move {
            (ed_update::check(&source, own), ed_update::skipped(&data))
        });
        cx.spawn(async move |this, cx| {
            let (found, skipped) = asked.await;
            let _ = this.update(cx, |this, cx| this.found(found, skipped, by_hand, cx));
        })
        .detach();
    }

    fn found(
        &mut self,
        found: Result<Option<Latest>, Error>,
        skipped: Option<u32>,
        by_hand: bool,
        cx: &mut Context<Self>,
    ) {
        match found {
            Ok(Some(latest)) => {
                let text = text_of(latest.build, &latest.date);
                if by_hand {
                    self.say(format!("There is a new version: {text}."), cx);
                }
                if by_hand || skipped != Some(latest.build) {
                    self.latest = Some(latest);
                    self.offer(cx);
                }
            }
            Ok(None) if by_hand => self.say("This is the newest version.", cx),
            Err(error) if by_hand => self.say(error.to_string(), cx),
            // No network, or GitHub is busy: the next look comes by itself.
            _ => {}
        }
    }

    fn offer(&self, cx: &mut Context<Self>) {
        let offer = self.latest.as_ref().map_or(Offer::None, |new| Offer::New {
            build: text_of(new.build, &new.date).into(),
            news: new.news.iter().cloned().map(Into::into).collect(),
            can_install: self.can_install,
        });
        self.show(offer, cx);
    }

    fn say(&self, line: impl Into<SharedString>, cx: &mut Context<Self>) {
        cx.emit(UpdatesEvent::Line(line.into()));
    }

    fn answer(&mut self, event: OfferEvent, cx: &mut Context<Self>) {
        match event {
            OfferEvent::Look(look) => {
                self.show(Offer::None, cx);
                cx.emit(UpdatesEvent::Look(look));
            }
            OfferEvent::Update => self.load(cx),
            OfferEvent::OpenPage => {
                self.show(Offer::None, cx);
                ed_ui::outside::open_url(self.source.page(), cx);
            }
            OfferEvent::Later => self.show(Offer::None, cx),
            OfferEvent::Skip => {
                if let Some(latest) = &self.latest {
                    ed_update::skip(&self.place.data, latest.build);
                }
                self.show(Offer::None, cx);
            }
            OfferEvent::Stop => self.stop.store(true, Ordering::Relaxed),
            OfferEvent::AtClose => {
                if let Some(waiting) = self.waiting.clone() {
                    cx.set_global(AtClose(waiting));
                    self.show(Offer::Waits, cx);
                    self.say("The new version is put in place when Nexis is closed.", cx);
                }
            }
            // The files answer it: they may hold unsaved work.
            OfferEvent::Restart => {}
        }
    }

    /// Loads the new version, beside all other work.
    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(latest) = self.latest.clone().filter(|_| self.can_install) else {
            return;
        };
        self.stop = Arc::default();
        let (stop, loaded) = (self.stop.clone(), Arc::new(AtomicU64::new(0)));
        let (source, own, place) = (self.source.clone(), self.own, self.place.clone());
        let (all, count) = (latest.program.size.max(1), loaded.clone());
        let (tell, hear) = mpsc::channel();
        cx.background_spawn(async move {
            let done = get(&source, own, latest, &place, |bytes| {
                count.store(bytes, Ordering::Relaxed);
                !stop.load(Ordering::Relaxed)
            });
            // Nobody hears it when Nexis ends.
            let _ = tell.send(done);
        })
        .detach();
        self.show(Offer::Loading(0.), cx);
        cx.spawn(async move |this, cx| {
            let done = loop {
                cx.background_executor().timer(STEP).await;
                match hear.try_recv() {
                    Ok(done) => break done,
                    Err(mpsc::TryRecvError::Disconnected) => break Err(Error::Damaged),
                    Err(mpsc::TryRecvError::Empty) => {}
                }
                // Whole percents: nothing is drawn in between.
                let share = loaded.load(Ordering::Relaxed) * 100 / all;
                let share = share.min(100) as f32 / 100.;
                let _ = this.update(cx, |this, cx| this.show(Offer::Loading(share), cx));
            };
            let _ = this.update(cx, |this, cx| match done {
                Ok(waiting) => {
                    this.waiting = Some(waiting);
                    this.show(Offer::Ready, cx);
                }
                Err(Error::Stopped) => this.offer(cx),
                Err(error) => this.failed(&error, cx),
            });
        })
        .detach();
    }
}

/// Loads `latest`. When a release is made anew just now, its files do not fit
/// what was read about them: then what is new now is loaded instead.
fn get(
    source: &Source,
    own: u32,
    latest: Latest,
    place: &Place,
    mut progress: impl FnMut(u64) -> bool,
) -> Result<Waiting, Error> {
    let _lock = Lock::take(place.folder())?;
    let load = |latest: &Latest, progress: &mut dyn FnMut(u64) -> bool| {
        let new = ed_update::download(source, &latest.program, place.folder(), progress)?;
        Ok(Waiting {
            place: place.clone(),
            new,
            build: latest.build,
        })
    };
    match load(&latest, &mut progress) {
        Err(error @ (Error::Damaged | Error::NotThere)) => match ed_update::check(source, own) {
            Ok(Some(now)) if now.build != latest.build => load(&now, &mut progress),
            _ => Err(error),
        },
        done => done,
    }
}
