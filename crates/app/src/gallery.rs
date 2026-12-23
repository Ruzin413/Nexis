//! Templates: the place where one sees them all, and the short list on the
//! start page and under File > New.
//!
//! [`shelf`] knows them, [`pictures`] draws them. The pictures are drawn when
//! they come into view, away from the window's thread, so that the start of
//! Nexis does not wait for them.

mod creator;
mod page;
mod pictures;
mod sentence;
pub mod shelf;
mod strip;

pub(crate) use page::ask_about;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use ed_model::slides::Presentation;
use ed_slides::template::TemplateId;
use ed_ui::prompt::{Pressed, Prompt};
use ed_ui::shell::TemplateCommand;
use ed_ui::{FileCommand, Kind, Shell, ShellEvent};
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, RenderImage, ScrollHandle,
    WeakEntity, Window,
};

use shelf::{Entry, Source};

/// Pictures drawn at the same time.
const WORKERS: usize = 2;
/// Presentations kept for their other slides.
const KEPT: usize = 4;
/// Pictures kept; the oldest go first.
const MOST: usize = 160;

/// The slides of a template in one of its sets of colors, if it has any.
type Made = ((TemplateId, usize), Option<Arc<Presentation>>);

/// Slide `at` of a template in one of its sets of colors, so many pixels wide.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    id: TemplateId,
    set: usize,
    at: usize,
    across: usize,
}

/// The template one looks at closely.
#[derive(Clone, Debug, PartialEq)]
struct Chosen {
    id: TemplateId,
    set: usize,
    at: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filter {
    All,
    Of(Kind),
    Own,
}

pub struct Gallery {
    shell: WeakEntity<Shell>,
    focus: FocusHandle,
    search: Entity<Prompt>,
    folder: PathBuf,
    /// Empty until it was read, which begins when somebody looks.
    entries: Vec<Entry>,
    asked: bool,
    filter: Filter,
    /// Which of those shown the keyboard is on.
    at: usize,
    chosen: Option<Chosen>,
    scroll: ScrollHandle,
    pictures: HashMap<Key, Option<Arc<RenderImage>>>,
    /// In the order they were made.
    order: VecDeque<Key>,
    waiting: Vec<Key>,
    drawn_now: usize,
    made: VecDeque<Made>,
    /// A template is being created: the choices, and what comes of them.
    creator: Option<creator::Creator>,
    assistant: Option<WeakEntity<crate::ai::panel::Assistant>>,
    draft: Option<Entry>,
    draft_number: u64,
    /// Its slides before the last choice, by number and width, shown until
    /// the new ones are drawn.
    before: HashMap<(usize, usize), Arc<RenderImage>>,
}

impl Focusable for Gallery {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Makes the place and puts it in the window.
pub fn place(
    shell: &Entity<Shell>,
    folder: PathBuf,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Gallery> {
    let gallery = cx.new(|cx| Gallery::new(shell.downgrade(), folder, window, cx));
    let strip = cx.new(|cx| strip::Strip::new(gallery.clone(), cx));
    let focus = gallery.focus_handle(cx);
    shell.update(cx, |s, cx| {
        s.set_templates_page(gallery.clone().into(), focus, strip.into(), cx)
    });
    gallery
}

impl Gallery {
    fn new(
        shell: WeakEntity<Shell>,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| Prompt::search("Search templates", cx));
        cx.observe(&search, |this, _, cx| {
            this.at = 0;
            cx.notify();
        })
        .detach();
        cx.subscribe_in(
            &search,
            window,
            |this, _, key: &Pressed, window, cx| match key {
                Pressed::Enter => this.enter(window, cx),
                // From the words to the list.
                Pressed::Down => window.focus(&this.focus, cx),
                Pressed::Up => {}
            },
        )
        .detach();
        Gallery {
            shell,
            focus: cx.focus_handle(),
            search,
            folder,
            entries: Vec::new(),
            asked: false,
            filter: Filter::All,
            at: 0,
            chosen: None,
            scroll: ScrollHandle::new(),
            pictures: HashMap::new(),
            order: VecDeque::new(),
            waiting: Vec::new(),
            drawn_now: 0,
            made: VecDeque::new(),
            creator: None,
            assistant: None,
            draft: None,
            draft_number: 0,
            before: HashMap::new(),
        }
    }

    pub fn set_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        if self.folder != folder {
            self.folder = folder;
            self.reload(cx);
        }
    }

    /// The first time somebody looks.
    fn need(&mut self, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.asked, true) {
            self.reload(cx);
        }
    }

    /// Reads the folder again.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.asked = true;
        let folder = self.folder.clone();
        cx.spawn(async move |this, cx| {
            let read = cx.background_executor().spawn(async move {
                let mut all = shelf::ours();
                all.extend(shelf::own(&folder));
                all
            });
            let all = read.await;
            let _ = this.update(cx, |this, cx| {
                // Pictures of files that are not what they were go.
                let mut own: HashSet<TemplateId> = HashSet::new();
                for e in this.entries.iter().filter(|e| e.is_own()) {
                    let same = |n: &Entry| n.id == e.id && n.written == e.written;
                    if e.written.is_none() || !all.iter().any(same) {
                        own.insert(e.id.clone());
                    }
                }
                let own = |id: &TemplateId| own.contains(id);
                this.entries = all;
                this.made.retain(|(k, _)| !own(&k.0));
                let gone = this.pictures.extract_if(|k, _| own(&k.id));
                for image in gone.filter_map(|(_, image)| image) {
                    cx.drop_image(image, None);
                }
                this.order.retain(|k| !own(&k.id));
                let there = |id: &TemplateId| this.entries.iter().any(|e| e.id == *id);
                if this.chosen.as_ref().is_some_and(|c| !there(&c.id)) {
                    this.chosen = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn entry(&self, id: &TemplateId) -> Option<&Entry> {
        self.draft.iter().chain(&self.entries).find(|e| e.id == *id)
    }

    /// The picture, or `None` while it is being drawn. It is asked for when
    /// it is seen.
    fn picture(&mut self, key: Key, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        if let Some(there) = self.pictures.get(&key) {
            return there.clone();
        }
        let shows = self
            .entry(&key.id)
            .is_some_and(|e| e.kind == Kind::Presentation);
        if shows && !self.waiting.contains(&key) {
            self.waiting.push(key);
            self.draw_next(cx);
        }
        None
    }

    fn draw_next(&mut self, cx: &mut Context<Self>) {
        if self.drawn_now >= WORKERS || self.waiting.is_empty() {
            return;
        }
        let key = self.waiting.remove(0);
        let name = (key.id.clone(), key.set);
        let made = self.made.iter().find(|m| m.0 == name).map(|m| m.1.clone());
        let source = self.entry(&key.id).map(|e| e.source.clone());
        let Some(source) = source else {
            return self.draw_next(cx);
        };
        self.drawn_now += 1;
        // Stands for it meanwhile, so that it is not asked for again.
        self.pictures.insert(key.clone(), None);
        cx.spawn(async move |this, cx| {
            let (set, at, across) = (key.set, key.at, key.across);
            let work = cx.background_executor().spawn(async move {
                let pres = made.unwrap_or_else(|| shelf::slides(&source, set).map(Arc::new));
                let image = pres.as_ref().and_then(|p| pictures::draw(p, at, across));
                (pres, image)
            });
            let (pres, image) = work.await;
            let _ = this.update(cx, |this, cx| {
                this.drawn_now -= 1;
                if !this.made.iter().any(|m| m.0 == name) {
                    this.made.push_back((name, pres));
                    if this.made.len() > KEPT {
                        this.made.pop_front();
                    }
                }
                this.pictures.insert(key.clone(), image);
                this.order.push_back(key);
                while this.order.len() > MOST {
                    let old = this
                        .order
                        .pop_front()
                        .and_then(|k| this.pictures.remove(&k));
                    if let Some(image) = old.flatten() {
                        cx.drop_image(image, None);
                    }
                }
                this.draw_next(cx);
                cx.notify();
            });
        })
        .detach();
        // The other worker.
        self.draw_next(cx);
    }

    /// How many slides a template has, once it was made.
    fn count(&self, c: &Chosen) -> Option<usize> {
        let source = &self.entry(&c.id)?.source;
        if let Source::Recipe(r) = source {
            return Some(r.slides.len());
        }
        let made = self.made.iter().find(|m| m.0 == (c.id.clone(), c.set))?;
        made.1.as_ref().map(|p| p.slide_ids().len())
    }

    fn command(&self, command: TemplateCommand, cx: &mut Context<Self>) {
        let _ = self.shell.update(cx, |_, cx| {
            cx.emit(ShellEvent::File(FileCommand::Template(command)))
        });
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chosen = None;
        self.end_creator(cx);
        let _ = self.shell.update(cx, |s, cx| s.close_templates(window, cx));
        cx.notify();
    }

    /// Looks closely at one of them, in the place of its own.
    fn choose(&mut self, id: TemplateId, window: &mut Window, cx: &mut Context<Self>) {
        self.chosen = Some(Chosen { id, set: 0, at: 0 });
        let _ = self.shell.update(cx, |s, cx| s.show_templates(window, cx));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// The program in use.
    fn first(&self, cx: &App) -> Option<Kind> {
        let shell = self.shell.upgrade().filter(|s| !s.read(cx).is_home())?;
        Some(shell.read(cx).kind())
    }

    /// Looks closely at the one the keyboard is on.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.shown(self.first(cx), cx);
        if let Some(e) = shown.get(self.at) {
            self.choose(e.id.clone(), window, cx);
        }
    }

    /// Those that fit the filter and the words searched, the program in use
    /// first.
    fn shown(&self, first: Option<Kind>, cx: &App) -> Vec<Entry> {
        let words = self.search.read(cx).text().to_owned();
        let fits = |e: &&Entry| match self.filter {
            Filter::All => true,
            Filter::Of(kind) => e.kind == kind,
            Filter::Own => e.is_own(),
        };
        let all = self.entries.iter().filter(fits);
        let mut all: Vec<Entry> = all.filter(|e| e.about.has_words(&words)).cloned().collect();
        // Of each program the user's own come first.
        all.sort_by_key(|e| (Some(e.kind) != first, !e.is_own()));
        all
    }
}
