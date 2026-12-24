//! The card that asks where a picture is to come from, and brings it. The
//! chat shows it below the conversation, Insert > Picture in a dialog.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::mem::Discriminant;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{TryRecvError, channel};
use std::time::Duration;

use ed_ai_client::{
    ApiKey, Config, Error, FoundPhotos, License, Photo, PhotoWish, is_fitting, paint,
    photo_picture, photo_preview, photos_for,
};
use ed_ai_tools::{PictureKind, PictureWish, WishPlace, Wishes};
use ed_editor::rich::Figure;
use ed_grid::SheetView;
use ed_model::doc::{BlockId, Inline, Media};
use ed_model::slides::{ShapeId, ShapeKind, SlideId};
use ed_slides::slot::{Coming, Put};
use ed_ui::ai_more::AiPage;
use ed_ui::prompt::{Pressed, Prompt};
use ed_ui::settings::Section;
use ed_ui::{Kind, Shell};
use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, Image, PathPromptOptions,
    ScrollHandle, Subscription, WeakEntity, Window, prelude::*,
};

use super::choice::{Line, Lines, Source, State, icons_for, prompt, within};
use super::fitting;
use crate::ai::settings::dollars;
use crate::deck::SlidesView;
use crate::view::DocumentView;

/// How often what other threads did is looked at.
const POLL: Duration = Duration::from_millis(60);
/// Photos and icons shown at once.
pub(super) const SHOWN: usize = 12;
/// Small photos brought at a time.
const AT_ONCE: usize = 3;
const LARGEST_FILE: u64 = 64 << 20;
/// Of a picture of the file that is shown to choose from.
const LARGEST_SHOWN: usize = 4 << 20;
const IN_FILE: &str = "in this file: ";
const NO_PICTURE: &str = "What came is no picture Nexis can place, or it is too large.";

/// Who would paint, and what it costs.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub model: String,
    /// Dollars for one picture, where it is known.
    pub price: Option<f64>,
    /// Dollars that may be spent on one file.
    pub limit: f64,
    /// How many are painted to choose one from.
    pub tries: usize,
}

pub enum DeskEvent {
    /// The user agreed to the price of these.
    Paint(Vec<u64>),
    /// So many are to be painted for each, to choose from.
    Tries(usize),
    /// So many dollars were spent, or came back.
    Spent(f64),
    /// All pictures are in or not wanted.
    Over,
    /// The user does not want to see the card any more.
    Close,
    /// The card shows something else now, to be read from its top.
    Turned,
}

#[derive(Clone)]
pub struct Pages {
    pub shell: WeakEntity<Shell>,
    pub slides: Entity<SlidesView>,
    pub document: Entity<DocumentView>,
    pub sheet: Entity<SheetView>,
}

/// A picture that is in the file.
struct InUse {
    /// Such as "on slide 1".
    at: String,
    /// The name of its file, and its words for those who cannot see it.
    media: String,
    words: String,
}

/// Something that came for a line.
enum Arrived {
    Picture {
        bytes: Vec<u8>,
        /// The line to be shown with it.
        credit: Option<String>,
        /// Kept in the picture's data: who made it, and where it is.
        about: Option<String>,
        what: String,
    },
    Icon(&'static str),
}

/// A picture, if it is one, and what it cost.
type Came = (Option<Vec<u8>>, Option<f64>);

/// A picture that came, for the card, and its width by its height.
#[derive(Clone)]
pub(super) struct Shown {
    pub image: Arc<Image>,
    pub ratio: f32,
}

/// Several painted for one line.
#[derive(Default)]
struct Tried {
    left: usize,
    /// The picture, and what it cost.
    got: Vec<(Vec<u8>, Option<f64>)>,
    /// Why one did not come, when none did.
    failed: Option<String>,
}

/// Where it stands now.
#[derive(Clone)]
enum Stands {
    Slide(SlideId, Put),
    Figure(Figure),
}

pub struct Desk {
    pages: Pages,
    pub(super) kind: Kind,
    /// Opened with Insert > Picture, for one picture.
    pub(super) alone: bool,
    /// The painter, or why there is none, in words for the user.
    pub(super) offer: Result<Offer, String>,
    /// Dollars spent on this file so far.
    spent: f64,
    pub(super) lines: Lines,
    /// The line whose photos, icons or price are shown.
    pub(super) open: Option<u64>,
    /// The user is asked first how many of the pictures they want; those
    /// ticked off are in here.
    pub(super) how_many: bool,
    pub(super) unticked: HashSet<u64>,
    /// What came, to be seen in the card.
    pub(super) came: HashMap<u64, Shown>,
    tried: HashMap<u64, Tried>,
    /// The photo taken for each line, and how its picture looks.
    picked: HashMap<u64, Photo>,
    prints: HashMap<u64, u64>,
    /// How the pictures of the file look, by their names.
    known_prints: HashMap<String, Option<u64>>,
    /// What waits for the user's word, as it is there already.
    held: HashMap<u64, Arrived>,
    /// The user said that a picture may come twice for this line.
    may_repeat: HashSet<u64>,
    /// The painted ones to choose from, by their keys in `previews`.
    drafts: HashMap<String, (Vec<u8>, Option<f64>)>,
    /// Who painted them.
    painter: String,
    /// The next answer is for all that are not answered.
    pub(super) for_all: bool,
    /// Authors stand in a list at the end, not below each picture.
    pub(super) list_at_end: bool,
    /// Those named so far, for that list.
    named: Vec<String>,
    pub(super) words: Entity<Prompt>,
    pub(super) previews: HashMap<String, Option<Arc<Image>>>,
    found: HashMap<String, FoundPhotos>,
    /// Photos whose picture could not be brought, by their pages: they are
    /// not offered again.
    gone: HashSet<String>,
    stands: HashMap<u64, Stands>,
    /// What came before its slide was accepted.
    early: Vec<(u64, Arrived)>,
    /// Small photos still to be brought, and how many are on their way.
    waiting: Vec<Photo>,
    coming: usize,
    stop: Arc<AtomicBool>,
    next: u64,
    pub(super) focus: FocusHandle,
    pub(super) scroll: ScrollHandle,
    /// What the card showed when it was drawn last.
    pub(super) turned: Option<(u64, Discriminant<State>, bool)>,
    _watch: [Subscription; 2],
}

impl EventEmitter<DeskEvent> for Desk {}

impl Focusable for Desk {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What is looked for: the words of a wish and all it says about a year.
fn photo_wish(w: &PictureWish) -> PhotoWish {
    let searches = std::iter::once(&w.search).chain(&w.wider);
    PhotoWish {
        searches: searches.cloned().collect(),
        real: w.real,
        about: format!("{} {} {}", w.shows, w.why, w.alt),
    }
}

/// Why something did not come, in words for the user.
fn why(error: &Error, from: &str) -> String {
    match error {
        Error::NoConnection => format!("There is no connection to {from}."),
        Error::RateLimited {
            retry_after: None | Some(..60),
        } => {
            format!("{from} is busy just now. Try again in a moment, or choose another source.")
        }
        Error::RateLimited { .. } => {
            format!(
                "{from} has had enough questions for now. Try again later, or choose another source."
            )
        }
        Error::Cancelled => "Stopped.".into(),
        Error::TooLarge => "The picture is too large.".into(),
        other => format!("{from}: {other}"),
    }
}

impl Desk {
    pub fn new(pages: Pages, kind: Kind, alone: bool, cx: &mut Context<Self>) -> Self {
        let words = cx.new(|cx| Prompt::search("Other words", cx));
        cx.subscribe(&words, |this, _, pressed: &Pressed, cx| {
            if *pressed == Pressed::Enter {
                this.use_words(cx);
            }
        })
        .detach();
        cx.observe(&words, |_, _, cx| cx.notify()).detach();
        // A slide or paragraph that was only proposed may be there now.
        let watch = [
            cx.observe(&pages.slides, |this, _, cx| this.place_early(cx)),
            cx.observe(&pages.document, |this, _, cx| this.place_early(cx)),
        ];
        Self {
            pages,
            kind,
            alone,
            offer: Err("No service that paints is set up.".into()),
            spent: 0.0,
            lines: Lines::default(),
            open: None,
            how_many: false,
            unticked: HashSet::new(),
            came: HashMap::new(),
            tried: HashMap::new(),
            drafts: HashMap::new(),
            picked: HashMap::new(),
            prints: HashMap::new(),
            known_prints: HashMap::new(),
            held: HashMap::new(),
            may_repeat: HashSet::new(),
            painter: String::new(),
            for_all: false,
            list_at_end: false,
            named: Vec::new(),
            words,
            previews: HashMap::new(),
            found: HashMap::new(),
            gone: HashSet::new(),
            stands: HashMap::new(),
            early: Vec::new(),
            waiting: Vec::new(),
            coming: 0,
            stop: Arc::new(AtomicBool::new(false)),
            next: 0,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            turned: None,
            _watch: watch,
        }
    }

    /// Asks for these pictures too.
    pub fn want(&mut self, wishes: Wishes, cx: &mut Context<Self>) {
        // What is finished makes room for the new ones.
        if self.lines.is_over() {
            self.lines.list.clear();
            self.came.clear();
            self.open = None;
        }
        let first = self.lines.list.is_empty();
        if !wishes.style.is_empty() {
            self.lines.style = wishes.style;
        }
        for wish in wishes.pictures {
            self.next += 1;
            self.lines.list.push(Line {
                id: self.next,
                ratio: wish.ratio,
                wish,
                source: None,
                state: State::Ask,
                change: String::new(),
                note: None,
            });
        }
        self.how_many = first && self.lines.list.len() > 1;
        self.unticked.clear();
        cx.notify();
    }

    /// Those the user wants of all that were wished for; the others are not
    /// asked about again.
    pub(super) fn take_only(&mut self, ids: &[u64], window: &mut Window, cx: &mut Context<Self>) {
        self.how_many = false;
        let all: Vec<u64> = self.lines.list.iter().map(|l| l.id).collect();
        for id in all.into_iter().filter(|id| !ids.contains(id)) {
            self.leave_out(id, cx);
        }
        self.open = ids.first().copied();
        window.focus(&self.focus, cx);
        // Nothing is left to ask about.
        if ids.is_empty() {
            cx.emit(DeskEvent::Close);
        }
        cx.notify();
    }

    /// The user is content with the picture that came.
    pub(super) fn keep(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.lines.get(id) else {
            return;
        };
        if let State::Done(what) = &line.state {
            line.state = State::Kept(what.clone());
        }
        self.open = self.lines.after(id);
        window.focus(&self.focus, cx);
        self.finish_if_over(cx);
        cx.notify();
    }

    /// Closes the card: what is in its place stays.
    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        self.name_authors(cx);
        cx.emit(DeskEvent::Close);
    }

    /// The source of one picture for all others that wait, too. The user has
    /// seen what painting them costs.
    pub(super) fn same_for_rest(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let rest = self.lines.rest(id);
        let source = self.lines.get(id).and_then(|l| l.source);
        let Some(source) = source else { return };
        for id in &rest {
            if let Some(line) = self.lines.get(*id) {
                line.source = Some(source);
            }
            self.begin(*id, cx);
        }
        self.keep(id, window, cx);
        if source == Source::Painted {
            cx.emit(DeskEvent::Paint(rest));
        }
    }

    /// Shows where a picture stands in the file.
    pub(super) fn show_place(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.lines.get(id).map(|l| l.wish.place.clone());
        match place {
            Some(WishPlace::Slide { slide, .. }) => {
                self.pages.slides.update(cx, |v, cx| {
                    v.show_slide(SlideId(slide), window, cx);
                });
            }
            Some(WishPlace::Block(block)) => {
                self.pages.document.update(cx, |d, cx| {
                    d.show_block(BlockId(block), window, cx);
                });
            }
            _ => {}
        }
    }

    /// One picture where the user is, as Insert > Picture asks for it.
    pub fn want_here(&mut self, cx: &mut Context<Self>) {
        let mut ratio = 1.5;
        let place = match self.kind {
            Kind::Presentation => {
                let e = self.pages.slides.read(cx).editor();
                let Some(slide) = e.current_slide() else {
                    return;
                };
                let shape = e.empty_picture_place();
                ratio = e.slot_ratio(slide, shape);
                WishPlace::Slide {
                    slide: slide.0,
                    shape: shape.map(|s| s.0),
                }
            }
            Kind::Word => {
                let word = self.pages.document.read(cx).word();
                let Some(at) = word.map(|e| e.selection_range().1.block) else {
                    return;
                };
                WishPlace::Block(at.0)
            }
            Kind::Excel | Kind::Pdf => WishPlace::Cell(String::new()),
        };
        let one = PictureWish {
            place,
            ratio,
            shows: String::new(),
            why: String::new(),
            mood: String::new(),
            alt: String::new(),
            search: String::new(),
            wider: Vec::new(),
            kind: PictureKind::default(),
            real: false,
        };
        let wishes = Wishes {
            style: String::new(),
            pictures: vec![one],
        };
        self.want(wishes, cx);
    }

    /// Who would paint now, and what was spent on the file.
    pub fn set_offer(&mut self, offer: Result<Offer, String>, spent: f64, cx: &mut Context<Self>) {
        if self.offer != offer || self.spent != spent {
            (self.offer, self.spent) = (offer, spent);
            cx.notify();
        }
    }

    /// Ends what is under way: the user is asked again.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.stop.store(true, Ordering::Relaxed);
        self.stop = Arc::new(AtomicBool::new(false));
        let early = &self.early;
        for line in &mut self.lines.list {
            let chosen = early.iter().any(|(id, _)| *id == line.id);
            if matches!(line.state, State::Busy(_)) && !chosen {
                line.state = State::Ask;
            }
        }
        self.tried.clear();
        cx.notify();
    }

    /// Runs `work` on a thread of its own, then `done` here.
    fn away<T: Send + 'static>(
        &self,
        cx: &mut Context<Self>,
        work: impl FnOnce(&AtomicBool) -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let (tx, rx) = channel();
        let stop = Arc::clone(&self.stop);
        std::thread::spawn(move || {
            let _ = tx.send(work(&stop));
        });
        cx.spawn(async move |this, cx| {
            let result = loop {
                cx.background_executor().timer(POLL).await;
                match rx.try_recv() {
                    Ok(result) => break result,
                    Err(TryRecvError::Empty) if this.upgrade().is_some() => {}
                    Err(_) => return,
                }
            };
            let _ = this.update(cx, |this, cx| {
                done(this, result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn set(&mut self, id: u64, state: State) {
        let Some(line) = self.lines.get(id) else {
            return;
        };
        // Those not taken are thrown away.
        if let State::Tries(keys) = std::mem::replace(&mut line.state, state) {
            for key in &keys {
                self.drafts.remove(key);
                self.previews.remove(key);
            }
        }
    }

    /// The user's answer for a line, or for all that have none.
    pub fn answer(&mut self, id: u64, source: Source, window: &mut Window, cx: &mut Context<Self>) {
        if self.alone && source == Source::Mine {
            return self.insert_mine(window, cx);
        }
        let all: Vec<u64> = match self.for_all {
            true => {
                let open = |l: &&Line| matches!(l.state, State::Ask) || l.id == id;
                self.lines.list.iter().filter(open).map(|l| l.id).collect()
            }
            false => vec![id],
        };
        self.for_all = false;
        for id in all {
            if let Some(line) = self.lines.get(id) {
                line.source = Some(source);
            }
            self.begin(id, cx);
        }
        self.open = Some(id);
        let asks = self
            .current()
            .is_some_and(|l| matches!(l.state, State::Words));
        if asks {
            window.focus(&self.words.focus_handle(cx), cx);
        }
        cx.notify();
    }

    /// Goes to work for a line whose source is known.
    fn begin(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(line) = self.lines.get(id) else {
            return;
        };
        let source = line.source;
        let mine = source == Some(Source::Mine);
        if line.wish.shows.is_empty() && line.wish.search.is_empty() && !mine {
            line.state = State::Words;
            return;
        }
        match source {
            Some(Source::Mine) => {
                let there = self.in_file(cx);
                match there.is_empty() {
                    true => self.pick(id, cx),
                    false => self.set(id, State::Mine(there)),
                }
            }
            Some(Source::Icon) => self.icons(id),
            Some(Source::Photo) => {
                // Asked for once more, a service may answer this time.
                self.found.retain(|_, f| f.silent.is_empty());
                self.photos(id, cx);
            }
            Some(Source::Painted) => {
                let new = match &self.offer {
                    Ok(_) => State::Price,
                    Err(reason) => State::Failed(reason.clone()),
                };
                self.set(id, new);
            }
            None => {}
        }
    }

    /// The user's own files go in as they always did, several at once too.
    fn insert_mine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.kind {
            Kind::Presentation => {
                let slides = self.pages.slides.clone();
                slides.update(cx, |v, cx| v.choose_picture(window, cx));
            }
            Kind::Word => {
                let document = self.pages.document.clone();
                document.update(cx, |d, cx| d.choose_pictures(window, cx));
            }
            Kind::Excel => crate::sheet::choose_pictures(self.pages.sheet.clone(), cx),
            Kind::Pdf => {}
        }
        cx.emit(DeskEvent::Over);
    }

    fn media<'a>(&self, cx: &'a App) -> Option<&'a BTreeMap<String, Media>> {
        match self.kind {
            Kind::Presentation => Some(&self.pages.slides.read(cx).editor().presentation().media),
            Kind::Word => Some(&self.pages.document.read(cx).word()?.doc().media),
            Kind::Excel | Kind::Pdf => None,
        }
    }

    /// The pictures the file has already, small enough to be shown.
    fn in_file(&mut self, cx: &App) -> Vec<String> {
        let Some(media) = self.media(cx) else {
            return Vec::new();
        };
        let small = |m: &Media| m.bytes.len() <= LARGEST_SHOWN;
        let mut names = Vec::new();
        for (name, m) in media.iter().filter(|(_, m)| small(m)) {
            if names.len() == SHOWN {
                break;
            }
            let key = format!("{IN_FILE}{name}");
            let there = self.previews.entry(key.clone());
            if there.or_insert_with(|| shown(m.bytes.to_vec())).is_some() {
                names.push(key);
            }
        }
        names
    }

    /// One of the pictures of the file once more.
    pub fn take_mine(&mut self, id: u64, key: &str, cx: &mut Context<Self>) {
        let name = key.strip_prefix(IN_FILE).unwrap_or(key);
        let Some(there) = self.media(cx).and_then(|m| m.get(name)) else {
            return;
        };
        let new = Arrived::Picture {
            bytes: there.bytes.to_vec(),
            credit: None,
            about: None,
            what: "From this file".into(),
        };
        self.arrive(id, new, cx);
        cx.notify();
    }

    /// Back to the question for this one.
    pub fn ask_again(&mut self, id: u64, cx: &mut Context<Self>) {
        self.early.retain(|(other, _)| *other != id);
        self.set(id, State::Ask);
        self.open = Some(id);
        cx.notify();
    }

    /// The keys 1 to 4 answer now.
    pub(super) fn is_at_question(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    /// The price is asked again before it is painted again.
    pub(super) fn paint_again(&mut self, id: u64, cx: &mut Context<Self>) {
        self.set(id, State::Price);
        self.open = Some(id);
        cx.notify();
    }

    /// No picture here. One that came is taken out.
    pub fn leave_out(&mut self, id: u64, cx: &mut Context<Self>) {
        match self.stands.remove(&id) {
            Some(Stands::Slide(slide, put)) => self.pages.slides.update(cx, |v, cx| {
                let _ = v.edit_beside(|e| e.take_out(slide, &put));
                cx.notify();
            }),
            Some(Stands::Figure(figure)) => self.pages.document.update(cx, |d, cx| {
                if let Some(e) = d.word_mut() {
                    e.remove_figure(&figure);
                }
                cx.notify();
            }),
            None => {
                // The grey place itself is not left behind.
                let place = self.lines.get(id).map(|l| l.wish.place.clone());
                if let Some(WishPlace::Slide {
                    slide,
                    shape: Some(shape),
                }) = place
                {
                    let slide = SlideId(slide);
                    self.pages.slides.update(cx, |v, cx| {
                        let _ = v.edit_beside(|e| e.remove_empty(slide, ShapeId(shape)));
                        cx.notify();
                    });
                    // One chosen later stands where a slide has none.
                    self.stands.insert(id, Stands::Slide(slide, Put::default()));
                }
            }
        }
        self.early.retain(|(other, _)| *other != id);
        self.came.remove(&id);
        self.tried.remove(&id);
        self.picked.remove(&id);
        self.prints.remove(&id);
        self.held.remove(&id);
        self.set(id, State::Away);
        if self.open == Some(id) {
            self.open = self.lines.after(id);
        }
        self.finish_if_over(cx);
        cx.notify();
    }

    pub fn pick(&mut self, id: u64, cx: &mut Context<Self>) {
        self.set(id, State::Busy("Choose a picture\u{2026}"));
        let paths = ed_ui::outside::pick(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Choose a picture".into()),
            },
            cx,
        );
        cx.spawn(async move |this, cx| {
            let path = paths.await.and_then(|p| p.into_iter().next());
            let read = cx.background_executor().spawn(async move {
                let path = path?;
                let small = std::fs::metadata(&path).is_ok_and(|m| m.len() <= LARGEST_FILE);
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let name = name.into_owned();
                let bytes = small.then(|| std::fs::read(&path).ok()).flatten();
                Some((bytes.and_then(fitting::fitting), name))
            });
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                match read {
                    // Nothing chosen: the question stands again.
                    None => this.set(id, State::Ask),
                    Some((None, name)) => {
                        this.set(
                            id,
                            State::Failed(format!(
                                "{name} is not a picture Nexis can place, or it is too large."
                            )),
                        );
                    }
                    Some((Some(bytes), what)) => {
                        let new = Arrived::Picture {
                            bytes,
                            credit: None,
                            about: None,
                            what,
                        };
                        this.arrive(id, new, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn icons(&mut self, id: u64) {
        let Some(line) = self.lines.get(id) else {
            return;
        };
        line.state = State::Icons(icons_for(&line.wish.search, SHOWN));
    }

    fn photos(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(wish) = self.lines.get(id).map(|l| photo_wish(&l.wish)) else {
            return;
        };
        let words = wish.searches.join("\n");
        if let Some(found) = self.found.get(&words).cloned() {
            return self.show_photos(id, found, cx);
        }
        let looking = |l: &&Line| matches!(l.state, State::Busy(_));
        let many = self.lines.list.iter().filter(looking).count() >= 3;
        self.set(
            id,
            State::Busy(match many {
                true => "Looking for free photos. With many pictures it can take a minute\u{2026}",
                false => "Looking for free photos\u{2026}",
            }),
        );
        self.away(
            cx,
            move |stop| photos_for(&wish, stop),
            move |this, found, cx| match found {
                Ok(found) => {
                    this.found.insert(words, found.clone());
                    this.show_photos(id, found, cx);
                }
                Err(Error::Cancelled) => {}
                Err(e) => this.set(id, State::Failed(why(&e, "The photo service"))),
            },
        );
    }

    /// Where a photo stands already, or for which line it was taken.
    pub(super) fn photo_in_use(&self, id: u64, photo: &Photo, cx: &App) -> Option<String> {
        let own = self.own_media(id, cx);
        let mut there = self.in_use(cx).into_iter();
        let there = there.find(|u| Some(&u.media) != own.as_ref() && photo.is_told_in(&u.words));
        there.map(|u| u.at).or_else(|| {
            let mut other = self.picked.iter();
            let other = other.find(|(line, p)| **line != id && p.is_same(photo))?.0;
            let n = self.lines.list.iter().position(|l| l.id == *other)? + 1;
            Some(format!("taken for picture {n}"))
        })
    }

    fn show_photos(&mut self, id: u64, found: FoundPhotos, cx: &mut Context<Self>) {
        let FoundPhotos { photos, silent } = found;
        let is_gone = |p: &Photo| self.gone.contains(&p.page);
        if !photos.is_empty() && photos.iter().all(is_gone) {
            // More likely the connection than all of them.
            for p in &photos {
                self.gone.remove(&p.page);
                self.previews.remove(&p.preview);
            }
            let none = "Photos were found, but they could not be brought. Check the connection and try again.";
            return self.set(id, State::Failed(none.into()));
        }
        let found: Vec<Photo> = photos.into_iter().filter(|p| !is_gone(p)).collect();
        if found.is_empty() {
            let none =
                "No free photo was found for these words. Try others, such as a name and a year.";
            return self.set(id, State::Failed(none.into()));
        }
        let Some(wish) = self.lines.get(id).map(|l| photo_wish(&l.wish)) else {
            return;
        };
        // Never the same one twice, as long as there are others.
        let (mut used, fresh): (Vec<Photo>, Vec<Photo>) = found
            .into_iter()
            .partition(|p| self.photo_in_use(id, p, cx).is_some());
        let fitting = fresh.iter().filter(|p| is_fitting(p, &wish)).count();
        let note = match (fresh.len(), fitting) {
            (0, _) => Some(format!(
                "Only {} fitting free photos were found, and all are used already. Try other words, or take another source.",
                used.len()
            )),
            (_, 0) if wish.real => {
                Some("No photo of just this was found. These are about it.".to_owned())
            }
            _ => None,
        };
        // Fewer photos than there are have to have a reason.
        let silent = silent.first().map(|(service, reason)| {
            let name = service.name();
            eprintln!("{name} did not answer: {reason}");
            match reason {
                Error::RateLimited {
                    retry_after: Some(60..),
                } => format!("{name} takes no more searches for now, so there may be more photos."),
                _ => format!(
                    "{name} did not answer just now, so there may be more photos. Try again in a moment."
                ),
            }
        });
        let note = match (note, silent) {
            (Some(a), Some(b)) => Some(format!("{a} {b}")),
            (a, b) => a.or(b),
        };
        let mut shown = fresh;
        if shown.is_empty() {
            shown.append(&mut used);
        }
        shown.truncate(SHOWN);
        for photo in &shown {
            if self.previews.contains_key(&photo.preview) {
                continue;
            }
            self.previews.insert(photo.preview.clone(), None);
            self.waiting.insert(0, photo.clone());
        }
        if let Some(line) = self.lines.get(id) {
            line.note = note;
        }
        self.set(id, State::Photos(shown));
        self.bring_previews(cx);
    }

    /// The pictures that stand in the file.
    fn in_use(&self, cx: &App) -> Vec<InUse> {
        let mut out = Vec::new();
        match self.kind {
            Kind::Presentation => {
                let pres = self.pages.slides.read(cx).editor().presentation();
                for (n, id) in (1..).zip(pres.slide_ids()) {
                    let shapes = pres.slide(*id).map_or(&[][..], |s| &s.shapes);
                    for s in shapes {
                        if let ShapeKind::Picture(p) = &s.kind {
                            out.push(InUse {
                                at: format!("on slide {n}"),
                                media: p.media.clone(),
                                words: s.description.clone(),
                            });
                        }
                    }
                }
            }
            Kind::Word => {
                let Some(e) = self.pages.document.read(cx).word() else {
                    return out;
                };
                let doc = e.doc();
                let paragraphs = doc.blocks_in_order().into_iter();
                let paragraphs = paragraphs.filter_map(|b| doc.paragraph(b));
                for o in paragraphs.flat_map(|p| &p.text.objects) {
                    if let Inline::Image(i) = o {
                        out.push(InUse {
                            at: "in this document".into(),
                            media: i.media.clone(),
                            words: i.description.clone(),
                        });
                    }
                }
            }
            Kind::Excel | Kind::Pdf => {}
        }
        out
    }

    /// The file of the picture that came for a line, which another one may
    /// take the place of.
    fn own_media(&self, id: u64, cx: &App) -> Option<String> {
        match self.stands.get(&id)? {
            Stands::Slide(slide, put) => {
                let pres = self.pages.slides.read(cx).editor().presentation();
                match &pres.shape(*slide, put.shape?)?.kind {
                    ShapeKind::Picture(p) => Some(p.media.clone()),
                    _ => None,
                }
            }
            Stands::Figure(_) => None,
        }
    }

    /// Where a picture that looks like this one stands already.
    fn seen_before(&mut self, id: u64, print: u64, cx: &App) -> Option<String> {
        let own = self.own_media(id, cx);
        for used in self.in_use(cx) {
            if Some(&used.media) == own.as_ref() {
                continue;
            }
            let known = match self.known_prints.get(&used.media) {
                Some(known) => *known,
                None => {
                    let bytes = self.media(cx).and_then(|m| m.get(&used.media));
                    let known = bytes.and_then(|m| fitting::print(&m.bytes));
                    self.known_prints.insert(used.media.clone(), known);
                    known
                }
            };
            if known.is_some_and(|k| fitting::alike(k, print)) {
                return Some(format!("already {}", used.at));
            }
        }
        // One that waits for its slide.
        let mut others = self.early.iter().filter_map(|(line, _)| {
            let other = self.prints.get(line).filter(|_| *line != id)?;
            fitting::alike(*other, print).then_some(*line)
        });
        let other = others.next()?;
        let n = self.lines.list.iter().position(|l| l.id == other)? + 1;
        Some(format!("already taken for picture {n}"))
    }

    /// The user wants a picture that is there already once more, or not.
    pub(super) fn repeat(&mut self, id: u64, again: bool, cx: &mut Context<Self>) {
        let held = self.held.remove(&id);
        match held.filter(|_| again) {
            Some(new) => {
                self.may_repeat.insert(id);
                self.arrive(id, new, cx);
            }
            None => {
                self.picked.remove(&id);
                self.begin(id, cx);
            }
        }
        cx.notify();
    }

    /// A few at a time: the services are free and shared by all.
    fn bring_previews(&mut self, cx: &mut Context<Self>) {
        while self.coming < AT_ONCE
            && let Some(photo) = self.waiting.pop()
        {
            self.coming += 1;
            let name = photo.preview.clone();
            self.away(
                cx,
                move |stop| (photo_preview(&photo, stop), photo.page),
                move |this, (bytes, page), cx| {
                    this.coming -= 1;
                    match bytes.map(shown) {
                        Ok(Some(image)) => {
                            this.previews.insert(name, Some(image));
                        }
                        // The user stopped it: it is brought another time.
                        Err(Error::Cancelled) => {
                            this.previews.remove(&name);
                        }
                        // Nobody can choose what cannot be seen.
                        _ => this.drop_photo(&page, cx),
                    }
                    this.bring_previews(cx);
                },
            );
        }
    }

    /// Takes a photo out of what is offered, wherever it is.
    fn drop_photo(&mut self, page: &str, cx: &mut Context<Self>) {
        self.gone.insert(page.to_owned());
        let shows = |l: &&Line| match &l.state {
            State::Photos(all) => all.iter().any(|p| p.page == page),
            _ => false,
        };
        let lines: Vec<u64> = self.lines.list.iter().filter(shows).map(|l| l.id).collect();
        for id in lines {
            // Another one takes its place, if there is one.
            self.photos(id, cx);
        }
    }

    /// A photo that was chosen did not come: the others are shown again.
    fn no_photo(&mut self, id: u64, reason: &str, cx: &mut Context<Self>) {
        self.picked.remove(&id);
        self.photos(id, cx);
        if let Some(line) = self.lines.get(id)
            && matches!(line.state, State::Photos(_))
        {
            line.note = Some(reason.to_owned());
        }
    }

    /// Enter is the blue button.
    pub fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.words.focus_handle(cx).is_focused(window) || self.has_words(cx) {
            return self.use_words(cx);
        }
        if self.how_many {
            let all = self.lines.list.iter().map(|l| l.id);
            let ticked: Vec<u64> = all.filter(|id| !self.unticked.contains(id)).collect();
            // Without a tick no button is blue.
            if !ticked.is_empty() {
                self.take_only(&ticked, window, cx);
            }
            return;
        }
        let Some(line) = self.current() else { return };
        let id = line.id;
        if self.is_chosen(id) {
            if let Some(next) = self.next_to_choose(id) {
                self.go_to(next, window, cx);
            }
            return;
        }
        match line.state {
            State::Words => window.focus(&self.words.focus_handle(cx), cx),
            State::Mine(_) => self.pick(id, cx),
            State::Price => self.paint_all(id, cx),
            State::Done(_) => self.keep(id, window, cx),
            State::Twice(_) => self.repeat(id, false, cx),
            _ => {}
        }
    }

    /// Whether the user typed something that was not used yet.
    pub(super) fn has_words(&self, cx: &App) -> bool {
        let is_shown = self.current().is_some_and(|l| match l.state {
            State::Words | State::Photos(_) | State::Icons(_) | State::Price => true,
            State::Failed(_) => l.source != Some(Source::Mine),
            _ => false,
        });
        is_shown && !self.words.read(cx).text().trim().is_empty()
    }

    /// Goes on with what the user typed.
    pub(super) fn use_words(&mut self, cx: &mut Context<Self>) {
        let text = self.words.read(cx).text().to_owned();
        self.look_again(&text, cx);
    }

    /// The line that is open is searched for with other words.
    fn look_again(&mut self, words: &str, cx: &mut Context<Self>) {
        let words = words.trim().to_owned();
        let Some(id) = self.current().map(|l| l.id).filter(|_| !words.is_empty()) else {
            return;
        };
        let source = self.lines.get(id).and_then(|l| {
            match l.source {
                // The first words say what it is to show.
                _ if l.wish.shows.is_empty() => {
                    l.wish.shows = words.clone();
                    l.wish.alt = words.clone();
                    l.wish.search = words;
                }
                Some(Source::Painted) => l.change = words,
                _ => {
                    l.wish.search = words;
                    l.wish.wider.clear();
                }
            }
            l.source
        });
        self.words.update(cx, |p, cx| p.set_text("", cx));
        if source.is_some() {
            self.begin(id, cx);
        }
        cx.notify();
    }

    pub fn take_photo(&mut self, id: u64, photo: Photo, cx: &mut Context<Self>) {
        self.picked.insert(id, photo.clone());
        self.set(id, State::Busy("Bringing the photo\u{2026}"));
        self.away(
            cx,
            move |stop| {
                let bytes = photo_picture(&photo, fitting::fitting, stop);
                (bytes, photo)
            },
            move |this, (bytes, photo), cx| match bytes {
                // Nor in another size.
                Ok(None) => {
                    this.gone.insert(photo.page);
                    this.no_photo(
                        id,
                        "Nexis cannot place that photo. Please take another one.",
                        cx,
                    );
                }
                Ok(Some(bytes)) => {
                    let credit = photo.credit();
                    let new = Arrived::Picture {
                        bytes,
                        about: Some(format!("{credit}, {}", photo.page)),
                        what: credit.clone(),
                        // Free of all rights needs no line on the page.
                        credit: (photo.license != License::Free).then_some(credit),
                    };
                    this.arrive(id, new, cx);
                }
                Err(Error::Cancelled) => drop(this.picked.remove(&id)),
                // The connection or the time is wrong, not the photo.
                Err(
                    e @ (Error::NoConnection
                    | Error::ConnectionLost
                    | Error::Timeout
                    | Error::RateLimited { .. }),
                ) => {
                    this.no_photo(id, &why(&e, photo.service.name()), cx);
                }
                Err(_) => {
                    this.gone.insert(photo.page);
                    this.no_photo(
                        id,
                        "That photo could not be brought. Please take another one.",
                        cx,
                    );
                }
            },
        );
        cx.notify();
    }

    pub fn take_icon(&mut self, id: u64, name: &'static str, cx: &mut Context<Self>) {
        self.arrive(id, Arrived::Icon(name), cx);
        cx.notify();
    }

    /// The price of painting so many, or why it cannot be.
    pub(super) fn price(&self, count: usize) -> Result<Option<f64>, String> {
        let offer = self.offer.as_ref().map_err(Clone::clone)?;
        match within(offer.limit, self.spent, count, offer.price) {
            true => Ok(offer.price),
            false => Err(format!(
                "That is more than the {} one file may cost. You can change this in the settings.",
                dollars(offer.limit)
            )),
        }
    }

    /// Paints these, each on a thread of its own. The user said yes.
    pub fn paint(&mut self, ids: &[u64], config: &Config, key: &ApiKey, cx: &mut Context<Self>) {
        let expected = self.offer.as_ref().ok().and_then(|o| o.price);
        let expected = expected.unwrap_or(0.0);
        let tries = self.offer.as_ref().map_or(1, |o| o.tries.max(1));
        self.painter = config.model.clone();
        for &id in ids {
            let style = self.lines.style.clone();
            let Some(line) = self.lines.get(id) else {
                continue;
            };
            line.state = State::Busy("Painting\u{2026}");
            let (text, ratio) = (prompt(line, &style), line.ratio);
            self.tried.insert(
                id,
                Tried {
                    left: tries,
                    ..Tried::default()
                },
            );
            for n in 0..tries {
                // The same words twice may bring the same picture twice.
                let text = match n {
                    0 => text.clone(),
                    n => format!("{text} Another view, number {}.", n + 1),
                };
                // Counted when asked for, so that many at once cannot pass the
                // limit together.
                cx.emit(DeskEvent::Spent(expected));
                let (config, key) = (config.clone(), key.clone());
                let name = config.provider.name.clone();
                self.away(
                    cx,
                    move |stop| -> Result<Came, Error> {
                        let painted = paint(&config, &key, &text, ratio, stop)?;
                        Ok((fitting::fitting(painted.bytes), painted.cost))
                    },
                    move |this, painted: Result<Came, Error>, cx| {
                        let real = match &painted {
                            Ok((_, cost)) => cost.unwrap_or(expected),
                            // It may have been painted all the same.
                            Err(Error::Cancelled) => expected,
                            Err(_) => 0.0,
                        };
                        cx.emit(DeskEvent::Spent(real - expected));
                        let came = match painted {
                            Ok((Some(bytes), cost)) => Ok((bytes, cost)),
                            Ok((None, _)) => Err(NO_PICTURE.to_owned()),
                            Err(Error::Cancelled) => return,
                            Err(e) => Err(why(&e, &name)),
                        };
                        this.one_painted(id, came, cx);
                    },
                );
            }
        }
        cx.notify();
    }

    /// One of those painted for a line came, or did not.
    fn one_painted(
        &mut self,
        id: u64,
        came: Result<(Vec<u8>, Option<f64>), String>,
        cx: &mut Context<Self>,
    ) {
        let Some(tried) = self.tried.get_mut(&id) else {
            return;
        };
        tried.left = tried.left.saturating_sub(1);
        match came {
            Ok(one) => tried.got.push(one),
            Err(why) => tried.failed = Some(why),
        }
        if tried.left > 0 {
            return;
        }
        let Some(mut tried) = self.tried.remove(&id) else {
            return;
        };
        if tried.got.len() < 2 {
            return match tried.got.pop() {
                Some((bytes, cost)) => self.take_painted(id, bytes, cost, cx),
                None => self.set(id, State::Failed(tried.failed.unwrap_or_default())),
            };
        }
        let mut keys = Vec::new();
        for (n, one) in tried.got.into_iter().enumerate() {
            let key = format!("painted {id} {n}");
            self.previews.insert(key.clone(), shown(one.0.clone()));
            self.drafts.insert(key.clone(), one);
            keys.push(key);
        }
        self.set(id, State::Tries(keys));
    }

    /// The user took one of several; the others are thrown away.
    pub(super) fn take_try(&mut self, id: u64, key: &str, cx: &mut Context<Self>) {
        let taken = self.drafts.remove(key);
        if let Some((bytes, cost)) = taken {
            self.take_painted(id, bytes, cost, cx);
        }
        cx.notify();
    }

    fn take_painted(&mut self, id: u64, bytes: Vec<u8>, cost: Option<f64>, cx: &mut Context<Self>) {
        let cost = cost
            .map(|c| format!(", {}", dollars(c)))
            .unwrap_or_default();
        // Nobody shall take it for a photo.
        let real = self.lines.get(id).is_some_and(|l| l.wish.real);
        let new = Arrived::Picture {
            bytes,
            credit: real.then(|| "Painted by AI".to_owned()),
            about: real.then(|| "painted by AI, not a photo".to_owned()),
            what: format!("Painted by {}{cost}", self.painter),
        };
        self.arrive(id, new, cx);
    }

    /// Something came for a line: into its place, or kept until its slide
    /// is accepted.
    fn arrive(&mut self, id: u64, new: Arrived, cx: &mut Context<Self>) {
        let Some(line) = self.lines.get(id) else {
            return;
        };
        // The user said meanwhile that none is wanted.
        if matches!(line.state, State::Away) {
            return;
        }
        let place = line.wish.place.clone();
        let print = match &new {
            Arrived::Picture { bytes, .. } => fitting::print(bytes),
            Arrived::Icon(_) => None,
        };
        // Whatever brought it: the same picture twice is seldom meant.
        if let Some(print) = print.filter(|_| !self.may_repeat.contains(&id))
            && let Some(at) = self.seen_before(id, print, cx)
        {
            self.held.insert(id, new);
            return self.set(id, State::Twice(at));
        }
        match print {
            Some(print) => self.prints.insert(id, print),
            None => self.prints.remove(&id),
        };
        self.early.retain(|(other, _)| *other != id);
        if !self.has_place(id, cx) {
            self.early.push((id, new));
            let text = "Chosen. It comes in when you accept the change it belongs to.";
            return self.set(id, State::Busy(text));
        }
        let alt = self.lines.get(id).map(|l| l.wish.alt.clone());
        let alt = alt.unwrap_or_default();
        let picture = match &new {
            Arrived::Picture { bytes, .. } => seen(bytes),
            Arrived::Icon(_) => None,
        };
        let is_open = self.current().is_some_and(|l| l.id == id);
        match self.place(id, &place, &alt, new, cx) {
            Ok(what) => {
                match picture {
                    Some(picture) => drop(self.came.insert(id, picture)),
                    None => drop(self.came.remove(&id)),
                }
                // Alone in its dialog it is what the user asked for.
                self.set(
                    id,
                    match self.alone {
                        true => State::Kept(what),
                        false => State::Done(what),
                    },
                );
                // It stays in sight until the user says it is right.
                if is_open {
                    self.open = Some(id);
                }
                self.finish_if_over(cx);
            }
            Err(text) => self.set(id, State::Failed(text)),
        }
    }

    fn place_early(&mut self, cx: &mut Context<Self>) {
        // This runs with every change of the pages: pictures that still have
        // no slide are not looked at again.
        let all = std::mem::take(&mut self.early).into_iter();
        let (ready, waits) = all.partition(|(id, _)| self.has_place(*id, cx));
        self.early = waits;
        for (id, new) in ready {
            self.arrive(id, new, cx);
        }
    }

    /// Whether what a picture belongs to is in the file, not only proposed.
    fn has_place(&self, id: u64, cx: &App) -> bool {
        let line = self.lines.list.iter().find(|l| l.id == id);
        let there = line.is_some_and(|line| match &line.wish.place {
            WishPlace::Slide { slide, shape } => {
                let e = self.pages.slides.read(cx).editor();
                e.has_slot(SlideId(*slide), shape.map(ShapeId))
            }
            WishPlace::Block(block) => {
                let word = self.pages.document.read(cx).word();
                word.is_some_and(|e| e.doc().block(BlockId(*block)).is_some())
            }
            WishPlace::Cell(_) => true,
        });
        there || self.stands.contains_key(&id)
    }

    /// Whether it was chosen and waits until its slide is accepted.
    pub(super) fn is_chosen(&self, id: u64) -> bool {
        self.early.iter().any(|(other, _)| *other == id)
    }

    /// How many were chosen and wait so.
    pub(super) fn chosen(&self) -> usize {
        self.early.len()
    }

    /// The next picture the user still has to choose.
    pub(super) fn next_to_choose(&self, id: u64) -> Option<u64> {
        let list = &self.lines.list;
        let at = list.iter().position(|l| l.id == id)? + 1;
        let mut all = list[at..].iter().chain(&list[..at]);
        let next = all.find(|l| l.id != id && l.state.is_open() && !self.is_chosen(l.id));
        next.map(|l| l.id)
    }

    /// Goes to another picture; the keys answer for that one.
    pub(super) fn go_to(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.open = Some(id);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn place(
        &mut self,
        id: u64,
        place: &WishPlace,
        words: &str,
        new: Arrived,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        const NO: &str = "The picture could not be put in its place.";
        let (what, credit) = match &new {
            Arrived::Picture { what, credit, .. } => (what.clone(), credit.clone()),
            Arrived::Icon(name) => (
                format!("Icon \u{201c}{}\u{201d}", name.replace('-', " ")),
                None,
            ),
        };
        let below = credit.clone().filter(|_| !self.list_at_end);
        // Author, license and page stay with the picture wherever it goes.
        let alt = match &new {
            Arrived::Picture {
                about: Some(about), ..
            } => format!("{words} ({about})"),
            _ => words.to_owned(),
        };
        let before = self.stands.get(&id).cloned();
        let stands = match (place, new) {
            (WishPlace::Slide { slide, shape }, new) => {
                let put = match before {
                    Some(Stands::Slide(_, put)) => put,
                    _ => Put::default(),
                };
                let new = match new {
                    Arrived::Icon(name) => Coming::Icon(name),
                    Arrived::Picture { bytes, .. } => Coming::Picture {
                        bytes,
                        alt,
                        credit: below,
                    },
                };
                let (slide, slot) = (SlideId(*slide), shape.map(ShapeId));
                let put = self.pages.slides.update(cx, |v, cx| {
                    let put = v.edit_beside(|e| e.put_in_slot(slide, slot, &put, new));
                    cx.notify();
                    put
                });
                Some(Stands::Slide(slide, put.map_err(|_| NO)?))
            }
            (WishPlace::Block(block), Arrived::Picture { bytes, .. }) => {
                let figure = match before {
                    Some(Stands::Figure(figure)) => figure,
                    _ => Figure::default(),
                };
                let caption = match below {
                    Some(credit) => format!("{words} ({credit})"),
                    None => words.to_owned(),
                };
                let block = BlockId(*block);
                let put = self.pages.document.update(cx, |d, cx| {
                    let put = d
                        .word_mut()
                        .and_then(|e| e.put_figure(block, &figure, bytes, &alt, &caption));
                    cx.notify();
                    put
                });
                Some(Stands::Figure(put.ok_or(NO)?))
            }
            (WishPlace::Block(_), Arrived::Icon(name)) => {
                self.pages
                    .document
                    .update(cx, |d, cx| d.insert_icon(name, cx));
                None
            }
            (WishPlace::Cell(_), Arrived::Icon(name)) => {
                self.pages.sheet.update(cx, |s, cx| s.insert_icon(name, cx));
                None
            }
            (WishPlace::Cell(cell), Arrived::Picture { bytes, .. }) => {
                self.pages.sheet.update(cx, |s, cx| {
                    let book = s.book().workbook();
                    let at = ed_ai_tools::parse_cell(cell, book, s.selection_info().sheet);
                    if let Ok(at) = at {
                        s.set_sheet(at.sheet, cx);
                        s.select(ed_grid::nav::Rect::cell(at.first), cx);
                    }
                    s.insert_pictures(vec![(alt, bytes)], cx);
                });
                None
            }
        };
        if let Some(stands) = stands {
            self.stands.insert(id, stands);
        }
        let credit = credit.filter(|c| self.list_at_end && !self.named.contains(c));
        self.named.extend(credit);
        Ok(what)
    }

    /// All answered and in: the list of authors, if the user wants one.
    fn finish_if_over(&mut self, cx: &mut Context<Self>) {
        if !self.lines.is_over() {
            return;
        }
        self.name_authors(cx);
        cx.emit(DeskEvent::Over);
    }

    /// The list of authors at the end, if the user wants one.
    fn name_authors(&mut self, cx: &mut Context<Self>) {
        let names = std::mem::take(&mut self.named);
        if !names.is_empty() {
            const TITLE: &str = "Picture credits";
            match self.kind {
                Kind::Presentation => self.pages.slides.update(cx, |v, cx| {
                    let _ = v.editor_mut().add_credits(TITLE, &names);
                    cx.notify();
                }),
                Kind::Word => self.pages.document.update(cx, |d, cx| {
                    if let Some(e) = d.word_mut() {
                        e.add_at_end(TITLE, &names);
                    }
                    cx.notify();
                }),
                Kind::Excel | Kind::Pdf => {}
            }
        }
    }

    /// The page of the settings about pictures.
    pub(super) fn settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.pages.shell.update(cx, |shell, cx| {
            shell.open_settings(Section::Ai, window, cx);
            let ai = shell.settings().read(cx).ai();
            ai.update(cx, |ai, cx| ai.go_to(AiPage::Pictures, cx));
        });
        if self.alone {
            cx.emit(DeskEvent::Over);
        }
    }
}

/// A picture that came, for the card.
fn seen(bytes: &[u8]) -> Option<Shown> {
    let ratio = fitting::ratio(bytes)?;
    let image = shown(bytes.to_vec())?;
    Some(Shown { image, ratio })
}

/// A picture as the window shows it.
fn shown(bytes: Vec<u8>) -> Option<Arc<Image>> {
    let format = fitting::format(&bytes)?;
    fitting::can_show(&bytes).then(|| Arc::new(Image::from_bytes(format, bytes)))
}
