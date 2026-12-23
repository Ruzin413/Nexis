//! The tabs that come with what is selected on a slide.

use super::Shell;
use super::ribbon::Group;
use crate::actions::{SlideObject, SlideObjectState};

pub(super) const SHAPE_TAB: usize = 10;
pub(super) const PICTURE_TAB: usize = 11;
pub(super) const TABLE_DESIGN_TAB: usize = 12;
pub(super) const TABLE_LAYOUT_TAB: usize = 13;
pub(super) const DIAGRAM_TAB: usize = 14;
pub(super) const CHART_TAB: usize = 15;
pub(super) const CLIP_TAB: usize = 16;

type Tab = (usize, &'static str);

/// The tabs for each kind, the first one first shown.
fn tabs_for(kind: SlideObject) -> &'static [Tab] {
    match kind {
        SlideObject::Shape => &[(SHAPE_TAB, "Shape")],
        SlideObject::Picture => &[(PICTURE_TAB, "Picture")],
        SlideObject::Clip => &[(CLIP_TAB, "Playback"), (PICTURE_TAB, "Picture")],
        SlideObject::Table => &[
            (TABLE_DESIGN_TAB, "Table Design"),
            (TABLE_LAYOUT_TAB, "Table Layout"),
        ],
        SlideObject::Diagram => &[(DIAGRAM_TAB, "Diagram"), (SHAPE_TAB, "Shape")],
        SlideObject::Chart => &[(CHART_TAB, "Chart")],
    }
}

/// Those that have buttons already.
const READY: &[usize] = &[
    SHAPE_TAB,
    PICTURE_TAB,
    TABLE_DESIGN_TAB,
    TABLE_LAYOUT_TAB,
    DIAGRAM_TAB,
    CHART_TAB,
    CLIP_TAB,
];

pub(super) fn object_tabs(state: &SlideObjectState) -> impl Iterator<Item = Tab> + use<> {
    let tabs = state.kind.map_or(&[][..], tabs_for).iter().copied();
    tabs.filter(|t| READY.contains(&t.0))
}

impl Shell {
    /// The groups of a tab that comes with a selection.
    pub(super) fn slide_object_groups(&self, tab: usize) -> Option<Vec<Group>> {
        match tab {
            SHAPE_TAB => Some(self.slide_shape_groups()),
            PICTURE_TAB => Some(self.slide_picture_groups()),
            TABLE_DESIGN_TAB => Some(self.slide_table_design_groups()),
            TABLE_LAYOUT_TAB => Some(self.slide_table_layout_groups()),
            DIAGRAM_TAB => Some(self.slide_diagram_groups()),
            CHART_TAB => Some(self.slide_chart_groups()),
            CLIP_TAB => Some(self.slide_clip_groups()),
            _ => None,
        }
    }

    /// Goes to the tab of what was just put on the slide, and back to Home
    /// when a tab went with what it was for.
    pub(super) fn follow_object(&mut self, opened: u64) {
        let state = self.slide_ribbon.state.object.clone();
        let master = self.slide_ribbon.state.view.master.is_some();
        if state.opened != opened
            && let Some(first) = object_tabs(&state).next()
        {
            self.tab = first.0;
            self.menu = None;
        }
        let there = |t: &Tab| t.0 == self.tab;
        if self.tab >= SHAPE_TAB && !super::slides::tabs(master, &state).iter().any(there) {
            self.tab = 1;
            self.menu = None;
        }
    }
}
