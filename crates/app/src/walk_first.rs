//! For the test of every button: what must have happened before a button has
//! something to do. `Unhide rows` needs hidden rows.

use ed_ui::Kind;

use super::Chosen;

/// One thing done first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum First {
    /// Another button, by its whole name.
    Press(&'static str),
    Key(&'static str),
    Type(&'static str),
    /// Column and row from 0, and what is put there.
    Enter(u32, u32, &'static str),
    /// The cells from the first to the last, as column and row.
    Cells((u32, u32), (u32, u32)),
    /// A shape over the text of a document, or a chart in a sheet.
    Object,
    Comment,
    /// The other kind of remark a cell can have.
    Note,
    /// A second and a half, in which a preview ends.
    Wait,
    /// All objects of a document are selected.
    AllObjects,
    /// The selection of the situation again.
    Choose,
    /// A picture is inserted and selected.
    Picture,
    /// The header of the page is open.
    Header,
    /// The caret is in a pivot table with a field and a value.
    Pivot,
    /// Cells with small charts are selected.
    Sparks,
    /// A shape is drawn on a sheet with the mouse.
    Draw,
}

/// Which buttons are pressed in a situation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Only {
    All,
    /// Those of a tab that is there only then.
    Tab(&'static str),
    /// Those of a group after something was copied.
    Group(&'static str),
    /// Those for a thing that has no tab of its own: what could not be
    /// pressed without it, and the groups in [`FOR_THINGS`].
    Thing(&'static str),
}

/// Groups whose buttons do something to the selected thing.
const FOR_THINGS: [&str; 6] = [
    "Arrange", "Drawing", "Pictures", "Shapes", "Charts", "Diagrams",
];

pub fn is_for_things(name: &str) -> bool {
    let group = name.split(" › ").nth(1);
    group.is_some_and(|g| FOR_THINGS.contains(&g))
}

/// What is selected while buttons are pressed.
#[derive(Clone, Copy, Debug)]
pub struct Situation {
    pub only: Only,
    pub chosen: Chosen,
    pub first: &'static [First],
}

impl Situation {
    pub fn name(&self) -> String {
        match self.only {
            Only::Tab(what) | Only::Thing(what) if !self.first.is_empty() => format!("In {what}"),
            Only::Group(_) => "Copied".into(),
            _ => format!("{:?}", self.chosen),
        }
    }
}

/// The tabs that are always there.
const ALWAYS: [&str; 13] = [
    "Home",
    "Insert",
    "Design",
    "Layout",
    "Page Layout",
    "References",
    "Formulas",
    "Data",
    "Transitions",
    "Animations",
    "Slide Show",
    "Review",
    "View",
];

/// Whether the button `name` is in a tab that comes with a selection.
pub fn of_a_selection(name: &str) -> bool {
    !ALWAYS.contains(&tab_of(name))
}

pub fn tab_of(name: &str) -> &str {
    name.split(" \u{203a} ").next().unwrap_or(name)
}

/// The tabs that come with a selection, and how to get them. Without anything
/// to do first they are there in one of the usual situations.
pub fn tabs(kind: Kind) -> &'static [(&'static str, Chosen, &'static [First])] {
    match kind {
        Kind::Excel => &[
            ("Chart", Chosen::Object, &[]),
            (
                "Table",
                Chosen::Nothing,
                &[
                    Cells((0, 0), (2, 4)),
                    Press("Home › Styles › Format as Table › Light 1"),
                    Cells((1, 1), (1, 1)),
                ],
            ),
            ("Pivot Table", Chosen::Nothing, &[Pivot]),
            ("Sparkline", Chosen::Nothing, &[Sparks]),
            ("Shape", Chosen::Nothing, &[Draw]),
            ("Picture", Chosen::Nothing, &[Picture]),
        ],
        Kind::Presentation => &[(
            "Slide Master",
            Chosen::Nothing,
            &[Press("View › Master Views › Slide Master")],
        )],
        _ => &[
            ("Table", Chosen::Table, &[]),
            ("Shape", Chosen::Object, &[]),
            ("Picture", Chosen::Nothing, &[Picture]),
            (
                "Chart",
                Chosen::Nothing,
                &[Press("Insert › Illustrations › Chart")],
            ),
            ("Header & Footer", Chosen::Nothing, &[Header]),
        ],
    }
}

/// Things that can be selected and have no tab of their own.
fn things(kind: Kind) -> &'static [(&'static str, &'static [First])] {
    match kind {
        Kind::Excel => &[],
        Kind::Presentation => &[
            ("Picture", &[Picture]),
            ("Chart", &[Press("Insert › Charts › Chart")]),
            ("Diagram", &[Press("Insert › Diagrams › Diagram › (list)")]),
        ],
        _ => &[(
            "Diagram",
            &[Press("Insert › Illustrations › Diagram › (list)")],
        )],
    }
}

/// All situations: the usual ones, then those of the other tabs and things.
pub fn situations(kind: Kind) -> Vec<Situation> {
    let usual = super::EVERY.map(|chosen| Situation {
        only: Only::All,
        chosen,
        first: &[],
    });
    let others = tabs(kind).iter().filter(|(_, _, first)| !first.is_empty());
    let others = others.map(|(tab, chosen, first)| Situation {
        only: Only::Tab(tab),
        chosen: *chosen,
        first,
    });
    let things = things(kind).iter().map(|(thing, first)| Situation {
        only: Only::Thing(thing),
        chosen: Chosen::Nothing,
        first,
    });
    // Pasting with formats needs something that was copied here.
    let copied = Situation {
        only: Only::Group("Home › Clipboard"),
        chosen: match kind {
            Kind::Presentation => Chosen::Object,
            _ => Chosen::Text,
        },
        first: match kind {
            Kind::Excel => &[
                Cells((0, 0), (2, 1)),
                Press("Home › Clipboard › Copy"),
                Cells((5, 6), (5, 6)),
            ],
            Kind::Presentation => &[Press("Home › Clipboard › Copy")],
            _ => &[
                Press("Home › Font › Bold"),
                Press("Home › Clipboard › Copy"),
                Key("ctrl-end"),
            ],
        },
    };
    let all = usual.into_iter().chain(others).chain(things);
    all.chain([copied]).collect()
}

/// The situations to try the button `name` in.
pub fn situations_of(kind: Kind, name: &str) -> Vec<Situation> {
    let own = tabs(kind).iter().find(|(tab, ..)| *tab == tab_of(name));
    match own {
        Some((tab, chosen, first)) => vec![Situation {
            only: Only::Tab(tab),
            chosen: *chosen,
            first,
        }],
        None => situations(kind)
            .into_iter()
            .filter(|s| s.only == Only::All)
            .collect(),
    }
}

use First::*;

type Firsts = &'static [(&'static str, &'static [First])];

const WORD: Firsts = &[
    (
        "Reset Picture",
        &[Press("Picture › Arrange › Rotate › Rotate Right 90°")],
    ),
    (
        "number first",
        &[
            Key("ctrl-home"),
            Type("3\n1\n2\n"),
            Key("ctrl-home"),
            Key("shift-down"),
            Key("shift-down"),
            Key("shift-end"),
        ],
    ),
    (
        "After the section before",
        &[Press("Insert › Header & Footer › Number Format › Number 1")],
    ),
    ("Font › Clear All", &[Press("Home › Font › Bold")]),
    (
        "Paragraph › Decrease",
        &[Press("Home › Paragraph › Increase Indent")],
    ),
    (
        "Paragraph › Sort",
        &[
            Key("ctrl-home"),
            Key("shift-down"),
            Key("shift-down"),
            Key("shift-end"),
        ],
    ),
    ("Update the style", &[Press("Home › Font › Bold")]),
    (
        "Bring Forward",
        &[
            Object,
            Choose,
            Press("Layout › Arrange › Send Backward › Send to Back"),
        ],
    ),
    (
        "Send Backward",
        &[
            Object,
            Choose,
            Press("Layout › Arrange › Bring Forward › Bring to Front"),
        ],
    ),
    ("Distribute", &[Object, Object, AllObjects]),
    ("Arrange › Group", &[Object, AllObjects]),
    (
        "Next Footnote",
        &[
            Press("References › Footnotes › Footnote"),
            Choose,
            Press("References › Footnotes › Endnote"),
            Choose,
        ],
    ),
    (
        "Update All",
        &[
            Press("References › Table of Contents › Table of Contents"),
            Choose,
            Key("ctrl-alt-1"),
        ],
    ),
    (
        "Changes › Previous",
        &[
            Press("Review › Tracking › Track Changes"),
            Type("new "),
            Key("ctrl-end"),
        ],
    ),
    (
        "Review › Changes",
        &[
            Press("Review › Tracking › Track Changes"),
            Type("new "),
            Choose,
        ],
    ),
    ("Comments › Previous", &[Comment, Key("ctrl-end")]),
    ("Comments › Next", &[Comment, Key("ctrl-home")]),
    ("Comments › Delete", &[Comment, Choose]),
    (
        "Remove Watermark",
        &[Press("Design › Page Background › Watermark › DRAFT")],
    ),
    (
        "Remove page numbers",
        &[Press("Insert › Header & Footer › Page Number › Left, 1")],
    ),
    (
        "Remove Cover Page",
        &[Press("Insert › Pages › Cover Page › Plain")],
    ),
    (
        "Not beside this",
        &[Press(
            "Layout › Text Flow › Line Numbers › New on every page",
        )],
    ),
    ("Plain Text", &[Press("Shape › Text › Text Look › (list)")]),
    ("½ pt", &[Press("Shape › Shape › Weight › 3 pt")]),
];

const EXCEL: Firsts = &[
    (
        "Shape › Arrange › Bring Forward",
        &[
            Object,
            Draw,
            Press("Shape › Arrange › Send Backward › Send to Back"),
        ],
    ),
    ("Shape › Arrange › Send Backward", &[Object, Draw]),
    ("Clear Notes and Comments", &[Note]),
    (
        "Pivot Table › Data › Refresh",
        &[Enter(1, 1, "99"), Cells((4, 7), (4, 7))],
    ),
    (
        "Sparkline › Group › Group",
        &[Press("Sparkline › Group › Ungroup")],
    ),
    (
        "Picture › Arrange › Bring Forward",
        &[
            Object,
            Picture,
            Press("Picture › Arrange › Send Backward › Send to Back"),
        ],
    ),
    ("Picture › Arrange › Send Backward", &[Object, Picture]),
    (
        "Bring Forward",
        &[
            Object,
            Press("Chart › Arrange › Send Backward › Send to Back"),
        ],
    ),
    ("Send Backward", &[Object]),
    ("Arrange › Align", &[Object, Key("ctrl-a")]),
    ("Arrange › Group", &[Object, Key("ctrl-a")]),
    (
        "Flash Fill",
        &[
            Enter(3, 0, "Name!"),
            Enter(3, 1, "Kathmandu!"),
            Cells((3, 2), (3, 2)),
        ],
    ),
    ("By This Value", &[Cells((1, 1), (1, 1))]),
    ("rows with this value", &[Cells((1, 1), (1, 1))]),
    (
        "Filter › Clear",
        &[
            Cells((1, 1), (1, 1)),
            Press("Data › Filter › By This Value"),
        ],
    ),
    (
        "filter away",
        &[
            Cells((1, 1), (1, 1)),
            Press("Data › Filter › By This Value"),
        ],
    ),
    (
        "ilter again",
        &[
            Cells((1, 1), (1, 1)),
            Press("Data › Filter › By This Value"),
            Enter(1, 1, "9"),
        ],
    ),
    (
        "Filter Again",
        &[
            Cells((1, 1), (1, 1)),
            Press("Data › Filter › By This Value"),
            Enter(1, 1, "9"),
        ],
    ),
    (
        "Show Detail",
        &[
            Cells((0, 1), (16_383, 2)),
            Press("Data › Outline › Group"),
            Press("Data › Outline › Hide Detail"),
        ],
    ),
    (
        "Data › Outline",
        &[Cells((0, 1), (16_383, 2)), Press("Data › Outline › Group")],
    ),
    (
        "Options › Automatic",
        &[Press(
            "Formulas › Calculation › Calculation Options › Manual",
        )],
    ),
    ("Formulas › Calculation", &[Enter(5, 0, "=RAND()")]),
    ("Error Checking", &[Enter(5, 0, "=1/0")]),
    (
        "Remove Arrows",
        &[
            Cells((1, 3), (1, 3)),
            Press("Formulas › Formula Auditing › Trace Precedents"),
        ],
    ),
    ("Trace Dependents", &[Cells((1, 1), (1, 1))]),
    ("Formula Auditing", &[Cells((1, 3), (1, 3))]),
    ("Alignment › Bottom", &[Press("Home › Alignment › Top")]),
    (
        "Alignment › Decrease",
        &[Press("Home › Alignment › Increase Indent")],
    ),
    ("Unmerge", &[Press("Home › Alignment › Merge & Center")]),
    ("Fit row height", &[Press("Home › Font › Font Size › 28")]),
    (
        "Unhide columns",
        &[Press("Home › Cells › Format › Hide columns")],
    ),
    ("Unhide rows", &[Press("Home › Cells › Format › Hide rows")]),
    (
        "Unhide sheet",
        &[
            Press("Home › Cells › Insert › Insert sheet"),
            Press("Home › Cells › Format › Hide sheet"),
        ],
    ),
    (
        "Clear rules",
        &[Press("Home › Styles › Conditional Formatting › Blue")],
    ),
    (
        "No style",
        &[Press("Home › Styles › Format as Table › Light 1")],
    ),
    (
        "Scale to Fit › Height",
        &[Press("Page Layout › Scale to Fit › Height › 1 page")],
    ),
    (
        "Scale to Fit › Width",
        &[Press("Page Layout › Scale to Fit › Width › 1 page")],
    ),
    (
        "Scale to Fit › Scale",
        &[Press("Page Layout › Scale to Fit › Scale › 50%")],
    ),
    (
        "page break away",
        &[Press(
            "Page Layout › Page Setup › Breaks › Start a new page here",
        )],
    ),
    (
        "page breaks away",
        &[Press(
            "Page Layout › Page Setup › Breaks › Start a new page here",
        )],
    ),
    ("Review › Comments › Next", &[Comment, Choose]),
    ("Review › Comments › Previous", &[Comment, Choose]),
    ("Review › Notes › Next", &[Note, Choose]),
    ("Review › Notes › Previous", &[Note, Choose]),
    ("Review › Comments", &[Comment]),
    ("Review › Notes", &[Note]),
    ("Format › No Color", &[Press("Home › Cells › Format › Red")]),
    (
        "Add the selected cells",
        &[
            Press("Page Layout › Page Setup › Print Area › Print only the selected cells"),
            Cells((4, 8), (5, 9)),
        ],
    ),
    (
        "Print the whole sheet",
        &[Press(
            "Page Layout › Page Setup › Print Area › Print only the selected cells",
        )],
    ),
    (
        "Delete sheet",
        &[Press("Home › Cells › Insert › Insert sheet")],
    ),
    (
        "Hide sheet",
        &[Press("Home › Cells › Insert › Insert sheet")],
    ),
    (
        "Workbook Views › Normal",
        &[Press("View › Workbook Views › Page Break Preview")],
    ),
    ("View › Zoom › 100%", &[Press("View › Zoom › Zoom › 200%")]),
];

const SLIDES: Firsts = &[
    ("Distribute", &[Object, Object, AllObjects]),
    (
        "Timing › Move Later",
        &[
            Press("Animations › Animation › All Animations › Fade"),
            Press("Animations › Advanced Animation › Add Animation › Wipe"),
            Press("Animations › Timing › Move Earlier"),
        ],
    ),
    (
        "Timing › Move Earlier",
        &[
            Press("Animations › Animation › All Animations › Fade"),
            Press("Animations › Advanced Animation › Add Animation › Wipe"),
        ],
    ),
    (
        "Animations › Preview",
        &[
            Press("Animations › Animation › All Animations › Fade"),
            Wait,
        ],
    ),
    (
        "Slide › Preview",
        &[
            Press("Transitions › Transition to This Slide › All Transitions › Wipe"),
            Wait,
        ],
    ),
    (
        "After › Never",
        &[Press("Transitions › Timing › After › 5 s")],
    ),
    (
        "Clear Timings",
        &[Press("Transitions › Timing › After › 5 s")],
    ),
    (
        "Ungroup",
        &[
            Object,
            AllObjects,
            Press("Home › Drawing › Arrange › Group"),
        ],
    ),
    ("Arrange › Group", &[Object, AllObjects]),
    (
        "Decrease List Level",
        &[Press("Home › Paragraph › Increase List Level")],
    ),
    ("Slides › Reset", &[Key("ctrl-a"), Key("right")]),
    (
        "Apply To All",
        &[Press(
            "Transitions › Transition to This Slide › All Transitions › Fade",
        )],
    ),
    (
        "Transitions ›",
        &[Press(
            "Transitions › Transition to This Slide › All Transitions › Wipe",
        )],
    ),
    ("Fit to Window", &[Press("View › Zoom › Zoom › 200%")]),
    ("Titles Only", &[Press("View › Views › Outline")]),
    (
        "Animations ›",
        &[Press("Animations › Animation › All Animations › Fade")],
    ),
    (
        "Slides › Section",
        &[Press("Home › Slides › Section › Add Section")],
    ),
    ("Comments ›", &[Comment]),
    ("Insert › Charts", &[Press("Insert › Charts › Chart")]),
    (
        "Edit Diagram",
        &[Press("Insert › Diagrams › Diagram › (list)")],
    ),
];

/// What to do first for the button `name`, or `None` if nothing is known.
pub fn of(kind: Kind, name: &str) -> Option<&'static [First]> {
    let all = match kind {
        Kind::Excel => EXCEL,
        Kind::Presentation => SLIDES,
        _ => WORD,
    };
    let (_, first) = all.iter().find(|(part, _)| name.contains(part))?;
    Some(first)
}
