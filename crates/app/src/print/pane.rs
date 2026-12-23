//! The page for printing: what to print, on what, and how it will look.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use ed_model::doc::Doc;
use ed_model::sheet::{CellRange, Paper as SheetPaper, Workbook};
use ed_model::slides::Presentation;
use ed_pdf_read::Document;
use ed_print::{Abilities, Settings, Sides};
use ed_ui::controls::{check, choice, field, icon_button, label, muted, small_button};
use ed_ui::icons::icon;
use ed_ui::prompt::Prompt;
use ed_ui::theme::{self, rgb};
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Div, Entity, EventEmitter, FocusHandle,
    Focusable, KeyDownEvent, Pixels, Render, RenderImage, ScrollEvent, SharedString, Subscription,
    Task, Window, anchored, canvas, deferred, div, img, prelude::*, px,
};

use super::layout::{Choices, Side, Size, Slides, Which, number, pages_typed, sides};
use super::source::{Change, Scaling, Sheets, Source};
use super::work::{Watch, Worker, lying};

/// Drawn sides that are kept.
const KEPT: usize = 6;
const PANEL: f32 = 320.0;
/// Around the paper in the preview.
const ROOM: f32 = 24.0;
/// Printers that write a file and would ask for its name themselves.
static TO_FILE: [(&str, &str); 2] = [
    ("Microsoft Print to PDF", "pdf"),
    ("Microsoft XPS Document Writer", "oxps"),
];
/// Handed over while a job runs, how often the count is looked at.
const LOOK: Duration = Duration::from_millis(100);

/// What is to be printed.
pub enum Subject {
    Word(Box<Doc>),
    Slides(Box<Presentation>),
    Sheets(Box<OfWorkbook>),
    Pdf(Arc<Document>),
}

pub struct OfWorkbook {
    pub workbook: Arc<Workbook>,
    /// The sheet that shows.
    pub shown: usize,
    /// Its selected cells, if more than one.
    pub selected: Option<CellRange>,
    pub file: String,
    pub folder: String,
}

/// Printing ended, or the user goes back. The words are for a notice.
pub struct Leaves(pub Option<String>);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Part {
    #[default]
    ThisSheet,
    AllSheets,
    Selection,
}

/// The lists that open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum List {
    Printer,
    Slides,
    Sides,
    Paper,
    Scaling,
    Size,
    PerSheet,
}

/// An entry of a list.
#[derive(Clone, Debug, PartialEq)]
enum Pick {
    Printer(String),
    Slides(Slides),
    Sides(Sides),
    /// A place in the printer's papers.
    Paper(Option<usize>),
    Scaling(Scaling),
    Size(Size),
    PerSheet(u8),
}

enum State {
    Empty,
    Loading,
    Ready,
    Failed(String),
}

pub struct PrintPane {
    focus: FocusHandle,
    title: String,
    /// What the pages are made of again when a sheet's setup changes.
    book: Option<OfWorkbook>,
    is_slides: bool,
    part: Part,
    change: Change,
    choices: Choices,
    printers: Vec<String>,
    settings: Settings,
    abilities: Abilities,
    copies: Entity<Prompt>,
    typed: Entity<Prompt>,
    percent: Entity<Prompt>,
    worker: Option<Worker>,
    state: State,
    /// Pages in points.
    sizes: Vec<(f32, f32)>,
    /// The page of the document that was in sight.
    current: usize,
    sides: Result<Vec<Side>, String>,
    at: usize,
    zoomed: bool,
    /// With the width drawn; `None` where it did not work.
    images: HashMap<usize, (u32, Option<Arc<RenderImage>>)>,
    /// The side being drawn.
    asked: Option<(usize, u32)>,
    /// Counts what made the drawn sides out of date.
    round: usize,
    area: Bounds<Pixels>,
    list: Option<List>,
    job: Option<(Arc<Watch>, usize)>,
    problem: Option<String>,
    _load: Task<()>,
    _abilities: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Leaves> for PrintPane {}

impl Focusable for PrintPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The words of `Settings` in the lists.
fn sides_name(sides: Sides) -> &'static str {
    match sides {
        Sides::One => "One side",
        Sides::LongEdge => "Both sides, turned like a book",
        Sides::ShortEdge => "Both sides, turned like a calendar",
    }
}

fn slides_name(slides: Slides) -> String {
    match slides {
        Slides::Whole => "Whole-page slides".into(),
        Slides::Notes => "Slides with notes".into(),
        Slides::Handout(1) => "Handout, 1 slide".into(),
        Slides::Handout(3) => "Handout, 3 slides with lines".into(),
        Slides::Handout(n) => format!("Handout, {n} slides"),
    }
}

fn scaling_name(scaling: Scaling) -> &'static str {
    match scaling {
        Scaling::Own => "As set for the sheet",
        Scaling::Actual => "Actual size",
        Scaling::OnePage => "Sheet on one page",
        Scaling::AllColumns => "All columns on one page",
        Scaling::AllRows => "All rows on one page",
    }
}

fn size_name(size: Size) -> &'static str {
    match size {
        Size::Usual => "Actual size, smaller if needed",
        Size::Fill => "Fit to the paper",
        Size::Percent(_) => "Percent",
    }
}

fn per_sheet_name(n: u8) -> String {
    match n {
        1 => "1 page per sheet".into(),
        n => format!("{n} pages per sheet"),
    }
}

/// Copies the printer makes, and rounds made here: many printers that write
/// files make one only.
fn shared(copies: u32, able: u32) -> (u32, u32) {
    match copies <= able.max(1) {
        true => (copies, 1),
        false => (1, copies),
    }
}

impl PrintPane {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let copies = cx.new(|cx| Prompt::search("1", cx));
        let typed = cx.new(|cx| Prompt::search("Such as 2-5, 8", cx));
        let percent = cx.new(|cx| Prompt::search("100", cx));
        let subscriptions = vec![
            cx.observe(&copies, |_, _, cx| cx.notify()),
            cx.observe(&typed, |this, typed, cx| {
                let text = typed.read(cx).text().to_owned();
                let was = this.choices.which.clone();
                match text.trim().is_empty() {
                    false => this.choices.which = Which::Typed(text),
                    true if matches!(was, Which::Typed(_)) => this.choices.which = Which::All,
                    true => {}
                }
                if was != this.choices.which {
                    this.lay_out(cx);
                }
            }),
            cx.observe(&percent, |this, percent, cx| {
                let size = Size::Percent(percent_of(percent.read(cx).text()));
                if matches!(this.choices.size, Size::Percent(_)) && this.choices.size != size {
                    this.choices.size = size;
                    this.lay_out(cx);
                }
            }),
        ];
        PrintPane {
            focus: cx.focus_handle(),
            title: String::new(),
            book: None,
            is_slides: false,
            part: Part::default(),
            change: Change::default(),
            choices: Choices::default(),
            printers: Vec::new(),
            settings: Settings {
                collate: true,
                ..Settings::default()
            },
            abilities: Abilities::default(),
            copies,
            typed,
            percent,
            worker: None,
            state: State::Empty,
            sizes: Vec::new(),
            current: 0,
            sides: Ok(Vec::new()),
            at: 0,
            zoomed: false,
            images: HashMap::new(),
            asked: None,
            round: 0,
            area: Bounds::default(),
            list: None,
            job: None,
            problem: None,
            _load: Task::ready(()),
            _abilities: Task::ready(()),
            _subscriptions: subscriptions,
        }
    }

    /// Shows how `subject` prints; `current` is the page in sight. The
    /// printer stays the one used last.
    pub fn open(
        &mut self,
        subject: Subject,
        title: String,
        current: usize,
        cx: &mut Context<Self>,
    ) {
        self.close(cx);
        self.title = title;
        self.current = current;
        self.at = 0;
        self.part = Part::default();
        self.change = Change::default();
        self.is_slides = matches!(subject, Subject::Slides(_));
        self.choices = Choices {
            // Slides are made for a screen, not for a paper.
            size: if self.is_slides {
                Size::Fill
            } else {
                Size::Usual
            },
            ..Choices::default()
        };
        self.take_papers();
        self.problem = None;
        self.copies.update(cx, |p, cx| p.set_text("1", cx));
        self.typed.update(cx, |p, cx| p.set_text("", cx));
        self.worker = Some(Worker::start());
        let source = match subject {
            Subject::Word(doc) => Source::Word(doc),
            Subject::Slides(pres) => Source::Slides(pres),
            Subject::Pdf(document) => Source::Pdf(document),
            Subject::Sheets(book) => {
                self.book = Some(*book);
                match self.of_sheets() {
                    Some(source) => source,
                    None => return,
                }
            }
        };
        self.load(source, cx);
        self.find_printers(cx);
    }

    /// Lets go of the pages. A job that runs goes on.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.worker = None;
        self.book = None;
        self.list = None;
        self.zoomed = false;
        self.state = State::Empty;
        self.sizes.clear();
        self.sides = Ok(Vec::new());
        self.forget(cx);
    }

    pub fn is_open(&self) -> bool {
        !matches!(self.state, State::Empty)
    }

    fn forget(&mut self, cx: &mut Context<Self>) {
        self.round += 1;
        self.asked = None;
        for image in self.images.drain().filter_map(|(_, (_, image))| image) {
            cx.drop_image(image, None);
        }
        cx.notify();
    }

    fn of_sheets(&self) -> Option<Source> {
        let book = self.book.as_ref()?;
        let filled = |i: &usize| {
            let sheet = &book.workbook.sheets[*i];
            !sheet.cells.is_empty() || !sheet.drawings.is_empty()
        };
        let which = match self.part {
            Part::AllSheets => (0..book.workbook.sheets.len()).filter(filled).collect(),
            _ => vec![book.shown],
        };
        Some(Source::Sheets(Box::new(Sheets {
            workbook: book.workbook.clone(),
            which,
            only: match self.part {
                Part::Selection => book.selected.map(|cells| (book.shown, cells)),
                _ => None,
            },
            change: self.change,
            file: book.file.clone(),
            folder: book.folder.clone(),
        })))
    }

    fn load(&mut self, source: Source, cx: &mut Context<Self>) {
        let Some(worker) = &self.worker else {
            return;
        };
        let answer = worker.load(source);
        self.state = State::Loading;
        self._load = cx.spawn(async move |this, cx| {
            let waiting = cx.background_executor().spawn(async move { answer.recv() });
            let made = waiting.await;
            let _ = this.update(cx, |this, cx| {
                match made {
                    Ok(Ok(sizes)) => {
                        this.sizes = sizes;
                        this.state = State::Ready;
                    }
                    Ok(Err(why)) => this.state = State::Failed(why),
                    Err(_) => {
                        this.state = State::Failed("The pages could not be made.".into());
                    }
                }
                this.lay_out(cx);
            });
        });
        cx.notify();
    }

    /// The sheets are divided into pages anew.
    fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(source) = self.of_sheets() {
            self.load(source, cx);
        }
    }

    fn lay_out(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.state, State::Ready) {
            cx.notify();
            return;
        }
        self.sides = sides(&self.choices, &self.sizes, self.current);
        let last = self.sides.as_ref().map_or(0, Vec::len).saturating_sub(1);
        self.at = self.at.min(last);
        self.forget(cx);
    }

    fn find_printers(&mut self, cx: &mut Context<Self>) {
        let was = self.settings.printer.clone();
        self._abilities = cx.spawn(async move |this, cx| {
            let found = cx.background_executor().spawn(async move {
                let printers = ed_print::printers();
                let chosen = match printers.contains(&was) {
                    true => Some(was),
                    false => ed_print::default_printer(),
                };
                let chosen = chosen.or_else(|| printers.first().cloned());
                let able = chosen.as_deref().map(ed_print::abilities);
                (printers, chosen, able)
            });
            let (printers, chosen, able) = found.await;
            let _ = this.update(cx, |this, cx| {
                this.printers = printers;
                this.settings.printer = chosen.unwrap_or_default();
                this.take_abilities(able.unwrap_or(Ok(Abilities::default())), cx);
            });
        });
    }

    fn choose_printer(&mut self, name: String, cx: &mut Context<Self>) {
        self.settings.printer = name.clone();
        self._abilities = cx.spawn(async move |this, cx| {
            let asked = cx.background_executor();
            let able = asked.spawn(async move { ed_print::abilities(&name) }).await;
            let _ = this.update(cx, |this, cx| this.take_abilities(able, cx));
        });
    }

    fn take_abilities(&mut self, able: Result<Abilities, ed_print::Error>, cx: &mut Context<Self>) {
        self.problem = able.as_ref().err().map(|e| e.to_string());
        self.abilities = able.unwrap_or_default();
        if !self.abilities.both_sides {
            self.settings.sides = Sides::One;
        }
        self.settings.gray &= self.abilities.color;
        self.take_papers();
        self.lay_out(cx);
    }

    fn take_papers(&mut self) {
        let papers = self.abilities.papers.iter();
        self.choices.papers = papers.map(|p| (p.code, p.width, p.height)).collect();
        self.choices.usual = self.abilities.paper;
        if let Some((code, ..)) = self.choices.paper {
            let has = self.choices.papers.iter().find(|p| p.0 == code);
            self.choices.paper = has.copied();
        }
    }

    fn pick(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        self.list = None;
        match pick {
            Pick::Printer(name) => return self.choose_printer(name, cx),
            Pick::Slides(slides) => self.choices.slides = slides,
            Pick::Sides(sides) => self.settings.sides = sides,
            Pick::PerSheet(n) => self.choices.per_sheet = n,
            Pick::Size(Size::Percent(_)) => {
                let text = self.percent.read(cx).text().to_owned();
                self.choices.size = Size::Percent(percent_of(&text));
                window.focus(&self.percent.focus_handle(cx), cx);
            }
            Pick::Size(size) => self.choices.size = size,
            Pick::Scaling(scaling) => {
                self.change.scaling = scaling;
                return self.reload(cx);
            }
            Pick::Paper(place) => {
                let paper = place.and_then(|i| self.abilities.papers.get(i));
                self.choices.paper = paper.map(|p| (p.code, p.width, p.height));
                if self.book.is_some() {
                    self.change.paper = paper.map(|p| SheetPaper {
                        code: p.code,
                        own: Some((p.width.into(), p.height.into())),
                    });
                    return self.reload(cx);
                }
            }
        }
        self.lay_out(cx);
    }

    fn turn(&mut self, landscape: Option<bool>, cx: &mut Context<Self>) {
        self.choices.landscape = landscape;
        if self.book.is_some() {
            self.change.landscape = landscape;
            return self.reload(cx);
        }
        self.lay_out(cx);
    }

    fn count(&self) -> usize {
        self.sides.as_ref().map_or(0, Vec::len)
    }

    fn go(&mut self, to: usize, cx: &mut Context<Self>) {
        let to = to.min(self.count().saturating_sub(1));
        if self.at != to {
            self.at = to;
            cx.notify();
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        self.go(self.at.saturating_add_signed(by), cx);
    }

    fn copies(&self, cx: &App) -> Option<u32> {
        let n = number(self.copies.read(cx).text())?;
        (1..=999).contains(&n).then_some(n as u32)
    }

    fn change_copies(&mut self, by: i32, cx: &mut Context<Self>) {
        let n = self.copies(cx).unwrap_or(1).saturating_add_signed(by);
        let text = n.clamp(1, 999).to_string();
        self.copies.update(cx, |p, cx| p.set_text(&text, cx));
    }

    /// Why nothing can be printed now.
    fn blocked(&self, cx: &App) -> Option<String> {
        match (&self.state, &self.sides) {
            (State::Empty | State::Loading, _) => return Some("The pages are being made.".into()),
            (State::Failed(why), _) | (_, Err(why)) => return Some(why.clone()),
            _ => {}
        }
        if self.settings.printer.is_empty() {
            return Some("No printer was found on this computer.".into());
        }
        if self.copies(cx).is_none() {
            return Some("Type a number of copies between 1 and 999.".into());
        }
        None
    }

    fn print(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.job.is_some() || self.blocked(cx).is_some() {
            return;
        }
        let writes = TO_FILE.iter().find(|w| w.0 == self.settings.printer);
        let Some(&(_, ext)) = writes else {
            return self.start(None, cx);
        };
        let folder = self.book.as_ref().map(|b| PathBuf::from(&b.folder));
        let folder = folder
            .filter(|f| f.is_dir())
            .or_else(crate::files::documents);
        let name = format!("{}.{ext}", self.title);
        let asked = ed_ui::outside::pick_new(&folder.unwrap_or_default(), Some(&name), cx);
        cx.spawn_in(window, async move |this, cx| {
            if let Some(path) = asked.await {
                let path = crate::files::disk::with_ext(path, ext);
                let _ = this.update(cx, |this, cx| this.start(Some(path), cx));
            }
        })
        .detach();
    }

    fn start(&mut self, output: Option<PathBuf>, cx: &mut Context<Self>) {
        let (Some(worker), Ok(sides), Some(copies)) = (&self.worker, &self.sides, self.copies(cx))
        else {
            return;
        };
        let (own, times) = shared(copies, self.abilities.copies);
        let mut order = sides.clone();
        let mut times = times;
        if !self.settings.collate {
            // Each page so many times, then the next.
            let again = std::mem::replace(&mut times, 1) as usize;
            order = order
                .into_iter()
                .flat_map(|side| std::iter::repeat_n(side, again))
                .collect();
        }
        let total = order.len() * times as usize;
        let settings = Settings {
            title: self.title.clone(),
            copies: own,
            output,
            ..self.settings.clone()
        };
        let watch = Arc::new(Watch::default());
        let answer = worker.print(order, settings, times, watch.clone());
        self.job = Some((watch, total));
        self.problem = None;
        let title = self.title.clone();
        cx.spawn(async move |this, cx| {
            let done = loop {
                cx.background_executor().timer(LOOK).await;
                match answer.try_recv() {
                    Ok(done) => break done,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        // The count moved on.
                        if this.update(cx, |_, cx| cx.notify()).is_err() {
                            return;
                        }
                    }
                    Err(_) => break Err("Printing stopped unexpectedly.".into()),
                }
            };
            let _ = this.update(cx, |this, cx| {
                let cancelled = this
                    .job
                    .take()
                    .is_some_and(|(watch, _)| watch.cancel.load(Ordering::Relaxed));
                match done {
                    Ok(()) => cx.emit(Leaves(Some(format!(
                        "{title} was sent to {}.",
                        this.settings.printer
                    )))),
                    Err(_) if cancelled => {}
                    Err(why) => this.problem = Some(why),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Asks for the first side that is missing: the one that shows, then its
    /// neighbors.
    fn fetch(&mut self, scale_factor: f32, cx: &mut Context<Self>) {
        let (Some(worker), Ok(sides), State::Ready, None, None) = (
            &self.worker,
            &self.sides,
            &self.state,
            self.asked,
            &self.job,
        ) else {
            return;
        };
        let near = [Some(self.at), Some(self.at + 1), self.at.checked_sub(1)];
        let next = near.into_iter().flatten().find_map(|i| {
            let side = sides.get(i)?;
            let width = (self.shown(side)?.0 * scale_factor).round().max(1.0) as u32;
            let known = self.images.get(&i).is_some_and(|(w, _)| *w == width);
            (!known).then_some((i, width, side.clone()))
        });
        let Some((i, width, side)) = next else {
            return;
        };
        self.asked = Some((i, width));
        let answer = worker.show(side, width);
        let round = self.round;
        cx.spawn(async move |this, cx| {
            let waiting = cx.background_executor().spawn(async move { answer.recv() });
            let image = waiting.await.ok().flatten();
            let _ = this.update(cx, |this, cx| {
                if this.round != round {
                    if let Some(image) = image {
                        cx.drop_image(image, None);
                    }
                    return;
                }
                this.asked = None;
                if let Some((_, Some(old))) = this.images.insert(i, (width, image)) {
                    cx.drop_image(old, None);
                }
                while this.images.len() > KEPT {
                    let far = this.images.keys().max_by_key(|k| k.abs_diff(this.at));
                    let Some(far) = far.copied() else {
                        break;
                    };
                    if let Some((_, Some(old))) = this.images.remove(&far) {
                        cx.drop_image(old, None);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Width and height of a side in the preview, in pixels of the window.
    fn shown(&self, side: &Side) -> Option<(f32, f32)> {
        let room = (
            self.area.size.width.as_f32() - 2.0 * ROOM,
            self.area.size.height.as_f32() - 2.0 * ROOM,
        );
        if room.0 < 20.0 || room.1 < 20.0 {
            return None;
        }
        let (w, h) = lying(side);
        let fit = (room.0 / w.max(1.0)).min(room.1 / h.max(1.0));
        // Close enough to read: a little more than the width of the page.
        let scale = match self.zoomed {
            true => (fit * 2.0).max(4.0 / 3.0),
            false => fit,
        };
        Some((w * scale, h * scale))
    }

    fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &e.keystroke;
        if keys.modifiers.control || keys.modifiers.alt || keys.modifiers.platform {
            return;
        }
        match keys.key.as_str() {
            "pagedown" | "right" | "down" => self.step(1, cx),
            "pageup" | "left" | "up" => self.step(-1, cx),
            "home" => self.go(0, cx),
            "end" => self.go(usize::MAX, cx),
            "enter" => self.print(window, cx),
            "escape" if self.list.is_some() => {
                self.list = None;
                cx.notify();
            }
            "escape" => cx.emit(Leaves(None)),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// A box with the present choice that opens a list below it.
    fn drop(
        &self,
        list: List,
        shown: impl Into<SharedString>,
        entries: Vec<(SharedString, Pick, bool)>,
        cx: &mut Context<Self>,
    ) -> Div {
        let open = self.list == Some(list);
        let menu = open.then(|| {
            let rows = entries
                .into_iter()
                .enumerate()
                .map(|(i, (text, pick, on))| {
                    div()
                        .id(("print-entry", i))
                        .px_3()
                        .py_1()
                        .cursor_pointer()
                        .when(on, |d| d.bg(rgb(theme::SELECTED)))
                        .when(!on, |d| d.hover(|s| s.bg(rgb(theme::HOVER))))
                        .child(text)
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.pick(pick.clone(), window, cx)
                        }))
                });
            let rows: Vec<_> = rows.collect();
            let frame = div()
                .id("print-list")
                .occlude()
                .w(px(PANEL - 40.0))
                .max_h(px(360.0))
                .overflow_y_scroll()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .bg(rgb(theme::SURFACE))
                .shadow_md()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.list = None;
                    cx.notify();
                }))
                .children(rows);
            deferred(anchored().snap_to_window().child(frame)).with_priority(1)
        });
        div()
            .child(
                div()
                    .id(("print-drop", list as usize))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if open { theme::FOCUS } else { theme::BORDER }))
                    .bg(rgb(theme::SURFACE))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::HOVER)))
                    .child(div().flex_1().min_w_0().truncate().child(shown.into()))
                    .child(icon("chevron-down", 14.0, theme::MUTED))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.list = (this.list != Some(list)).then_some(list);
                        cx.notify();
                    })),
            )
            .children(menu)
    }

    fn row(text: &'static str, control: impl IntoElement) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(label(text))
            .child(control)
    }

    fn panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let blocked = self.blocked(cx);
        let copies = div()
            .flex()
            .items_center()
            .gap_1()
            .child(div().w(px(64.)).flex().child(field(self.copies.clone())))
            .child(
                icon_button("fewer-copies", "minus")
                    .on_click(cx.listener(|this, _, _, cx| this.change_copies(-1, cx))),
            )
            .child(
                icon_button("more-copies", "plus")
                    .on_click(cx.listener(|this, _, _, cx| this.change_copies(1, cx))),
            );
        let button = match &self.job {
            Some((watch, total)) => {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(muted(format!(
                        "Printing side {} of {total}\u{2026}",
                        (watch.done.load(Ordering::Relaxed) + 1).min(*total)
                    )))
                    .child(div().flex().child(
                        small_button("cancel-print", "Cancel", false).on_click(cx.listener(
                            |this, _, _, cx| {
                                if let Some((watch, _)) = &this.job {
                                    watch.cancel.store(true, Ordering::Relaxed);
                                }
                                cx.notify();
                            },
                        )),
                    ))
            }
            None => div().flex().child(
                div()
                    .id("print-now")
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_5()
                    .py_2()
                    .rounded_md()
                    .bg(rgb(theme::FOCUS))
                    .text_color(rgb(theme::ON_FOCUS))
                    .child(icon("printer", 18.0, theme::ON_FOCUS))
                    .child("Print")
                    .when(blocked.is_some(), |d| d.opacity(0.45))
                    .when(blocked.is_none(), |d| {
                        d.cursor_pointer().hover(|s| s.opacity(0.9)).on_click(
                            cx.listener(|this, _: &ClickEvent, window, cx| this.print(window, cx)),
                        )
                    }),
            ),
        };
        let printers = self.printers.iter().map(|name| {
            (
                SharedString::from(name.clone()),
                Pick::Printer(name.clone()),
                *name == self.settings.printer,
            )
        });
        let printers = printers.collect();
        let printer = match self.settings.printer.is_empty() {
            true => "No printer".to_owned(),
            false => self.settings.printer.clone(),
        };
        let failed = matches!(self.state, State::Failed(_)) || self.sides.is_err();
        let why = self.problem.clone().or(blocked
            .filter(|_| failed || self.settings.printer.is_empty() || self.copies(cx).is_none()));
        div()
            .id("print-panel")
            .flex_none()
            .w(px(PANEL))
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .px_5()
            .py_5()
            .border_r_1()
            .border_color(rgb(theme::BORDER))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(button)
                    .child(Self::row("Copies", copies)),
            )
            .children(why.map(|why| {
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::BAD))
                    .child(why)
            }))
            .child(Self::row(
                "Printer",
                self.drop(List::Printer, printer, printers, cx),
            ))
            .children(self.book.is_some().then(|| self.parts_row(cx)))
            .child(self.pages_row(cx))
            .children(self.is_slides.then(|| self.slides_row(cx)))
            .children(self.abilities.both_sides.then(|| self.sides_row(cx)))
            .child(self.paper_row(cx))
            .child(self.turn_row(cx))
            .children(self.size_row(cx))
            .children(self.per_sheet_row(cx))
            .children(self.copies(cx).is_some_and(|n| n > 1).then(|| {
                check(
                    "collate",
                    "One whole copy after another",
                    self.settings.collate,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.settings.collate = !this.settings.collate;
                    cx.notify();
                }))
            }))
            .children(self.abilities.color.then(|| {
                check("gray", "Black and white", self.settings.gray).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.settings.gray = !this.settings.gray;
                        cx.notify();
                    },
                ))
            }))
            .into_any_element()
    }

    fn parts_row(&self, cx: &mut Context<Self>) -> Div {
        let selected = self.book.as_ref().is_some_and(|b| b.selected.is_some());
        let mut row = div().flex().flex_wrap().gap_1();
        for (i, (text, part)) in [
            ("This sheet", Part::ThisSheet),
            ("All sheets", Part::AllSheets),
            ("Selected cells", Part::Selection),
        ]
        .into_iter()
        .enumerate()
        {
            if part == Part::Selection && !selected {
                continue;
            }
            let click = cx.listener(move |this, _: &ClickEvent, _, cx| {
                if this.part != part {
                    this.part = part;
                    this.reload(cx);
                }
            });
            row = row.child(choice(("print-part", i), text, self.part == part).on_click(click));
        }
        Self::row("What", row)
    }

    fn pages_row(&self, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().flex_wrap().gap_1();
        let (all, one) = match self.is_slides {
            true => ("All slides", "This slide"),
            false => ("All pages", "This page"),
        };
        for (i, (text, which)) in [(all, Which::All), (one, Which::Current)]
            .into_iter()
            .enumerate()
        {
            // Nobody sees the pages of a sheet while working on it.
            if which == Which::Current && self.book.is_some() {
                continue;
            }
            let on = self.choices.which == which;
            let click = cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.choices.which = which.clone();
                this.typed.update(cx, |p, cx| p.set_text("", cx));
                this.choices.which = which.clone();
                this.lay_out(cx);
            });
            row = row.child(choice(("print-which", i), text, on).on_click(click));
        }
        let wrong = match &self.choices.which {
            Which::Typed(text) if matches!(self.state, State::Ready) => {
                pages_typed(text, self.sizes.len()).is_err()
            }
            _ => false,
        };
        let typed = div()
            .flex()
            .child(field(self.typed.clone()).when(wrong, |d| d.border_color(rgb(theme::BAD))));
        let title = if self.is_slides { "Slides" } else { "Pages" };
        Self::row(title, row).child(typed)
    }

    fn slides_row(&self, cx: &mut Context<Self>) -> Div {
        let now = self.choices.slides;
        let kinds = [Slides::Whole, Slides::Notes]
            .into_iter()
            .chain([1, 2, 3, 4, 6, 9].map(Slides::Handout));
        let entries = kinds.map(|s| {
            (
                SharedString::from(slides_name(s)),
                Pick::Slides(s),
                s == now,
            )
        });
        let entries = entries.collect();
        Self::row(
            "Layout",
            self.drop(List::Slides, slides_name(now), entries, cx),
        )
    }

    fn sides_row(&self, cx: &mut Context<Self>) -> Div {
        let now = self.settings.sides;
        let entries = [Sides::One, Sides::LongEdge, Sides::ShortEdge]
            .map(|s| (SharedString::from(sides_name(s)), Pick::Sides(s), s == now));
        Self::row(
            "Sides",
            self.drop(List::Sides, sides_name(now), entries.into(), cx),
        )
    }

    fn paper_row(&self, cx: &mut Context<Self>) -> Div {
        let papers = &self.abilities.papers;
        let now = self.choices.paper.map(|p| p.0);
        let name = |code: u16| papers.iter().find(|p| p.code == code).map(|p| &p.name);
        let shown = match now {
            Some(code) => name(code).cloned().unwrap_or_default(),
            // Which one that is.
            None => {
                let side = self.sides.as_ref().ok().and_then(|s| s.get(self.at));
                let is = side.and_then(|s| name(s.sheet.code));
                is.map_or("Automatic".to_owned(), |n| format!("Automatic ({n})"))
            }
        };
        let own = (
            SharedString::from("Automatic"),
            Pick::Paper(None),
            now.is_none(),
        );
        let rest = papers.iter().enumerate().map(|(i, p)| {
            let on = now == Some(p.code);
            (SharedString::from(p.name.clone()), Pick::Paper(Some(i)), on)
        });
        let entries = std::iter::once(own).chain(rest).collect();
        Self::row("Paper", self.drop(List::Paper, shown, entries, cx))
    }

    fn turn_row(&self, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().flex_wrap().gap_1();
        for (i, (text, to)) in [
            ("Automatic", None),
            ("Portrait", Some(false)),
            ("Landscape", Some(true)),
        ]
        .into_iter()
        .enumerate()
        {
            let on = self.choices.landscape == to;
            let click = cx.listener(move |this, _: &ClickEvent, _, cx| this.turn(to, cx));
            row = row.child(choice(("print-turn", i), text, on).on_click(click));
        }
        Self::row("Orientation", row)
    }

    fn size_row(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.book.is_some() {
            let now = self.change.scaling;
            let entries = [
                Scaling::Own,
                Scaling::Actual,
                Scaling::OnePage,
                Scaling::AllColumns,
                Scaling::AllRows,
            ]
            .map(|s| {
                (
                    SharedString::from(scaling_name(s)),
                    Pick::Scaling(s),
                    s == now,
                )
            });
            let list = self.drop(List::Scaling, scaling_name(now), entries.into(), cx);
            return Some(Self::row("Scale", list));
        }
        if self.choices.slides != Slides::Whole || self.choices.per_sheet > 1 {
            return None;
        }
        let now = self.choices.size;
        let percent = matches!(now, Size::Percent(_));
        let entries = [Size::Usual, Size::Fill, Size::Percent(100)].map(|s| {
            let on = s == now || percent && matches!(s, Size::Percent(_));
            (SharedString::from(size_name(s)), Pick::Size(s), on)
        });
        let list = self.drop(List::Size, size_name(now), entries.into(), cx);
        let typed = percent.then(|| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(px(80.)).flex().child(field(self.percent.clone())))
                .child("%")
        });
        Some(Self::row("Scale", list).children(typed))
    }

    fn per_sheet_row(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.choices.slides != Slides::Whole {
            return None;
        }
        let now = self.choices.per_sheet;
        let entries = [1, 2, 4, 6, 9, 16].map(|n| {
            (
                SharedString::from(per_sheet_name(n)),
                Pick::PerSheet(n),
                n == now,
            )
        });
        let list = self.drop(List::PerSheet, per_sheet_name(now), entries.into(), cx);
        Some(Self::row("Pages on one side", list))
    }

    fn preview(&self, cx: &mut Context<Self>) -> Div {
        let this = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, _, cx| {
                let changed = this.update(cx, |pane, _| {
                    std::mem::replace(&mut pane.area, bounds) != bounds
                });
                if changed.unwrap_or(false) {
                    // Heard only after this frame, not while it is drawn.
                    cx.defer(move |cx| {
                        let _ = this.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let side = self.sides.as_ref().ok().and_then(|s| s.get(self.at));
        let shown = side.and_then(|side| self.shown(side));
        let image = self.images.get(&self.at).and_then(|(_, i)| i.clone());
        let gray = self.settings.gray && self.abilities.color;
        let paper = shown.map(|(w, h)| {
            div()
                .flex_none()
                .m(px(ROOM))
                .w(px(w))
                .h(px(h))
                .bg(gpui::white())
                .shadow_md()
                .when_some(image, |d, image| {
                    d.child(img(image).size_full().grayscale(gray))
                })
        });
        let note = match (&self.state, &self.sides) {
            (State::Loading, _) if self.sizes.is_empty() => Some("Making the pages\u{2026}".into()),
            (State::Failed(why), _) | (_, Err(why)) => Some(why.clone()),
            _ => None,
        };
        let count = self.count();
        let bar = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap_2()
            .py_2()
            .border_t_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::PANEL))
            .child(
                icon_button("side-before", "chevron-left")
                    .on_click(cx.listener(|this, _, _, cx| this.step(-1, cx))),
            )
            .child(format!("{} of {count}", (self.at + 1).min(count)))
            .child(
                icon_button("side-after", "chevron-right")
                    .on_click(cx.listener(|this, _, _, cx| this.step(1, cx))),
            )
            .child(
                small_button(
                    "preview-zoom",
                    if self.zoomed { "Whole page" } else { "Closer" },
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.zoomed = !this.zoomed;
                    cx.notify();
                })),
            );
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .bg(rgb(theme::CANVAS))
                    .child(measure)
                    .child(
                        div()
                            .id("print-preview")
                            .size_full()
                            .flex()
                            .when(!self.zoomed, |d| {
                                d.items_center().justify_center().on_scroll(cx.listener(
                                    |this, e: &ScrollEvent, window, cx| {
                                        let by = e.delta.pixel_delta(window.line_height()).y;
                                        if by != px(0.) {
                                            this.step(if by < px(0.) { 1 } else { -1 }, cx);
                                        }
                                    },
                                ))
                            })
                            .when(self.zoomed, |d| d.overflow_scroll())
                            .children(paper.filter(|_| note.is_none()))
                            .children(note.map(|note| {
                                div().m_auto().text_color(rgb(theme::MUTED)).child(note)
                            })),
                    ),
            )
            .child(bar)
    }
}

#[cfg(test)]
impl PrintPane {
    /// Whether the preview has its page, and the printers have answered.
    pub fn is_seen_with_printers(&self) -> bool {
        let drawn = |(_, image): &(u32, Option<Arc<RenderImage>>)| image.is_some();
        self._abilities.is_ready() && self.images.get(&self.at).is_some_and(drawn)
    }

    /// As before the first frame.
    pub fn forget_room(&mut self) {
        self.area = Bounds::default();
    }
}

/// What the box for the scale says, in percent.
fn percent_of(text: &str) -> u16 {
    number(text.trim().trim_end_matches('%')).map_or(100, |n| n.clamp(10, 400) as u16)
}

impl Render for PrintPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fetch(window.scale_factor(), cx);
        div()
            .track_focus(&self.focus)
            .key_context("PrintPage")
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .flex()
            .text_color(rgb(theme::TEXT))
            .text_size(px(13.))
            .child(self.panel(cx))
            .child(self.preview(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_a_printer_cannot_make_are_made_here() {
        assert_eq!(shared(1, 1), (1, 1));
        assert_eq!(shared(5, 999), (5, 1));
        assert_eq!(shared(5, 1), (1, 5));
        // A printer that says nothing.
        assert_eq!(shared(2, 0), (1, 2));
    }

    #[test]
    fn a_percentage_is_kept_in_bounds() {
        assert_eq!(percent_of(""), 100);
        assert_eq!(percent_of("50 %"), 50);
        assert_eq!(percent_of("७५"), 75);
        assert_eq!(percent_of("5000"), 400);
    }
}
