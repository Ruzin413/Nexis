//! The ribbon: groups of buttons that fit every window width.
//!
//! A tab is a list of [`Group`]s, made anew for each drawing from the
//! shell's state, as cheap data. This module does the rest for all of them:
//! it makes groups smaller and folds them into one button when the window is
//! narrow, shows tooltips, opens drop-down lists, and takes the keyboard
//! (Alt shows letters, arrow keys move, Ctrl+F1 or a double click on a tab
//! folds the ribbon away).
//!
//! ```ignore
//! Group::new("pages", "Pages", "file-text")
//!     .item(
//!         Button::new("page-break", "file-break", "Page Break")
//!             .big()
//!             .keys("Ctrl+Enter")
//!             .help("End this page here and go on at the top of the next.")
//!             .does(WordCommand::PageBreak),
//!     )
//!     .item(
//!         Button::new("breaks", "separator", "Breaks")
//!             .help("Page, column and section breaks.")
//!             .drop(|shell, cx| Choices::new(shell.break_entries())),
//!     )
//! ```

mod menu_keys;
mod walk;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    Action, AnyElement, AnyView, App, Bounds, Context, DismissEvent, Div, Entity, FocusHandle,
    Focusable, FontWeight, Keystroke, ManagedView, ModifiersChangedEvent, MouseButton, Pixels,
    ScrollHandle, SharedString, Stateful, Subscription, Window, anchored, canvas, deferred, div,
    prelude::*, px,
};

use super::{DISABLED, FileCommand, Menu, PdfCommand, Shell, ShellEvent, column};
use crate::actions::{FormatCommand, SheetCommand, SlideCommand, WordCommand};
use crate::icons::icon;
use crate::names::{Named, note};
use crate::theme::{self, rgb};

/// Small buttons below each other in one column of a group.
const LINES: usize = 3;
pub(super) const LINE: f32 = 22.;
/// Height of a group's buttons, without its name.
const BODY: f32 = LINE * LINES as f32;
const GAP: f32 = 2.;
/// Space at both sides of a group's buttons, and its line.
const GROUP_EDGE: f32 = 17.;
const BAR_EDGE: f32 = 16.;
const TEXT: f32 = 13.;
/// Of a big button that opens a list too: the part that presses it.
const HALF: f32 = 32.;
const CHEVRON: f32 = 14.;

// ---------------------------------------------------------------------------
// What the owners of the tabs describe

type Run = Rc<dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>)>;

/// What a button or an entry does.
#[derive(Clone)]
pub enum Act {
    /// Tells the app.
    Event(ShellEvent),
    Sheet(SheetCommand),
    /// Sends an action to the document shown, such as Copy.
    Send(Rc<dyn Action>),
    Run(Run),
}

impl Act {
    pub fn run(f: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static) -> Self {
        Act::Run(Rc::new(f))
    }

    pub fn send(action: impl Action) -> Self {
        Act::Send(Rc::new(action))
    }
}

macro_rules! acts {
    ($($command:ident => $event:ident),*) => {
        $(impl From<$command> for Act {
            fn from(command: $command) -> Self {
                Act::Event(ShellEvent::$event(command))
            }
        })*
    };
}
acts!(
    FormatCommand => Format, SlideCommand => Slides, WordCommand => Word,
    PdfCommand => Pdf, FileCommand => File
);

impl From<SheetCommand> for Act {
    fn from(command: SheetCommand) -> Self {
        Act::Sheet(command)
    }
}

pub use walk::Step;

type MakeList = Rc<dyn Fn(&Shell, &mut Context<Shell>) -> Choices>;
type MakeView = Rc<dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>) -> DropView>;

/// What opens below a button.
#[derive(Clone)]
pub enum Opens {
    /// A list, made each time it is drawn.
    List(MakeList),
    /// A view, made when it opens and dropped when it closes. It gets the
    /// keyboard; emitting [`DismissEvent`] closes it.
    View(MakeView),
    /// One of the lists made before there was this module.
    Old(OldMenu),
}

/// See [`Opens::Old`].
#[derive(Clone, Copy, PartialEq)]
pub struct OldMenu(pub(super) Menu);

/// A picker or panel that opens below a button.
pub struct DropView {
    view: AnyView,
    focus: FocusHandle,
    closed: Option<Run>,
    _watch: Vec<Subscription>,
}

impl DropView {
    pub fn new<V: ManagedView>(
        view: Entity<V>,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Self {
        let closed = cx.subscribe_in(&view, window, |shell, _, _: &DismissEvent, window, cx| {
            shell.close_drops(window, cx);
        });
        Self {
            focus: view.focus_handle(cx),
            view: view.into(),
            closed: None,
            _watch: vec![closed],
        }
    }

    /// Keeps a subscription as long as the view is open.
    pub fn keep(mut self, watch: Subscription) -> Self {
        self._watch.push(watch);
        self
    }

    /// Runs when it closes, whichever way, before what was chosen is done.
    pub fn on_close(
        mut self,
        f: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) -> Self {
        self.closed = Some(Rc::new(f));
        self
    }
}

/// The entries of a drop-down list.
#[derive(Default)]
pub struct Choices {
    entries: Vec<Entry>,
    /// More than one: a gallery of tiles.
    columns: usize,
    width: Option<f32>,
    leave: Option<Act>,
}

impl Choices {
    pub fn new(entries: impl IntoIterator<Item = Entry>) -> Self {
        Self {
            entries: entries.into_iter().collect(),
            columns: 1,
            ..Default::default()
        }
    }

    /// Shows the entries as tiles, this many beside each other.
    pub fn tiles(mut self, columns: usize) -> Self {
        self.columns = columns.max(1);
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Ends the live preview that [`Entry::tries`] began: when the mouse
    /// leaves the list, and when it closes without a choice.
    pub fn leave(mut self, act: impl Into<Act>) -> Self {
        self.leave = Some(act.into());
        self
    }
}

/// What an entry shows before its name.
#[derive(Clone, Default)]
pub enum Picture {
    #[default]
    None,
    Icon(SharedString),
    /// A colour, or an empty box for none.
    Swatch(Option<u32>),
    /// Anything, such as the entry's name in its own look.
    Draw(Rc<dyn Fn() -> AnyElement>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EntryKind {
    Choice,
    Heading,
    Line,
}

/// One line or tile of a drop-down list.
#[derive(Clone)]
pub struct Entry {
    kind: EntryKind,
    label: SharedString,
    keys: SharedString,
    help: SharedString,
    picture: Picture,
    on: Option<bool>,
    enabled: bool,
    act: Option<Act>,
    tries: Option<Act>,
}

impl Entry {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            kind: EntryKind::Choice,
            label: label.into(),
            keys: "".into(),
            help: "".into(),
            picture: Picture::None,
            on: None,
            enabled: true,
            act: None,
            tries: None,
        }
    }

    /// The name of the entries below it.
    pub fn heading(label: impl Into<SharedString>) -> Self {
        Self {
            kind: EntryKind::Heading,
            ..Self::new(label)
        }
    }

    pub fn line() -> Self {
        Self {
            kind: EntryKind::Line,
            ..Self::new("")
        }
    }

    pub fn icon(mut self, name: impl Into<SharedString>) -> Self {
        self.picture = Picture::Icon(name.into());
        self
    }

    pub fn swatch(mut self, color: Option<u32>) -> Self {
        self.picture = Picture::Swatch(color);
        self
    }

    pub fn draw(mut self, draw: impl Fn() -> AnyElement + 'static) -> Self {
        self.picture = Picture::Draw(Rc::new(draw));
        self
    }

    /// The shortcut, such as "Ctrl+Enter".
    pub fn keys(mut self, keys: impl Into<SharedString>) -> Self {
        self.keys = keys.into();
        self
    }

    pub fn help(mut self, help: impl Into<SharedString>) -> Self {
        self.help = help.into();
        self
    }

    /// The entry is one that can be on; a tick says whether it is.
    pub fn on(mut self, on: bool) -> Self {
        self.on = Some(on);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn does(mut self, act: impl Into<Act>) -> Self {
        self.act = Some(act.into());
        self
    }

    /// Shows what the entry would do while the mouse or the arrow keys are
    /// on it. [`Choices::leave`] must take it back.
    pub fn tries(mut self, act: impl Into<Act>) -> Self {
        self.tries = Some(act.into());
        self
    }

    fn can(&self) -> bool {
        self.kind == EntryKind::Choice && self.enabled && self.act.is_some()
    }
}

/// A button of the ribbon.
#[derive(Clone)]
pub struct Button {
    pub(super) id: &'static str,
    icon: SharedString,
    pub(super) label: SharedString,
    pub(super) keys: SharedString,
    pub(super) help: SharedString,
    letters: &'static str,
    size: Size,
    on: bool,
    pub(super) enabled: bool,
    act: Option<Act>,
    drop: Option<Opens>,
    color: Option<Option<u32>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Size {
    /// The icon above the name.
    Big,
    /// The icon beside the name.
    Line,
    /// The icon only.
    Icon,
}

impl Button {
    /// `id` must be the only one in the ribbon. The name is shown where
    /// there is room, and always in the tooltip.
    pub fn new(
        id: &'static str,
        icon: impl Into<SharedString>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id,
            icon: icon.into(),
            label: label.into(),
            keys: "".into(),
            help: "".into(),
            letters: "",
            size: Size::Line,
            on: false,
            enabled: true,
            act: None,
            drop: None,
            color: None,
        }
    }

    /// As high as the ribbon, while there is room.
    pub fn big(mut self) -> Self {
        self.size = Size::Big;
        self
    }

    /// Never shows its name, such as Bold.
    pub fn small(mut self) -> Self {
        self.size = Size::Icon;
        self
    }

    /// The shortcut, such as "Ctrl+B".
    pub fn keys(mut self, keys: impl Into<SharedString>) -> Self {
        self.keys = keys.into();
        self
    }

    /// One plain sentence for the tooltip.
    pub fn help(mut self, help: impl Into<SharedString>) -> Self {
        self.help = help.into();
        self
    }

    /// Letters after Alt, as in Office, such as "P" or "FC". Without them
    /// the ribbon chooses some.
    pub fn letters(mut self, letters: &'static str) -> Self {
        self.letters = letters;
        self
    }

    /// Whether what it does is on now, such as Bold.
    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    /// Grey means: not for this selection.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// The colour the button would use, as a line below its icon.
    pub fn color(mut self, color: Option<u32>) -> Self {
        self.color = Some(color);
        self
    }

    pub fn does(mut self, act: impl Into<Act>) -> Self {
        self.act = Some(act.into());
        self
    }

    /// Opens a list. Together with [`Button::does`] the arrow opens it.
    pub fn drop(self, list: impl Fn(&Shell, &mut Context<Shell>) -> Choices + 'static) -> Self {
        self.opens(Opens::List(Rc::new(list)))
    }

    /// Opens a view, such as a colour picker.
    pub fn view(
        self,
        make: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) -> DropView + 'static,
    ) -> Self {
        self.opens(Opens::View(Rc::new(make)))
    }

    pub fn opens(mut self, drop: Opens) -> Self {
        self.drop = Some(drop);
        self
    }

    fn split(&self) -> bool {
        self.act.is_some() && self.drop.is_some()
    }
}

/// A field of the ribbon that shows a value and opens a list, such as Font.
#[derive(Clone)]
pub struct Field {
    button: Button,
    value: SharedString,
    width: f32,
}

impl Field {
    pub fn new(
        id: &'static str,
        label: impl Into<SharedString>,
        value: impl Into<SharedString>,
        width: f32,
    ) -> Self {
        Self {
            button: Button::new(id, "", label),
            value: value.into(),
            width,
        }
    }

    pub fn keys(mut self, keys: impl Into<SharedString>) -> Self {
        self.button = self.button.keys(keys);
        self
    }

    pub fn help(mut self, help: impl Into<SharedString>) -> Self {
        self.button = self.button.help(help);
        self
    }

    pub fn letters(mut self, letters: &'static str) -> Self {
        self.button = self.button.letters(letters);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.button = self.button.enabled(enabled);
        self
    }

    pub fn drop(mut self, list: impl Fn(&Shell, &mut Context<Shell>) -> Choices + 'static) -> Self {
        self.button = self.button.drop(list);
        self
    }

    pub fn view(
        mut self,
        make: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) -> DropView + 'static,
    ) -> Self {
        self.button = self.button.view(make);
        self
    }

    pub fn opens(mut self, drop: Opens) -> Self {
        self.button = self.button.opens(drop);
        self
    }
}

/// A button or a field in a row of small ones.
#[derive(Clone)]
pub enum Small {
    Button(Button),
    Field(Field),
    Number(super::number::Number),
}

impl From<Button> for Small {
    fn from(button: Button) -> Self {
        Small::Button(button.small())
    }
}

impl From<Field> for Small {
    fn from(field: Field) -> Self {
        Small::Field(field)
    }
}

/// Draws something of its own, this wide.
type Paint = Rc<dyn Fn(&Shell, f32, &mut Window, &mut Context<Shell>) -> AnyElement>;

#[derive(Clone)]
enum Item {
    Button(Button),
    Rows(Vec<Vec<Small>>),
    Own {
        widths: Vec<f32>,
        paint: Paint,
    },
    /// The next small button begins a new column.
    Break,
}

/// Buttons that belong together, with a name below them.
#[derive(Clone)]
pub struct Group {
    id: &'static str,
    label: SharedString,
    icon: SharedString,
    items: Vec<Item>,
    more: Option<(Act, SharedString)>,
    last: bool,
}

impl Group {
    /// `icon` stands for the group when it is folded into one button.
    pub fn new(
        id: &'static str,
        label: impl Into<SharedString>,
        icon: impl Into<SharedString>,
    ) -> Self {
        Self {
            id,
            label: label.into(),
            icon: icon.into(),
            items: Vec::new(),
            more: None,
            last: false,
        }
    }

    /// A button. Those that are not big stand three below each other.
    pub fn item(mut self, button: Button) -> Self {
        self.items.push(Item::Button(button));
        self
    }

    pub fn items(mut self, buttons: impl IntoIterator<Item = Button>) -> Self {
        self.items.extend(buttons.into_iter().map(Item::Button));
        self
    }

    /// Only if there is one.
    pub fn maybe(self, button: Option<Button>) -> Self {
        self.items(button)
    }

    /// The next small button begins a new column.
    pub fn split(mut self) -> Self {
        self.items.push(Item::Break);
        self
    }

    /// Rows of small buttons and fields below each other, such as those of
    /// the Font group: at most three.
    pub fn rows(mut self, rows: impl IntoIterator<Item = Vec<Small>>) -> Self {
        self.items.push(Item::Rows(rows.into_iter().collect()));
        self
    }

    /// Something of its own, no higher than three small buttons, such as a
    /// gallery. It is drawn as wide as one of `widths` (widest first).
    pub fn own<E: IntoElement>(
        mut self,
        widths: &[f32],
        paint: impl Fn(&Shell, f32, &mut Window, &mut Context<Shell>) -> E + 'static,
    ) -> Self {
        self.items.push(Item::Own {
            widths: widths.to_vec(),
            paint: Rc::new(move |s, w, window, cx| paint(s, w, window, cx).into_any_element()),
        });
        self
    }

    /// The small arrow in the corner, which opens the whole dialog.
    pub fn more(mut self, help: impl Into<SharedString>, act: impl Into<Act>) -> Self {
        self.more = Some((act.into(), help.into()));
        self
    }

    /// Is folded into one button after all others.
    pub fn last_to_fold(mut self) -> Self {
        self.last = true;
        self
    }
}

/// A tab of the ribbon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tab {
    pub id: usize,
    pub name: &'static str,
    /// The letters after Alt, as in Office.
    pub letters: &'static str,
}

/// The letters that open a tab after Alt, as Office has them.
pub(super) fn tab_letters(name: &str, excel: bool) -> &'static str {
    match name {
        "File" => "F",
        "Home" => "H",
        "Insert" => "N",
        "Draw" => "JI",
        "Design" => "G",
        "Layout" | "Page Layout" => "P",
        "References" => "S",
        "Mailings" => "M",
        "Formulas" => "M",
        "Data" => "A",
        "Transitions" => "K",
        "Animations" => "A",
        "Slide Show" => "S",
        "Review" => "R",
        "View" => "W",
        "Table" if excel => "JT",
        "Table" | "Table Layout" => "JL",
        "Table Design" => "JT",
        "Diagram" => "JM",
        "Picture" => "JP",
        "Shape" => "JD",
        "Chart" => "JC",
        "Sparkline" => "JS",
        "Header & Footer" => "JH",
        "Equation" => "JE",
        "Outline" => "U",
        _ => "",
    }
}

// ---------------------------------------------------------------------------
// Fitting

/// A part of a group beside others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Col {
    /// The big button at this place of the group.
    Big(usize),
    /// Small buttons from one place to another, with their names or without.
    Stack(usize, usize, bool),
    Rows(usize),
    /// Its own drawing at this place, in this one of its widths.
    Own(usize, usize),
}

/// How a group can be drawn, from wide to narrow. The last is one button.
struct Shapes {
    widths: Vec<f32>,
    cols: Vec<Vec<Col>>,
}

fn group_cols(items: &[Item], stage: usize) -> Vec<Col> {
    let mut cols = Vec::new();
    let mut stack: Option<(usize, usize)> = None;
    let named = stage < 2;
    let end = |stack: &mut Option<(usize, usize)>, cols: &mut Vec<Col>| {
        if let Some((from, to)) = stack.take() {
            cols.push(Col::Stack(from, to, named));
        }
    };
    for (i, item) in items.iter().enumerate() {
        match item {
            Item::Button(b) if stage == 0 && b.size == Size::Big => {
                end(&mut stack, &mut cols);
                cols.push(Col::Big(i));
            }
            Item::Button(_) => match &mut stack {
                Some((from, to)) if *to - *from < LINES => *to += 1,
                _ => {
                    end(&mut stack, &mut cols);
                    stack = Some((i, i + 1));
                }
            },
            Item::Rows(_) => {
                end(&mut stack, &mut cols);
                cols.push(Col::Rows(i));
            }
            Item::Own { widths, .. } => {
                end(&mut stack, &mut cols);
                cols.push(Col::Own(i, stage.min(widths.len().saturating_sub(1))));
            }
            Item::Break => end(&mut stack, &mut cols),
        }
    }
    end(&mut stack, &mut cols);
    cols
}

/// The name of a big button on one or two lines, whichever is narrower.
fn two_lines(label: &str, width: impl Fn(&str) -> f32) -> (String, Option<String>) {
    let whole = width(label);
    let best = label
        .match_indices(' ')
        // Of two that are as wide, the one with the longer first line: the
        // arrow stands on the second.
        .rev()
        .map(|(i, _)| (&label[..i], &label[i + 1..]))
        .min_by(|a, b| {
            let wide = |p: &(&str, &str)| width(p.0).max(width(p.1));
            wide(a).total_cmp(&wide(b))
        });
    match best {
        // A short name stays on one line.
        Some((a, b)) if whole > 48. => (a.to_owned(), Some(b.to_owned())),
        _ => (label.to_owned(), None),
    }
}

fn chevron(button: &Button) -> f32 {
    if button.drop.is_some() { CHEVRON } else { 0. }
}

fn big_width(button: &Button, width: impl Fn(&str) -> f32) -> f32 {
    let (a, b) = two_lines(&button.label, &width);
    let below = b.map_or(0., |b| width(&b) + chevron(button));
    (width(&a).max(below) + 12.).max(44.).ceil()
}

fn line_width(button: &Button, named: bool, width: impl Fn(&str) -> f32) -> f32 {
    let name = if named && button.size != Size::Icon {
        width(&button.label) + 6.
    } else {
        0.
    };
    let icon = if button.icon.is_empty() { 0. } else { 16. };
    (icon + name + 10. + chevron(button)).ceil()
}

fn small_width(small: &Small, width: impl Fn(&str) -> f32) -> f32 {
    match small {
        Small::Button(b) => line_width(b, false, width),
        Small::Field(f) => f.width,
        Small::Number(n) => n.full_width(width),
    }
}

fn col_width(items: &[Item], col: Col, width: impl Fn(&str) -> f32 + Copy) -> f32 {
    match col {
        Col::Big(i) => match &items[i] {
            Item::Button(b) => big_width(b, width),
            _ => 0.,
        },
        Col::Stack(from, to, named) => items[from..to]
            .iter()
            .map(|item| match item {
                Item::Button(b) => line_width(b, named, width),
                _ => 0.,
            })
            .fold(0., f32::max),
        Col::Rows(i) => match &items[i] {
            Item::Rows(rows) => rows
                .iter()
                .map(|row| {
                    let all: f32 = row.iter().map(|s| small_width(s, width)).sum();
                    all + GAP * row.len().saturating_sub(1) as f32
                })
                .fold(0., f32::max),
            _ => 0.,
        },
        Col::Own(i, at) => match &items[i] {
            Item::Own { widths, .. } => widths.get(at).copied().unwrap_or(0.),
            _ => 0.,
        },
    }
}

fn shapes(group: &Group, width: impl Fn(&str) -> f32 + Copy) -> Shapes {
    let name = width(&group.label) * 11. / TEXT + if group.more.is_some() { 32. } else { 0. };
    let mut out = Shapes {
        widths: Vec::new(),
        cols: Vec::new(),
    };
    for stage in 0..3 {
        let cols = group_cols(&group.items, stage);
        let parts: f32 = cols
            .iter()
            .map(|c| col_width(&group.items, *c, width))
            .sum();
        let all = (parts + GAP * cols.len().saturating_sub(1) as f32).max(name) + GROUP_EDGE;
        // A step that saves nothing is left out.
        if out.widths.last().is_none_or(|w| all < w - 1.) {
            out.widths.push(all);
            out.cols.push(cols);
        }
    }
    let one = big_width(&folded(group), width) + GROUP_EDGE;
    if out.widths.last().is_none_or(|w| one < w - 1.) {
        out.widths.push(one);
        out.cols.push(Vec::new());
    }
    out
}

/// The button that a group is folded into.
fn folded(group: &Group) -> Button {
    Button::new(group.id, group.icon.clone(), group.label.clone())
        .big()
        .drop(|_, _| Choices::default())
}

/// Which of its widths each group gets in this much room. Groups shrink one
/// step at a time from the right, and are folded into a button only when
/// all are as small as they can be. `folds` says whether a group's last
/// width is such a button; `last` which are folded after the others.
fn fit(widths: &[Vec<f32>], folds: &[bool], last: &[bool], room: f32) -> Vec<usize> {
    let mut at = vec![0; widths.len()];
    let mut all: f32 = widths.iter().filter_map(|w| w.first()).sum();
    let open = |g: usize| widths[g].len() - usize::from(folds[g]);
    let steps = (0..widths.len()).map(open).max().unwrap_or(0);
    for step in 1..steps {
        for g in (0..widths.len()).rev() {
            if all <= room {
                return at;
            }
            if step < open(g) {
                all += widths[g][step] - widths[g][at[g]];
                at[g] = step;
            }
        }
    }
    for turn in [false, true] {
        for g in (0..widths.len()).rev() {
            if all <= room {
                return at;
            }
            if folds[g] && last[g] == turn {
                let end = widths[g].len() - 1;
                all += widths[g][end] - widths[g][at[g]];
                at[g] = end;
            }
        }
    }
    at
}

// ---------------------------------------------------------------------------
// Letters after Alt

/// Letters for each control, from its own wish and name, so that none is
/// the beginning of another.
fn assign_letters(controls: &[(&str, &str)]) -> Vec<String> {
    let mut out = vec![String::new(); controls.len()];
    let mut taken: HashSet<String> = HashSet::new();
    let clashes = |taken: &HashSet<String>, new: &str| {
        taken
            .iter()
            .any(|t| t.starts_with(new) || new.starts_with(t.as_str()))
    };
    for (i, (wish, _)) in controls.iter().enumerate() {
        if !wish.is_empty() && !clashes(&taken, wish) {
            taken.insert((*wish).to_owned());
            out[i] = (*wish).to_owned();
        }
    }
    // Y and Z begin the numbered ones, as in Office.
    let single = |c: &char| c.is_ascii_uppercase() && !matches!(c, 'Y' | 'Z');
    for (i, (_, name)) in controls.iter().enumerate() {
        if !out[i].is_empty() {
            continue;
        }
        let firsts = name.split(' ').filter_map(|w| w.chars().next());
        let found = firsts
            .chain(name.chars())
            .map(|c| c.to_ascii_uppercase())
            .filter(single)
            .map(String::from)
            .find(|c| !clashes(&taken, c));
        let numbered = || {
            ('1'..='9')
                .chain('A'..='Z')
                .flat_map(|n| ['Y', 'Z'].map(|c| format!("{c}{n}")))
                .find(|c| !clashes(&taken, c))
        };
        if let Some(letters) = found.or_else(numbered) {
            taken.insert(letters.clone());
            out[i] = letters;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// State

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Letters {
    Tabs,
    Buttons,
}

/// A control as it was last drawn, for the keyboard.
#[derive(Clone)]
pub(super) struct Spot {
    id: SharedString,
    letters: &'static str,
    name: SharedString,
    /// Columns count through all groups.
    col: usize,
    row: usize,
    /// In the panel of the folded group that is open.
    inside: bool,
    enabled: bool,
    act: Option<Act>,
    drop: Option<Opens>,
}

/// What the ribbon remembers between drawings.
pub(super) struct Ribbon {
    /// Widths of names, which are measured once.
    names: HashMap<SharedString, f32>,
    /// Only the tabs are shown.
    pub folded: bool,
    /// A folded ribbon that is open for one command.
    pub peek: bool,
    /// Rows and columns marked in the grid that inserts a table.
    size: (usize, usize),
    /// The folded group whose panel is open.
    group: Option<&'static str>,
    /// The button whose list or view is open.
    drop: Option<SharedString>,
    view: Option<DropView>,
    /// The entry the arrow keys are on.
    entry: Option<usize>,
    scroll: ScrollHandle,
    /// The entry whose preview shows.
    trying: Option<usize>,
    /// What the click under way has closed, so that it does not open it
    /// again.
    closed: Option<(SharedString, Instant)>,
    letters: Option<Letters>,
    typed: String,
    /// The control the arrow keys are on.
    cursor: Option<SharedString>,
    pub(super) spots: Vec<Spot>,
    /// Alt went down, and nothing else happened since.
    alt: bool,
    /// The mouse was pressed and has not come to another button since.
    pressed: bool,
    /// The letters of the controls that can be reached.
    shown: Vec<(SharedString, String)>,
    /// Groups that are one button now.
    folds: Vec<&'static str>,
    /// Where the lower half begins of the big button under the mouse.
    lower_half: Option<Pixels>,
    /// The boxes for numbers that were drawn once.
    pub(super) numbers: HashMap<SharedString, super::number::NumberBox>,
}

impl Default for Ribbon {
    fn default() -> Self {
        Self {
            names: HashMap::new(),
            folded: false,
            peek: false,
            size: (0, 0),
            group: None,
            drop: None,
            view: None,
            entry: None,
            scroll: ScrollHandle::new(),
            trying: None,
            closed: None,
            letters: None,
            typed: String::new(),
            cursor: None,
            spots: Vec::new(),
            alt: false,
            pressed: false,
            shown: Vec::new(),
            folds: Vec::new(),
            lower_half: None,
            numbers: HashMap::new(),
        }
    }
}

impl Ribbon {
    fn just_closed(&mut self, id: &SharedString) -> bool {
        self.closed
            .take()
            .is_some_and(|(c, when)| c == *id && when.elapsed() < Duration::from_secs(1))
    }
}

fn measure(names: &mut HashMap<SharedString, f32>, text: &SharedString, window: &mut Window) {
    if names.contains_key(text) {
        return;
    }
    let run = window.text_style().to_run(text.len());
    let line = window
        .text_system()
        .layout_line(text, px(TEXT), &[run], None);
    names.insert(text.clone(), f32::from(line.width));
}

fn measure_all(names: &mut HashMap<SharedString, f32>, groups: &[Group], window: &mut Window) {
    let mut one = |text: &SharedString| {
        measure(names, text, window);
        for word in text.match_indices(' ').map(|(i, _)| i) {
            for part in [&text[..word], &text[word + 1..]] {
                measure(names, &SharedString::from(part.to_owned()), window);
            }
        }
    };
    for g in groups {
        one(&g.label);
        for item in &g.items {
            match item {
                Item::Button(b) => one(&b.label),
                Item::Rows(rows) => {
                    for small in rows.iter().flatten() {
                        if let Small::Number(n) = small {
                            one(&n.button.label);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Drawing

/// A control's name, shortcut and what it is for.
struct Tip {
    name: SharedString,
    keys: SharedString,
    help: SharedString,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().pt_2().pl_1().child(
            div()
                .max_w(px(280.))
                .flex()
                .flex_col()
                .gap_0p5()
                .px_2()
                .py_1p5()
                .rounded_md()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .bg(rgb(theme::SURFACE))
                .shadow_md()
                .font_family("Segoe UI")
                .text_size(px(12.))
                .text_color(rgb(theme::TEXT))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(self.name.clone()),
                        )
                        .when(!self.keys.is_empty(), |d| {
                            d.child(div().text_color(rgb(theme::MUTED)).child(self.keys.clone()))
                        }),
                )
                .when(!self.help.is_empty(), |d| {
                    d.child(div().text_color(rgb(theme::MUTED)).child(self.help.clone()))
                }),
        )
    }
}

/// A tooltip with a name, its shortcut and one line of help.
pub fn tip(
    name: impl Into<SharedString>,
    keys: impl Into<SharedString>,
    help: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let (name, keys, help) = (name.into(), keys.into(), help.into());
    move |_, cx| {
        let (name, keys, help) = (name.clone(), keys.clone(), help.clone());
        cx.new(|_| Tip { name, keys, help }).into()
    }
}

/// The letters of a control while Alt shows them.
fn letters_mark(letters: &str) -> Div {
    div()
        .absolute()
        .bottom(px(-4.))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(
            div()
                .px_1()
                .rounded_sm()
                .bg(rgb(theme::TEXT))
                .text_color(rgb(theme::SURFACE))
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(letters.to_owned()),
        )
}

struct Place {
    col: usize,
    inside: bool,
}

impl Shell {
    /// The ribbon for these groups in a window this wide.
    pub(super) fn draw_ribbon(
        &mut self,
        groups: Vec<Group>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        measure_all(&mut self.ribbon.names, &groups, window);
        let names = std::mem::take(&mut self.ribbon.names);
        let width = |text: &str| names.get(text).copied().unwrap_or(0.);
        let all: Vec<Shapes> = groups.iter().map(|g| shapes(g, width)).collect();
        let widths: Vec<Vec<f32>> = all.iter().map(|s| s.widths.clone()).collect();
        let folds: Vec<bool> = all
            .iter()
            .map(|s| s.cols.len() > 1 && s.cols.last().is_some_and(Vec::is_empty))
            .collect();
        let last: Vec<bool> = groups.iter().map(|g| g.last).collect();
        let room = f32::from(window.viewport_size().width) - BAR_EDGE;
        let at = fit(&widths, &folds, &last, room);

        self.ribbon.spots.clear();
        self.ribbon.folds.clear();
        let open = self.ribbon.group;
        let mut col = 0;
        let mut bar = super::ribbon_bar();
        let mut panel_open = false;
        for ((group, shapes), stage) in groups.iter().zip(&all).zip(at) {
            if !shapes.cols[stage].is_empty() {
                let body = self.group_body(
                    group,
                    &shapes.cols[stage],
                    &width,
                    &mut col,
                    false,
                    window,
                    cx,
                );
                bar = bar.child(self.group_frame(group, body, cx));
                continue;
            }
            self.ribbon.folds.push(group.id);
            let button = folded(group);
            let is_open = open == Some(group.id);
            let place = Place { col, inside: false };
            col += 1;
            let look = self.control(&button, Size::Big, is_open, &width, &place, 0, cx);
            let panel = is_open.then(|| {
                panel_open = true;
                let body =
                    self.group_body(group, &shapes.cols[0], &width, &mut col, true, window, cx);
                let nested = self.ribbon.drop.is_some();
                let id = group.id;
                let frame = self.group_frame(group, body, cx);
                let panel = div()
                    .id("ribbon-group")
                    .occlude()
                    .flex()
                    .h(px(BODY + 26.))
                    .mt_1()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .bg(rgb(theme::RIBBON))
                    .shadow_md()
                    // Its lists open outside of it.
                    .when(!nested, |d| {
                        d.on_mouse_down_out(cx.listener(move |this, _, window, cx| {
                            this.ribbon.closed = Some((id.into(), Instant::now()));
                            this.close_drops(window, cx);
                        }))
                    })
                    .child(frame);
                deferred(anchored().snap_to_window().child(panel)).with_priority(1)
            });
            bar = bar.child(
                div()
                    .flex_none()
                    .px_2()
                    .border_r_1()
                    .border_color(rgb(theme::BORDER))
                    .child(column().child(look).children(panel)),
            );
        }
        self.ribbon.names = names;
        // The window is wide enough again, or the tab has another group.
        if open.is_some() && !panel_open {
            self.ribbon.group = None;
        }
        // Letters are known once the controls are; they show a frame later.
        if self.ribbon.letters == Some(Letters::Buttons) {
            let shown = self.letter_list();
            if shown != self.ribbon.shown {
                self.ribbon.shown = shown;
                let shell = cx.entity().downgrade();
                window.defer(cx, move |_, cx| {
                    let _ = shell.update(cx, |_, cx| cx.notify());
                });
            }
        }
        let id = self.ribbon.drop.clone();
        if id.is_some_and(|id| !self.ribbon.spots.iter().any(|s| s.id == id)) {
            let shell = cx.entity().downgrade();
            window.defer(cx, move |window, cx| {
                let _ = shell.update(cx, |shell, cx| shell.close_drops(window, cx));
            });
        }
        bar
    }

    /// The ribbon of a folded one, over the document.
    pub(super) fn draw_peek(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let open = self.ribbon.drop.is_some() || self.ribbon.group.is_some() || self.menu.is_some();
        let bar = self.draw_tab(window, cx);
        let bar = div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .occlude()
            .shadow_md()
            .when(!open, |d| {
                d.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.ribbon.peek = false;
                    cx.notify();
                }))
            })
            .child(bar);
        div()
            .relative()
            .flex_none()
            .child(deferred(bar))
            .into_any_element()
    }

    fn group_frame(&self, group: &Group, body: Div, cx: &mut Context<Self>) -> Div {
        let more = group.more.clone().map(|(act, help)| {
            div()
                .id(SharedString::from(format!("{}-more", group.id)))
                .named(format!("{} (more)", group.label))
                .absolute()
                .right(px(-4.))
                .rounded_sm()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::HOVER)))
                .child(icon("square-arrow-out-down-right", 11., theme::MUTED))
                .tooltip(tip(group.label.clone(), "", help))
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(cx.listener(move |this, _, window, cx| this.choose(&act, window, cx)))
        });
        column()
            .flex_none()
            .justify_between()
            .px_2()
            .border_r_1()
            .border_color(rgb(theme::BORDER))
            .child(body)
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.))
                    .text_color(rgb(theme::MUTED))
                    .child(group.label.clone())
                    .children(more),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn group_body(
        &mut self,
        group: &Group,
        cols: &[Col],
        width: &impl Fn(&str) -> f32,
        col: &mut usize,
        inside: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut body = div().flex().flex_none().h(px(BODY)).gap(px(GAP));
        for part in cols {
            let place = Place { col: *col, inside };
            let element = match *part {
                Col::Big(i) => match &group.items[i] {
                    Item::Button(b) => self
                        .control(b, Size::Big, false, width, &place, 0, cx)
                        .into_any_element(),
                    _ => continue,
                },
                Col::Stack(from, to, named) => {
                    let size = if named { Size::Line } else { Size::Icon };
                    let mut stack = column();
                    for (row, item) in group.items[from..to].iter().enumerate() {
                        if let Item::Button(b) = item {
                            stack =
                                stack.child(self.control(b, size, false, width, &place, row, cx));
                        }
                    }
                    stack.into_any_element()
                }
                Col::Rows(i) => match &group.items[i] {
                    Item::Rows(rows) => {
                        let mut across = 0;
                        // Two rows stand a little apart.
                        let mut stack = column()
                            .justify_center()
                            .when(rows.len() < LINES, |d| d.gap_1p5());
                        for (row, smalls) in rows.iter().enumerate() {
                            let mut line = div().flex().items_center().gap(px(GAP));
                            for (n, small) in smalls.iter().enumerate() {
                                let place = Place {
                                    col: *col + n,
                                    inside,
                                };
                                line = line.child(match small {
                                    Small::Button(b) => {
                                        self.control(b, Size::Icon, false, width, &place, row, cx)
                                    }
                                    Small::Field(f) => self.field(f, &place, row, cx),
                                    Small::Number(n) => {
                                        self.spot(&n.button, &place, row);
                                        let id: SharedString = n.button.id.into();
                                        let marked = self.ribbon.cursor.as_ref() == Some(&id);
                                        let letters = self
                                            .letters_of(&id, place.inside)
                                            .map(|l| letters_mark(&l));
                                        self.number(n, letters, marked, window, cx)
                                    }
                                });
                            }
                            across = across.max(smalls.len());
                            stack = stack.child(line);
                        }
                        *col += across.saturating_sub(1);
                        stack.into_any_element()
                    }
                    _ => continue,
                },
                Col::Own(i, at) => match &group.items[i] {
                    Item::Own { widths, paint } => {
                        let wide = widths.get(at).copied().unwrap_or(0.);
                        div()
                            .w(px(wide))
                            .h(px(BODY))
                            .child(paint(self, wide, window, cx))
                            .into_any_element()
                    }
                    _ => continue,
                },
            };
            body = body.child(element);
            *col += 1;
        }
        body
    }

    /// Remembers a control for the keyboard.
    fn spot(&mut self, button: &Button, place: &Place, row: usize) {
        self.ribbon.spots.push(Spot {
            id: button.id.into(),
            letters: button.letters,
            name: button.label.clone(),
            col: place.col,
            row,
            inside: place.inside,
            enabled: button.enabled && (button.act.is_some() || button.drop.is_some()),
            act: button.act.clone(),
            drop: button.drop.clone(),
        });
    }

    /// Buttons say what they are while no list is open: a tooltip would lie
    /// over it.
    fn tips(&self) -> bool {
        self.ribbon.drop.is_none() && !self.ribbon.pressed
    }

    /// `look` with the name, the shortcut and what the button does, for a
    /// mouse that rests on it. Whoever has pressed it knows: the words would
    /// lie over what it opened.
    pub(super) fn with_tip(
        &self,
        look: Stateful<Div>,
        button: &Button,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        look.on_hover(cx.listener(|this, inside: &bool, _, cx| {
            if *inside && std::mem::take(&mut this.ribbon.pressed) {
                cx.notify();
            }
        }))
        .when(self.tips(), |d| {
            d.tooltip(tip(
                button.label.clone(),
                button.keys.clone(),
                button.help.clone(),
            ))
        })
    }

    /// Opens the button's list when it is pressed, unless this same press
    /// has closed it.
    fn press(
        id: SharedString,
        cx: &mut Context<Self>,
    ) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _, window, cx| {
            if !this.ribbon.just_closed(&id) {
                this.open_drop(&id, window, cx);
            }
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn control(
        &mut self,
        button: &Button,
        size: Size,
        group_open: bool,
        width: &impl Fn(&str) -> f32,
        place: &Place,
        row: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        self.spot(button, place, row);
        let id: SharedString = button.id.into();
        let size = match (size, button.size) {
            (Size::Line, Size::Icon) => Size::Icon,
            _ => size,
        };
        let live = button.enabled && (button.act.is_some() || button.drop.is_some());
        let open = group_open || self.ribbon.drop.as_ref() == Some(&id);
        let marked = self.ribbon.cursor.as_ref() == Some(&id);
        let mark = |on: bool| if on { theme::TEXT } else { theme::MUTED };
        let arrow = |d: Stateful<Div>| {
            d.when(button.drop.is_some(), |d| {
                d.child(icon("chevron-down", 10., mark(live)))
            })
        };
        let split = button.split() && size != Size::Big;
        let color = button
            .color
            .map(|c| div().h(px(3.)).w_full().bg(rgb(c.unwrap_or(theme::TEXT))));
        let halves = button.split() && size == Size::Big;
        let look = div()
            .id(id.clone())
            .map(|d| match halves {
                true => d.role(gpui::Role::Button).aria_label(button.label.clone()),
                false => d.named(button.label.clone()),
            })
            .rounded_sm()
            .flex()
            .items_center()
            .border_1()
            .border_color(
                rgb(if marked { theme::FOCUS } else { theme::RIBBON }).alpha(if marked {
                    1.
                } else {
                    0.
                }),
            )
            .when(button.on || open, |d| d.bg(rgb(theme::PRESSED)));
        let look = match size {
            Size::Big => {
                let (a, b) = two_lines(&button.label, width);
                let below = div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_0p5()
                    .h(px(15.))
                    .children(b);
                look.flex_col()
                    .h(px(BODY))
                    .min_w(px(44.))
                    .px(px(5.))
                    .pt(px(3.))
                    .line_height(px(15.))
                    .child(
                        div()
                            .h(px(29.))
                            .child(icon(&button.icon, 24., theme::TEXT))
                            .children(color),
                    )
                    .child(a)
                    .child(below.when(button.drop.is_some(), |d| {
                        d.child(icon("chevron-down", 10., theme::TEXT))
                    }))
            }
            Size::Line | Size::Icon => {
                let look = look.h(px(LINE)).px(px(4.)).gap(px(6.)).child(
                    column()
                        .child(icon(
                            &button.icon,
                            if button.color.is_some() { 13. } else { 16. },
                            theme::TEXT,
                        ))
                        .children(color),
                );
                let look = look.when(size == Size::Line, |d| {
                    d.child(div().whitespace_nowrap().child(button.label.clone()))
                });
                if split { look } else { arrow(look) }
            }
        };
        let look = match group_open {
            true => look,
            false => self.with_tip(look, button, cx),
        };
        let look = if live {
            look.hover(|s| s.bg(rgb(theme::HOVER)))
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        } else {
            look.opacity(DISABLED)
        };
        let act = button.act.clone();
        let look = match (live, act) {
            // The lower half of a big one opens its list.
            (true, Some(act)) if button.split() && size == Size::Big => {
                let id = id.clone();
                look.on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
                    let half = this.ribbon.lower_half;
                    if half.is_some_and(|y| e.position().y > y) {
                        if !this.ribbon.just_closed(&id) {
                            this.open_drop(&id, window, cx);
                        }
                    } else {
                        this.choose(&act, window, cx);
                    }
                }))
            }
            (true, Some(act)) => {
                look.on_click(cx.listener(move |this, _, window, cx| this.choose(&act, window, cx)))
            }
            (true, None) => look.on_click(Self::press(id.clone(), cx)),
            (false, _) => look,
        };
        // Where the halves of a big button meet, for its click.
        let middle = halves.then(|| {
            let shell = cx.entity().downgrade();
            canvas(
                move |bounds: Bounds<Pixels>, _, cx| {
                    let _ = shell.update(cx, |shell, _| {
                        shell.ribbon.lower_half = Some(bounds.top() + px(HALF));
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full()
        });
        let beside = split.then(|| {
            let look = div()
                .id(SharedString::from(format!("{}-list", button.id)))
                .named(format!("{} (list)", button.label))
                .flex()
                .items_center()
                .h(px(LINE))
                .w(px(CHEVRON))
                .justify_center()
                .rounded_sm()
                .when(open, |d| d.bg(rgb(theme::PRESSED)))
                .child(icon("chevron-down", 10., mark(live)));
            if live {
                look.hover(|s| s.bg(rgb(theme::HOVER)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(Self::press(id.clone(), cx))
            } else {
                look.opacity(DISABLED)
            }
        });
        let list = (open && !group_open)
            .then(|| button.drop.clone())
            .flatten()
            .and_then(|drop| self.drop_down(&drop, cx));
        let letters = self.letters_of(&id, place.inside);
        column()
            .relative()
            .child(div().flex().children(middle).child(look).children(beside))
            .when(halves, |d| {
                let half = || div().absolute().left_0().w_full();
                let list = SharedString::from(format!("{} (list)", button.label));
                let role = gpui::Role::Button;
                d.child(
                    half()
                        .top_0()
                        .h(px(HALF))
                        .children(note(role, button.label.clone())),
                )
                .child(half().top(px(HALF)).bottom_0().children(note(role, list)))
            })
            .children(letters.map(|l| letters_mark(&l)))
            .children(list)
    }

    fn field(&mut self, field: &Field, place: &Place, row: usize, cx: &mut Context<Self>) -> Div {
        let button = &field.button;
        self.spot(button, place, row);
        let id: SharedString = button.id.into();
        let live = button.enabled && button.drop.is_some();
        let open = self.ribbon.drop.as_ref() == Some(&id);
        let marked = open || self.ribbon.cursor.as_ref() == Some(&id);
        let look = div()
            .id(id.clone())
            .named_as(gpui::Role::ComboBox, button.label.clone())
            .flex()
            .items_center()
            .justify_between()
            .w(px(field.width))
            .h(px(LINE))
            .px_1p5()
            .border_1()
            .border_color(rgb(if marked { theme::FOCUS } else { theme::BORDER }))
            .rounded_sm()
            .bg(rgb(theme::SURFACE))
            .child(
                div()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(field.value.clone()),
            )
            .child(icon("chevron-down", 10., theme::MUTED));
        let look = self.with_tip(look, button, cx);
        let look = if live {
            look.hover(|s| s.bg(rgb(theme::HOVER)))
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(Self::press(id.clone(), cx))
        } else {
            look.opacity(DISABLED)
        };
        let list = open
            .then(|| button.drop.clone())
            .flatten()
            .and_then(|drop| self.drop_down(&drop, cx));
        let letters = self.letters_of(&id, place.inside);
        column()
            .relative()
            .child(look)
            .children(letters.map(|l| letters_mark(&l)))
            .children(list)
    }

    /// The list or view that is open, below its button.
    fn drop_down(&mut self, drop: &Opens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let content = match drop {
            Opens::Old(menu) => match self.size_grid(menu.0, cx) {
                Some(grid) => {
                    self.menu.filter(|m| *m == menu.0)?;
                    grid.into_any_element()
                }
                None => return self.menu_list(menu.0, cx).map(|l| l.into_any_element()),
            },
            Opens::View(_) => self.ribbon.view.as_ref()?.view.clone().into_any_element(),
            Opens::List(make) => {
                let choices = make(self, cx);
                self.list(choices, cx).into_any_element()
            }
        };
        let id = self.ribbon.drop.clone();
        let frame = div()
            .id("ribbon-drop")
            .occlude()
            .mt_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .shadow_md()
            .on_mouse_down_out(cx.listener(move |this, _, window, cx| {
                this.ribbon.closed = id.clone().map(|id| (id, Instant::now()));
                this.close_list(window, cx);
                this.menu = None;
            }))
            .child(content);
        let frame = deferred(anchored().snap_to_window().child(frame)).with_priority(2);
        let below = div().absolute().left_0().top_full().child(frame);
        Some(below.into_any_element())
    }

    fn list(&mut self, choices: Choices, cx: &mut Context<Self>) -> Stateful<Div> {
        let tiles = choices.columns > 1;
        let ticks = !tiles && choices.entries.iter().any(|e| e.on.is_some());
        let at = self.ribbon.entry;
        let mut lines: Vec<AnyElement> = Vec::new();
        let mut row: Vec<AnyElement> = Vec::new();
        let end = |row: &mut Vec<AnyElement>, lines: &mut Vec<AnyElement>| {
            if !row.is_empty() {
                let tiles = std::mem::take(row);
                lines.push(div().flex().flex_none().children(tiles).into_any_element());
            }
        };
        for (i, e) in choices.entries.iter().enumerate() {
            match e.kind {
                EntryKind::Line => {
                    end(&mut row, &mut lines);
                    let line = div().h(px(1.)).my_1().flex_none().bg(rgb(theme::BORDER));
                    lines.push(line.into_any_element());
                }
                EntryKind::Heading => {
                    end(&mut row, &mut lines);
                    let name = div()
                        .flex_none()
                        .px_2()
                        .pt_1()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::MUTED))
                        .child(e.label.clone());
                    lines.push(name.into_any_element());
                }
                EntryKind::Choice => {
                    // One without a picture is a line of words below them.
                    let tile = tiles && !matches!(e.picture, Picture::None);
                    let look = self.entry(i, e, tile, ticks, at == Some(i), cx);
                    if tile {
                        row.push(look.into_any_element());
                        if row.len() == choices.columns {
                            end(&mut row, &mut lines);
                        }
                    } else {
                        end(&mut row, &mut lines);
                        lines.push(look.into_any_element());
                    }
                }
            }
        }
        end(&mut row, &mut lines);
        div()
            .id("ribbon-list")
            .track_scroll(&self.ribbon.scroll)
            .flex()
            .flex_col()
            .min_w(px(140.))
            .when_some(choices.width, |d, w| d.w(px(w)))
            .max_h(px(420.))
            .overflow_y_scroll()
            .p_1()
            .on_hover(cx.listener(|this, inside: &bool, window, cx| {
                if !inside {
                    this.end_try(window, cx);
                }
            }))
            .children(lines)
    }

    fn entry(
        &self,
        i: usize,
        e: &Entry,
        tile: bool,
        ticks: bool,
        marked: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let picture = match &e.picture {
            Picture::None => None,
            Picture::Icon(name) => {
                let size = if tile { 24. } else { 16. };
                Some(icon(name, size, theme::TEXT).into_any_element())
            }
            Picture::Swatch(color) => Some(
                div()
                    .flex_none()
                    .size(px(if tile { 18. } else { 14. }))
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .bg(rgb(color.unwrap_or(theme::SURFACE)))
                    .into_any_element(),
            ),
            Picture::Draw(draw) => Some(draw()),
        };
        let on = e.on == Some(true);
        let look = div()
            .id(("ribbon-entry", i))
            .named_as(gpui::Role::MenuItem, e.label.clone())
            .flex_none()
            .flex()
            .items_center()
            .rounded_sm()
            .when(marked, |d| d.bg(rgb(theme::HOVER)))
            .when(on && tile, |d| d.bg(rgb(theme::PRESSED)));
        let look = if tile {
            look.p_1().justify_center().children(picture).tooltip(tip(
                e.label.clone(),
                e.keys.clone(),
                e.help.clone(),
            ))
        } else {
            look.gap_2()
                .px_2()
                .min_h(px(24.))
                .when(ticks, |d| {
                    let tick = on.then(|| icon("check", 12., theme::TEXT));
                    d.child(div().flex_none().size(px(12.)).children(tick))
                })
                .children(picture)
                .child(div().flex_1().whitespace_nowrap().child(e.label.clone()))
                .when(!e.keys.is_empty(), |d| {
                    d.child(
                        div()
                            .pl_4()
                            .text_color(rgb(theme::MUTED))
                            .child(e.keys.clone()),
                    )
                })
                .when(!e.help.is_empty(), |d| {
                    d.tooltip(tip(e.label.clone(), e.keys.clone(), e.help.clone()))
                })
        };
        if !e.can() {
            return look.opacity(DISABLED);
        }
        let act = e.act.clone();
        let tries = e.tries.clone();
        look.cursor_pointer()
            .hover(|s| s.bg(rgb(theme::HOVER)))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .when(tries.is_some(), |d| {
                d.on_hover(cx.listener(move |this, inside: &bool, window, cx| {
                    if *inside {
                        this.begin_try(i, tries.as_ref(), window, cx);
                    }
                }))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(act) = &act {
                    this.ribbon.trying = None;
                    this.choose(act, window, cx);
                }
            }))
    }
}

// ---------------------------------------------------------------------------
// Doing

impl Shell {
    /// Carries out what a button or an entry does, and closes what is open.
    pub(super) fn choose(&mut self, act: &Act, window: &mut Window, cx: &mut Context<Self>) {
        self.close_drops(window, cx);
        self.ribbon.peek = false;
        self.ribbon.letters = None;
        self.ribbon.cursor = None;
        self.act(act, window, cx);
    }

    pub(super) fn act(&mut self, act: &Act, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            Act::Event(event) => cx.emit(event.clone()),
            Act::Sheet(command) => cx.emit(command.clone()),
            Act::Send(action) => {
                if let Some(focus) = self.pane().focus.clone() {
                    window.focus(&focus, cx);
                    // After this, as the editor may ask the shell something.
                    let action = Rc::clone(action);
                    window.defer(cx, move |window, cx| {
                        focus.dispatch_action(action.as_ref(), window, cx);
                    });
                }
            }
            Act::Run(run) => Rc::clone(run)(self, window, cx),
        }
        cx.notify();
    }

    fn begin_try(
        &mut self,
        entry: usize,
        tries: Option<&Act>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ribbon.trying == Some(entry) {
            return;
        }
        match tries {
            Some(act) => {
                self.ribbon.trying = Some(entry);
                self.act(act, window, cx);
            }
            None => self.end_try(window, cx),
        }
    }

    fn end_try(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ribbon.trying.take().is_some()
            && let Some(leave) = self.choices(cx).and_then(|c| c.leave)
        {
            self.act(&leave, window, cx);
        }
    }

    /// The open list.
    fn choices(&mut self, cx: &mut Context<Self>) -> Option<Choices> {
        let id = self.ribbon.drop.clone()?;
        let spot = self.ribbon.spots.iter().find(|s| s.id == id)?;
        match spot.drop.clone()? {
            Opens::List(make) => Some(make(self, cx)),
            _ => None,
        }
    }

    /// Opens or closes what is below the button `id`.
    fn open_drop(&mut self, id: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spot) = self.ribbon.spots.iter().find(|s| s.id == *id).cloned() else {
            return;
        };
        let was = self.ribbon.drop.as_ref() == Some(id);
        self.close_list(window, cx);
        self.menu = None;
        // A folded group is a button that opens its panel.
        let group = !spot.inside
            && spot.act.is_none()
            && self.ribbon.folds.iter().any(|g| *g == id.as_ref());
        if group {
            let open = self.ribbon.group.is_some_and(|g| *g == **id);
            self.ribbon.group = match open {
                true => None,
                false => self
                    .ribbon
                    .folds
                    .iter()
                    .find(|g| **g == id.as_ref())
                    .copied(),
            };
            cx.notify();
            return;
        }
        if !spot.inside {
            self.ribbon.group = None;
        }
        if was {
            return;
        }
        match spot.drop {
            Some(Opens::View(make)) => {
                let view = make(self, window, cx);
                window.focus(&view.focus, cx);
                self.ribbon.view = Some(view);
            }
            Some(Opens::Old(menu)) => {
                self.ribbon.size = (0, 0);
                self.menu = Some(menu.0);
            }
            Some(Opens::List(_)) => {}
            None => return,
        }
        self.ribbon.drop = Some(id.clone());
        self.ribbon.scroll = ScrollHandle::new();
        cx.notify();
    }

    /// Closes the list or view, but not the panel of a folded group.
    fn close_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_try(window, cx);
        if let Some(view) = self.ribbon.view.take() {
            self.focus_editor(window, cx);
            if let Some(closed) = view.closed {
                closed(self, window, cx);
            }
        }
        self.ribbon.drop = None;
        self.ribbon.entry = None;
        cx.notify();
    }

    /// Closes every list, view and panel of the ribbon.
    pub fn close_drops(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_list(window, cx);
        self.ribbon.group = None;
        self.menu = None;
    }

    /// Shows only the tabs, or everything again.
    pub fn fold_ribbon(&mut self, folded: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.close_drops(window, cx);
        self.ribbon.folded = folded;
        crate::habits::change(|h| h.ribbon_folded = folded, cx);
        self.ribbon.peek = false;
        cx.notify();
    }

    /// The letters after Alt show.
    pub fn shows_letters(&self) -> bool {
        self.ribbon.letters.is_some()
    }

    /// Whether a list or picker of the ribbon is open.
    pub fn drop_is_open(&self) -> bool {
        self.ribbon.drop.is_some() || self.menu.is_some()
    }

    pub fn ribbon_is_folded(&self) -> bool {
        self.ribbon.folded
    }

    pub(super) fn show_tab(&mut self, tab: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.close_drops(window, cx);
        self.ribbon.peek = self.ribbon.folded && !(self.ribbon.peek && self.tab == tab);
        if tab == 0 {
            self.show_file_page(super::file_page::Page::Info, window, cx);
        }
        self.tab = tab;
        self.tab_opened(tab, cx);
        cx.notify();
    }
}

// ---------------------------------------------------------------------------
// The keyboard

/// Gives the ribbon of this window each key before anything else has it.
pub(super) fn keys(window: &Window, cx: &mut Context<Shell>) -> Subscription {
    let shell = cx.entity().downgrade();
    let own = window.window_handle();
    cx.intercept_keystrokes(move |event, window, cx| {
        if window.window_handle() != own {
            return;
        }
        let taken = shell.update(cx, |shell, cx| {
            shell.dialogs.read(cx).takes_key(&event.keystroke, cx)
                || !shell.dialogs.read(cx).blocks(cx)
                    && shell.ribbon_key(&event.keystroke, window, cx)
        });
        if taken.unwrap_or(false) {
            cx.stop_propagation();
        }
    })
}

impl Shell {
    /// The letters of the controls that can be reached now.
    fn letter_list(&self) -> Vec<(SharedString, String)> {
        let inside = self.ribbon.group.is_some();
        let spots: Vec<&Spot> = self
            .ribbon
            .spots
            .iter()
            .filter(|s| s.inside == inside)
            .collect();
        let controls: Vec<(&str, &str)> =
            spots.iter().map(|s| (s.letters, s.name.as_ref())).collect();
        spots
            .iter()
            .map(|s| s.id.clone())
            .zip(assign_letters(&controls))
            .collect()
    }

    fn letters_of(&self, id: &SharedString, inside: bool) -> Option<String> {
        if self.ribbon.letters != Some(Letters::Buttons)
            || self.ribbon.drop.is_some()
            || inside != self.ribbon.group.is_some()
        {
            return None;
        }
        let shown = &self.ribbon.shown;
        let letters = shown.iter().find(|(i, _)| i == id).map(|(_, l)| l)?;
        letters
            .starts_with(&self.ribbon.typed)
            .then(|| letters.clone())
            .filter(|l| !l.is_empty())
    }

    pub(super) fn tab_mark(&self, letters: &str) -> Option<gpui::Deferred> {
        let shows = self.ribbon.letters == Some(Letters::Tabs)
            && !letters.is_empty()
            && letters.starts_with(&self.ribbon.typed);
        // Over the ribbon, which is drawn after the tabs.
        shows.then(|| deferred(letters_mark(letters)))
    }

    /// Alt alone, pressed and let go, shows the letters or hides them.
    pub(super) fn ribbon_modifiers(
        &mut self,
        event: &ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = event.modifiers;
        if m.alt && !m.control && !m.shift && !m.platform {
            self.ribbon.alt = true;
            return;
        }
        let alone = std::mem::take(&mut self.ribbon.alt) && !m.modified();
        if !alone || self.settings_open.is_some() || self.home.is_some() || self.tab == 0 {
            return;
        }
        if self.ribbon.letters.is_some() || self.ribbon.cursor.is_some() {
            self.leave_ribbon(window, cx);
        } else {
            self.close_drops(window, cx);
            self.ribbon.typed.clear();
            self.ribbon.letters = Some(Letters::Tabs);
            cx.notify();
        }
    }

    fn leave_ribbon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_drops(window, cx);
        self.ribbon.letters = None;
        self.ribbon.cursor = None;
        self.ribbon.peek = false;
        self.ribbon.typed.clear();
        cx.notify();
    }

    /// Any click ends the letters.
    pub(super) fn ribbon_pressed(&mut self, cx: &mut Context<Self>) {
        self.ribbon.alt = false;
        self.ribbon.closed = None;
        if !std::mem::replace(&mut self.ribbon.pressed, true) {
            cx.notify();
        }
        if self.ribbon.letters.take().is_some() | self.ribbon.cursor.take().is_some() {
            cx.notify();
        }
    }

    /// A key before the document gets it. True if it was for the ribbon.
    pub(super) fn ribbon_key(
        &mut self,
        event: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Alt let go comes as a key of that name first; what it does is in
        // `ribbon_modifiers`.
        if event.is_modifier_key() {
            return false;
        }
        self.ribbon.alt = false;
        if self.settings_open.is_some() || self.home.is_some() {
            return false;
        }
        let key = event.key.as_str();
        let m = event.modifiers;
        // Open views have the keyboard themselves.
        if self.ribbon.view.is_some() {
            return false;
        }
        if self.menu.is_some() {
            if !m.modified() {
                self.menu_key(key, window, cx);
            }
            return !m.modified();
        }
        // A click beside it closed the list that its owner draws.
        let drawn = |s: &Spot| matches!(s.drop, Some(Opens::Old(_)));
        let open = self.ribbon.drop.as_ref();
        if open.is_some_and(|d| self.ribbon.spots.iter().any(|s| s.id == *d && drawn(s))) {
            self.ribbon.drop = None;
        }
        if self.ribbon.drop.is_some() {
            return !m.modified() && self.list_key(key, window, cx);
        }
        let active = self.ribbon.letters.is_some()
            || self.ribbon.cursor.is_some()
            || self.ribbon.group.is_some();
        let letter = key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric();
        if !active {
            if !m.modified() && self.file_page_key(key, window, cx) {
                return true;
            }
            // Alt with a letter opens that tab.
            let alt_only = m.alt && !m.control && !m.shift && !m.platform;
            if !alt_only || !letter || self.tab == 0 {
                return false;
            }
            self.ribbon.typed.clear();
            self.ribbon.letters = Some(Letters::Tabs);
            if !self.type_letter(key, window, cx) {
                self.ribbon.letters = None;
                return false;
            }
            return true;
        }
        if m.control || m.platform {
            return false;
        }
        match key {
            "escape" => self.step_back(window, cx),
            "left" | "right" | "up" | "down" | "tab" => self.move_cursor(key, m.shift, cx),
            "home" | "end" => self.jump_cursor(key == "end", cx),
            "enter" | "space" => {
                if let Some(id) = self.ribbon.cursor.clone() {
                    self.use_control(&id, window, cx);
                } else {
                    self.leave_ribbon(window, cx);
                }
            }
            _ if letter && self.ribbon.letters.is_some() => {
                self.type_letter(key, window, cx);
            }
            _ => {
                self.leave_ribbon(window, cx);
                return false;
            }
        }
        true
    }

    fn step_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ribbon.typed.is_empty() {
            self.ribbon.typed.clear();
        } else if self.ribbon.group.take().is_some() {
        } else if self.ribbon.letters == Some(Letters::Buttons) {
            self.ribbon.letters = Some(Letters::Tabs);
            self.ribbon.cursor = None;
        } else {
            self.leave_ribbon(window, cx);
        }
        cx.notify();
    }

    /// One more letter. False if nothing begins with it.
    fn type_letter(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let typed = format!("{}{}", self.ribbon.typed, key.to_ascii_uppercase());
        if self.ribbon.letters == Some(Letters::Tabs) {
            let tabs = self.ribbon_tabs();
            if !tabs.iter().any(|t| t.letters.starts_with(&typed)) {
                return false;
            }
            self.ribbon.typed = typed;
            if let Some(tab) = tabs.iter().find(|t| t.letters == self.ribbon.typed) {
                self.ribbon.typed.clear();
                self.close_drops(window, cx);
                if tab.id == 0 {
                    self.show_file_page(super::file_page::Page::Info, window, cx);
                }
                self.tab = tab.id;
                self.tab_opened(self.tab, cx);
                self.ribbon.peek = self.ribbon.folded && tab.id != 0;
                self.ribbon.letters = (tab.id != 0).then_some(Letters::Buttons);
                self.ribbon.shown.clear();
            }
        } else {
            let all = std::mem::take(&mut self.ribbon.shown);
            let hit = all
                .iter()
                .find(|(_, l)| *l == typed)
                .map(|(i, _)| i.clone());
            let some = all.iter().any(|(_, l)| l.starts_with(&typed));
            self.ribbon.shown = all;
            if let Some(id) = hit {
                self.ribbon.typed.clear();
                self.use_control(&id, window, cx);
            } else if some {
                self.ribbon.typed = typed;
            }
        }
        cx.notify();
        true
    }

    /// Presses a control for the keyboard.
    fn use_control(&mut self, id: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spot) = self.ribbon.spots.iter().find(|s| s.id == *id).cloned() else {
            return;
        };
        if !spot.enabled {
            return;
        }
        match (&spot.act, &spot.drop) {
            (Some(act), None) => self.choose(act, window, cx),
            (_, Some(_)) => {
                self.ribbon.cursor = Some(id.clone());
                self.open_drop(id, window, cx);
                self.ribbon.shown.clear();
                if self.ribbon.group.is_some() && !spot.inside {
                    self.ribbon.cursor = None;
                } else {
                    self.move_entry(1, cx, window);
                }
            }
            (None, None) => {}
        }
    }

    fn move_cursor(&mut self, key: &str, back: bool, cx: &mut Context<Self>) {
        self.ribbon.letters = None;
        let inside = self.ribbon.group.is_some();
        let spots: Vec<&Spot> = self
            .ribbon
            .spots
            .iter()
            .filter(|s| s.inside == inside && s.enabled)
            .collect();
        let at = self
            .ribbon
            .cursor
            .as_ref()
            .and_then(|id| spots.iter().position(|s| s.id == *id));
        let places: Vec<(usize, usize)> = spots.iter().map(|s| (s.col, s.row)).collect();
        let key = match (key, back) {
            ("tab", true) => "back",
            _ => key,
        };
        if let Some(next) = next_spot(&places, at, key) {
            self.ribbon.cursor = Some(spots[next].id.clone());
        }
        cx.notify();
    }

    fn jump_cursor(&mut self, end: bool, cx: &mut Context<Self>) {
        let inside = self.ribbon.group.is_some();
        let mut spots = self
            .ribbon
            .spots
            .iter()
            .filter(|s| s.inside == inside && s.enabled);
        let to = if end { spots.next_back() } else { spots.next() };
        self.ribbon.cursor = to.map(|s| s.id.clone());
        self.ribbon.letters = None;
        cx.notify();
    }

    /// A key while a list is open.
    fn list_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let columns = self.choices(cx).map_or(1, |c| c.columns) as isize;
        match key {
            "escape" => {
                let button = self.ribbon.drop.clone();
                self.close_list(window, cx);
                self.ribbon.cursor = self.ribbon.cursor.take().and(button);
            }
            "down" => self.move_entry(columns, cx, window),
            "up" => self.move_entry(-columns, cx, window),
            "right" if columns > 1 => self.move_entry(1, cx, window),
            "left" if columns > 1 => self.move_entry(-1, cx, window),
            "tab" => self.move_entry(1, cx, window),
            "home" | "end" => {
                self.ribbon.entry = None;
                self.move_entry(if key == "end" { -1 } else { 1 }, cx, window);
            }
            "enter" | "space" => {
                let entry = self.ribbon.entry;
                let act = self
                    .choices(cx)
                    .and_then(|c| c.entries.into_iter().nth(entry?))
                    .filter(Entry::can)
                    .and_then(|e| e.act);
                if let Some(act) = act {
                    self.ribbon.trying = None;
                    self.choose(&act, window, cx);
                }
            }
            _ if key.chars().count() == 1 => {
                // The next entry that begins with it.
                let Some(choices) = self.choices(cx) else {
                    return true;
                };
                let n = choices.entries.len();
                let from = self.ribbon.entry.map_or(0, |e| e + 1);
                let next = (0..n).map(|i| (from + i) % n).find(|&i| {
                    let e = &choices.entries[i];
                    e.can() && e.label.to_lowercase().starts_with(key)
                });
                if let Some(next) = next {
                    self.go_to_entry(next, &choices, window, cx);
                }
            }
            _ => {}
        }
        true
    }

    fn move_entry(&mut self, by: isize, cx: &mut Context<Self>, window: &mut Window) {
        let Some(choices) = self.choices(cx) else {
            return;
        };
        let can: Vec<usize> = (0..choices.entries.len())
            .filter(|&i| choices.entries[i].can())
            .collect();
        if let Some(to) = next_entry(&can, self.ribbon.entry, by) {
            self.go_to_entry(to, &choices, window, cx);
        }
    }

    fn go_to_entry(
        &mut self,
        entry: usize,
        choices: &Choices,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ribbon.entry = Some(entry);
        self.ribbon
            .scroll
            .scroll_to_item(entry / choices.columns.max(1));
        self.begin_try(entry, choices.entries[entry].tries.as_ref(), window, cx);
        cx.notify();
    }
}

/// Which of the entries that can be chosen comes `by` further, going round.
fn next_entry(can: &[usize], at: Option<usize>, by: isize) -> Option<usize> {
    let n = can.len() as isize;
    if n == 0 {
        return None;
    }
    let to = match at.and_then(|e| can.iter().position(|&i| i == e)) {
        Some(at) => at as isize + by,
        None if by > 0 => 0,
        None => -1,
    };
    can.get(to.rem_euclid(n) as usize).copied()
}

/// Where an arrow key goes from control `at`. Controls are given by column
/// and row, column by column.
fn next_spot(spots: &[(usize, usize)], at: Option<usize>, key: &str) -> Option<usize> {
    let n = spots.len();
    if n == 0 {
        return None;
    }
    let Some(at) = at else {
        return Some(0);
    };
    let (col, row) = spots[at];
    // The one in the next column that is nearest to this row.
    let across = |cols: &mut dyn Iterator<Item = usize>| {
        let next = cols.next()?;
        (0..n)
            .filter(|&i| spots[i].0 == next)
            .min_by_key(|&i| spots[i].1.abs_diff(row))
    };
    let cols: Vec<usize> = {
        let mut all: Vec<usize> = spots.iter().map(|s| s.0).collect();
        all.sort_unstable();
        all.dedup();
        all
    };
    match key {
        "tab" => Some((at + 1) % n),
        "back" => Some((at + n - 1) % n),
        "right" => across(
            &mut cols
                .iter()
                .copied()
                .filter(|&c| c > col)
                .chain(cols.first().copied()),
        ),
        "left" => across(
            &mut cols
                .iter()
                .rev()
                .copied()
                .filter(|&c| c < col)
                .chain(cols.last().copied()),
        ),
        "down" => (0..n)
            .filter(|&i| spots[i].0 == col && spots[i].1 > row)
            .min_by_key(|&i| spots[i].1)
            .or(Some(at)),
        _ => (0..n)
            .filter(|&i| spots[i].0 == col && spots[i].1 < row)
            .max_by_key(|&i| spots[i].1)
            .or(Some(at)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every letter 7 px wide.
    fn wide(text: &str) -> f32 {
        text.chars().count() as f32 * 7.
    }

    fn insert() -> Group {
        Group::new("pages", "Pages", "file-text")
            .item(Button::new("cover", "book", "Cover Page").big())
            .item(Button::new("blank", "file", "Blank Page").big())
            .item(Button::new("break", "minus", "Page Break").big())
    }

    #[test]
    fn a_group_shrinks_from_big_buttons_to_one() {
        let s = shapes(&insert(), wide);
        assert_eq!(
            s.cols,
            [
                vec![Col::Big(0), Col::Big(1), Col::Big(2)],
                vec![Col::Stack(0, 3, true)],
                vec![Col::Stack(0, 3, false)],
                vec![],
            ]
            .into_iter()
            .take(s.cols.len())
            .collect::<Vec<_>>()
        );
        assert!(s.widths.windows(2).all(|w| w[1] < w[0]), "{:?}", s.widths);
        // Small buttons go three below each other; a big one stands alone.
        let mixed = Group::new("g", "G", "x")
            .items(["a", "b", "c", "d"].map(|id| Button::new(id, "x", "Name")))
            .item(Button::new("e", "x", "Big").big());
        assert_eq!(
            group_cols(&mixed.items, 0),
            [Col::Stack(0, 3, true), Col::Stack(3, 4, true), Col::Big(4)]
        );
        let split = Group::new("g", "G", "x")
            .item(Button::new("a", "x", "A"))
            .split()
            .item(Button::new("b", "x", "B"));
        assert_eq!(
            group_cols(&split.items, 0),
            [Col::Stack(0, 1, true), Col::Stack(2, 3, true)]
        );
    }

    #[test]
    fn groups_give_way_from_the_right_and_fold_last() {
        let widths = vec![vec![300., 200., 100., 50.]; 3];
        let folds = [true; 3];
        let none = [false; 3];
        let at = |room| fit(&widths, &folds, &none, room);
        assert_eq!(at(900.), [0, 0, 0]);
        assert_eq!(at(899.), [0, 0, 1]);
        assert_eq!(at(700.), [0, 1, 1]);
        assert_eq!(at(600.), [1, 1, 1]);
        assert_eq!(at(599.), [1, 1, 2]);
        assert_eq!(at(300.), [2, 2, 2]);
        assert_eq!(at(299.), [2, 2, 3]);
        assert_eq!(at(10.), [3, 3, 3]);
        // One that is to be folded after the others.
        assert_eq!(fit(&widths, &folds, &[false, false, true], 200.), [3, 3, 2]);
        // A group that cannot become smaller stays.
        let mixed = vec![vec![300.], vec![300., 50.]];
        assert_eq!(fit(&mixed, &[false, true], &[false; 2], 400.), [0, 1]);
        assert_eq!(fit(&mixed, &[false, true], &[false; 2], 10.), [0, 1]);
        assert_eq!(fit(&[], &[], &[], 10.), [0; 0]);
    }

    #[test]
    fn long_names_take_two_lines() {
        let two = |s: &str| two_lines(s, wide);
        assert_eq!(two("Page Break"), ("Page".into(), Some("Break".into())));
        assert_eq!(two("Table"), ("Table".into(), None));
        assert_eq!(
            two("Insert Page Number"),
            ("Insert Page".into(), Some("Number".into()))
        );
        assert_eq!(two("पृष्ठ विभाजन").1.as_deref(), Some("विभाजन"));
    }

    #[test]
    fn letters_are_never_the_beginning_of_others() {
        let controls = [
            ("P", "Paste"),
            ("", "Pictures"),
            ("", "Page"),
            ("FC", "Color"),
            ("F", "Font"),
            ("", "यो"),
            ("", "Pig"),
        ];
        let got = assign_letters(&controls);
        assert_eq!(got[0], "P");
        assert_eq!(got[3], "FC");
        for (i, a) in got.iter().enumerate() {
            assert!(!a.is_empty());
            for (j, b) in got.iter().enumerate() {
                assert!(i == j || !a.starts_with(b.as_str()), "{got:?}");
            }
        }
        // More controls than letters.
        let many = vec![("", "Same"); 60];
        let got: HashSet<String> = assign_letters(&many).into_iter().collect();
        assert_eq!(got.len(), 60);
    }

    #[test]
    fn arrow_keys_follow_what_is_seen() {
        // Two big ones around a stack of three.
        let spots = [(0, 0), (1, 0), (1, 1), (1, 2), (2, 0)];
        let go = |at: usize, key: &str| next_spot(&spots, Some(at), key).unwrap();
        assert_eq!(next_spot(&spots, None, "right"), Some(0));
        assert_eq!(go(0, "right"), 1);
        assert_eq!(go(1, "down"), 2);
        assert_eq!(go(3, "down"), 3);
        assert_eq!(go(2, "up"), 1);
        assert_eq!(go(3, "right"), 4);
        assert_eq!(go(4, "right"), 0);
        assert_eq!(go(0, "left"), 4);
        assert_eq!(go(4, "tab"), 0);
        assert_eq!(go(0, "back"), 4);
        assert_eq!(next_spot(&[], None, "right"), None);
    }

    #[test]
    fn entries_go_round_and_leave_out_what_cannot_be_chosen() {
        let can = [1, 2, 5];
        assert_eq!(next_entry(&can, None, 1), Some(1));
        assert_eq!(next_entry(&can, None, -1), Some(5));
        assert_eq!(next_entry(&can, Some(2), 1), Some(5));
        assert_eq!(next_entry(&can, Some(5), 1), Some(1));
        assert_eq!(next_entry(&can, Some(1), -1), Some(5));
        assert_eq!(next_entry(&[], Some(1), 1), None);
    }

    #[test]
    fn every_tab_of_an_app_has_letters_of_its_own() {
        for (tabs, excel) in [
            (
                &[
                    "File",
                    "Home",
                    "Insert",
                    "Design",
                    "Layout",
                    "References",
                    "Mailings",
                    "Review",
                    "View",
                    "Table",
                    "Picture",
                    "Shape",
                    "Chart",
                    "Header & Footer",
                    "Equation",
                ][..],
                false,
            ),
            (
                &[
                    "File",
                    "Home",
                    "Insert",
                    "Page Layout",
                    "Formulas",
                    "Data",
                    "Review",
                    "View",
                    "Table",
                    "Chart",
                ],
                true,
            ),
            (
                &[
                    "File",
                    "Home",
                    "Insert",
                    "Design",
                    "Transitions",
                    "Animations",
                    "Slide Show",
                    "Review",
                    "View",
                ],
                false,
            ),
        ] {
            let letters: HashSet<&str> = tabs.iter().map(|t| tab_letters(t, excel)).collect();
            assert_eq!(letters.len(), tabs.len(), "{letters:?}");
            assert!(!letters.contains(""));
        }
    }
}
