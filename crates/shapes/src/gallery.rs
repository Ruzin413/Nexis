//! The shapes to choose from, in groups and with plain names.

/// A group of the gallery, in the order in which they are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    Lines,
    Rectangles,
    Basic,
    Arrows,
    Equation,
    Flowchart,
    Stars,
    Callouts,
    Buttons,
    /// Those that only files have.
    Other,
}

impl Group {
    pub const ALL: [Group; 10] = [
        Group::Lines,
        Group::Rectangles,
        Group::Basic,
        Group::Arrows,
        Group::Equation,
        Group::Flowchart,
        Group::Stars,
        Group::Callouts,
        Group::Buttons,
        Group::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Group::Lines => "Lines",
            Group::Rectangles => "Rectangles",
            Group::Basic => "Basic Shapes",
            Group::Arrows => "Block Arrows",
            Group::Equation => "Equation Shapes",
            Group::Flowchart => "Flowchart",
            Group::Stars => "Stars and Banners",
            Group::Callouts => "Callouts",
            Group::Buttons => "Action Buttons",
            Group::Other => "Other",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    /// The name in files.
    pub name: &'static str,
    /// The name for people.
    pub label: &'static str,
    pub group: Group,
}

impl Preset {
    /// Whether it is a line: without an area to fill or text.
    pub fn is_line(&self) -> bool {
        self.group == Group::Lines || self.name == "lineInv" || self.is_connector()
    }

    /// Whether its ends can dock at other shapes (`cxnSp` in files).
    pub fn is_connector(&self) -> bool {
        self.name.contains("Connector") && !self.name.starts_with("flowChart")
            || self.name == "line"
    }
}

/// All presets, by group and in the order of the gallery. Those of
/// [`Group::Other`] are not offered.
pub fn gallery() -> &'static [Preset] {
    &GALLERY
}

/// The name for people of the preset that files call `name`.
pub fn label(name: &str) -> Option<&'static str> {
    GALLERY.iter().find(|p| p.name == name).map(|p| p.label)
}

const fn of(group: Group, name: &'static str, label: &'static str) -> Preset {
    Preset { name, label, group }
}

use Group::*;

#[rustfmt::skip]
static GALLERY: [Preset; 187] = [
    of(Lines, "line", "Line"),
    of(Lines, "straightConnector1", "Straight Connector"),
    of(Lines, "bentConnector3", "Elbow Connector"),
    of(Lines, "curvedConnector3", "Curved Connector"),
    of(Rectangles, "rect", "Rectangle"),
    of(Rectangles, "roundRect", "Rounded Rectangle"),
    of(Rectangles, "snip1Rect", "Rectangle, One Corner Cut"),
    of(Rectangles, "snip2SameRect", "Rectangle, Top Corners Cut"),
    of(Rectangles, "snip2DiagRect", "Rectangle, Diagonal Corners Cut"),
    of(Rectangles, "snipRoundRect", "Rectangle, One Corner Cut and One Rounded"),
    of(Rectangles, "round1Rect", "Rectangle, One Corner Rounded"),
    of(Rectangles, "round2SameRect", "Rectangle, Top Corners Rounded"),
    of(Rectangles, "round2DiagRect", "Rectangle, Diagonal Corners Rounded"),
    of(Basic, "ellipse", "Oval"),
    of(Basic, "triangle", "Triangle"),
    of(Basic, "rtTriangle", "Right Triangle"),
    of(Basic, "parallelogram", "Parallelogram"),
    of(Basic, "trapezoid", "Trapezoid"),
    of(Basic, "diamond", "Diamond"),
    of(Basic, "pentagon", "Pentagon"),
    of(Basic, "hexagon", "Hexagon"),
    of(Basic, "heptagon", "Heptagon"),
    of(Basic, "octagon", "Octagon"),
    of(Basic, "decagon", "Decagon"),
    of(Basic, "dodecagon", "Dodecagon"),
    of(Basic, "pie", "Pie"),
    of(Basic, "chord", "Chord"),
    of(Basic, "teardrop", "Teardrop"),
    of(Basic, "frame", "Frame"),
    of(Basic, "halfFrame", "Half Frame"),
    of(Basic, "corner", "L-Shape"),
    of(Basic, "diagStripe", "Diagonal Stripe"),
    of(Basic, "plus", "Cross"),
    of(Basic, "plaque", "Plaque"),
    of(Basic, "can", "Cylinder"),
    of(Basic, "cube", "Cube"),
    of(Basic, "bevel", "Bevel"),
    of(Basic, "donut", "Ring"),
    of(Basic, "noSmoking", "Not Allowed Sign"),
    of(Basic, "blockArc", "Block Arc"),
    of(Basic, "foldedCorner", "Folded Corner"),
    of(Basic, "smileyFace", "Smiley Face"),
    of(Basic, "heart", "Heart"),
    of(Basic, "lightningBolt", "Lightning Bolt"),
    of(Basic, "sun", "Sun"),
    of(Basic, "moon", "Moon"),
    of(Basic, "cloud", "Cloud"),
    of(Basic, "arc", "Arc"),
    of(Basic, "bracketPair", "Pair of Brackets"),
    of(Basic, "bracePair", "Pair of Braces"),
    of(Basic, "leftBracket", "Left Bracket"),
    of(Basic, "rightBracket", "Right Bracket"),
    of(Basic, "leftBrace", "Left Brace"),
    of(Basic, "rightBrace", "Right Brace"),
    of(Arrows, "rightArrow", "Right Arrow"),
    of(Arrows, "leftArrow", "Left Arrow"),
    of(Arrows, "upArrow", "Up Arrow"),
    of(Arrows, "downArrow", "Down Arrow"),
    of(Arrows, "leftRightArrow", "Left-Right Arrow"),
    of(Arrows, "upDownArrow", "Up-Down Arrow"),
    of(Arrows, "quadArrow", "Four-Way Arrow"),
    of(Arrows, "leftRightUpArrow", "Three-Way Arrow"),
    of(Arrows, "bentArrow", "Bent Arrow"),
    of(Arrows, "uturnArrow", "U-Turn Arrow"),
    of(Arrows, "leftUpArrow", "Left-Up Arrow"),
    of(Arrows, "bentUpArrow", "Bent-Up Arrow"),
    of(Arrows, "curvedRightArrow", "Curved Right Arrow"),
    of(Arrows, "curvedLeftArrow", "Curved Left Arrow"),
    of(Arrows, "curvedUpArrow", "Curved Up Arrow"),
    of(Arrows, "curvedDownArrow", "Curved Down Arrow"),
    of(Arrows, "stripedRightArrow", "Striped Right Arrow"),
    of(Arrows, "notchedRightArrow", "Notched Right Arrow"),
    of(Arrows, "homePlate", "Pentagon Arrow"),
    of(Arrows, "chevron", "Chevron"),
    of(Arrows, "rightArrowCallout", "Right Arrow Callout"),
    of(Arrows, "downArrowCallout", "Down Arrow Callout"),
    of(Arrows, "leftArrowCallout", "Left Arrow Callout"),
    of(Arrows, "upArrowCallout", "Up Arrow Callout"),
    of(Arrows, "leftRightArrowCallout", "Left-Right Arrow Callout"),
    of(Arrows, "quadArrowCallout", "Four-Way Arrow Callout"),
    of(Arrows, "circularArrow", "Circular Arrow"),
    of(Equation, "mathPlus", "Plus Sign"),
    of(Equation, "mathMinus", "Minus Sign"),
    of(Equation, "mathMultiply", "Multiplication Sign"),
    of(Equation, "mathDivide", "Division Sign"),
    of(Equation, "mathEqual", "Equal Sign"),
    of(Equation, "mathNotEqual", "Not Equal Sign"),
    of(Flowchart, "flowChartProcess", "Process"),
    of(Flowchart, "flowChartAlternateProcess", "Alternate Process"),
    of(Flowchart, "flowChartDecision", "Decision"),
    of(Flowchart, "flowChartInputOutput", "Data"),
    of(Flowchart, "flowChartPredefinedProcess", "Predefined Process"),
    of(Flowchart, "flowChartInternalStorage", "Internal Storage"),
    of(Flowchart, "flowChartDocument", "Document"),
    of(Flowchart, "flowChartMultidocument", "Multiple Documents"),
    of(Flowchart, "flowChartTerminator", "Start or End"),
    of(Flowchart, "flowChartPreparation", "Preparation"),
    of(Flowchart, "flowChartManualInput", "Manual Input"),
    of(Flowchart, "flowChartManualOperation", "Manual Operation"),
    of(Flowchart, "flowChartConnector", "Connector"),
    of(Flowchart, "flowChartOffpageConnector", "Connector to Another Page"),
    of(Flowchart, "flowChartPunchedCard", "Card"),
    of(Flowchart, "flowChartPunchedTape", "Punched Tape"),
    of(Flowchart, "flowChartSummingJunction", "Summing Junction"),
    of(Flowchart, "flowChartOr", "Or"),
    of(Flowchart, "flowChartCollate", "Collate"),
    of(Flowchart, "flowChartSort", "Sort"),
    of(Flowchart, "flowChartExtract", "Extract"),
    of(Flowchart, "flowChartMerge", "Merge"),
    of(Flowchart, "flowChartOnlineStorage", "Stored Data"),
    of(Flowchart, "flowChartDelay", "Delay"),
    of(Flowchart, "flowChartMagneticTape", "Sequential Access Storage"),
    of(Flowchart, "flowChartMagneticDisk", "Disk"),
    of(Flowchart, "flowChartMagneticDrum", "Direct Access Storage"),
    of(Flowchart, "flowChartDisplay", "Display"),
    of(Stars, "irregularSeal1", "Explosion 1"),
    of(Stars, "irregularSeal2", "Explosion 2"),
    of(Stars, "star4", "4-Point Star"),
    of(Stars, "star5", "5-Point Star"),
    of(Stars, "star6", "6-Point Star"),
    of(Stars, "star7", "7-Point Star"),
    of(Stars, "star8", "8-Point Star"),
    of(Stars, "star10", "10-Point Star"),
    of(Stars, "star12", "12-Point Star"),
    of(Stars, "star16", "16-Point Star"),
    of(Stars, "star24", "24-Point Star"),
    of(Stars, "star32", "32-Point Star"),
    of(Stars, "ribbon2", "Ribbon Up"),
    of(Stars, "ribbon", "Ribbon Down"),
    of(Stars, "ellipseRibbon2", "Curved Ribbon Up"),
    of(Stars, "ellipseRibbon", "Curved Ribbon Down"),
    of(Stars, "verticalScroll", "Vertical Scroll"),
    of(Stars, "horizontalScroll", "Horizontal Scroll"),
    of(Stars, "wave", "Wave"),
    of(Stars, "doubleWave", "Double Wave"),
    of(Callouts, "wedgeRectCallout", "Rectangular Speech Bubble"),
    of(Callouts, "wedgeRoundRectCallout", "Rounded Speech Bubble"),
    of(Callouts, "wedgeEllipseCallout", "Oval Speech Bubble"),
    of(Callouts, "cloudCallout", "Thought Bubble"),
    of(Callouts, "borderCallout1", "Line Callout"),
    of(Callouts, "borderCallout2", "Bent Line Callout"),
    of(Callouts, "borderCallout3", "Double Bent Line Callout"),
    of(Callouts, "accentCallout1", "Line Callout with Bar"),
    of(Callouts, "accentCallout2", "Bent Line Callout with Bar"),
    of(Callouts, "accentCallout3", "Double Bent Line Callout with Bar"),
    of(Callouts, "callout1", "Line Callout without Border"),
    of(Callouts, "callout2", "Bent Line Callout without Border"),
    of(Callouts, "callout3", "Double Bent Line Callout without Border"),
    of(Callouts, "accentBorderCallout1", "Line Callout with Border and Bar"),
    of(Callouts, "accentBorderCallout2", "Bent Line Callout with Border and Bar"),
    of(Callouts, "accentBorderCallout3", "Double Bent Line Callout with Border and Bar"),
    of(Buttons, "actionButtonBackPrevious", "Back Button"),
    of(Buttons, "actionButtonForwardNext", "Forward Button"),
    of(Buttons, "actionButtonBeginning", "Beginning Button"),
    of(Buttons, "actionButtonEnd", "End Button"),
    of(Buttons, "actionButtonHome", "Home Button"),
    of(Buttons, "actionButtonInformation", "Information Button"),
    of(Buttons, "actionButtonReturn", "Return Button"),
    of(Buttons, "actionButtonMovie", "Video Button"),
    of(Buttons, "actionButtonDocument", "Document Button"),
    of(Buttons, "actionButtonSound", "Sound Button"),
    of(Buttons, "actionButtonHelp", "Help Button"),
    of(Buttons, "actionButtonBlank", "Blank Button"),
    of(Other, "lineInv", "Line, Rising"),
    of(Other, "bentConnector2", "Elbow Connector with One Bend"),
    of(Other, "bentConnector4", "Elbow Connector with Three Bends"),
    of(Other, "bentConnector5", "Elbow Connector with Four Bends"),
    of(Other, "curvedConnector2", "Curved Connector with One Bend"),
    of(Other, "curvedConnector4", "Curved Connector with Three Bends"),
    of(Other, "curvedConnector5", "Curved Connector with Four Bends"),
    of(Other, "nonIsoscelesTrapezoid", "Uneven Trapezoid"),
    of(Other, "pieWedge", "Pie Wedge"),
    of(Other, "funnel", "Funnel"),
    of(Other, "gear6", "6-Tooth Gear"),
    of(Other, "gear9", "9-Tooth Gear"),
    of(Other, "leftCircularArrow", "Circular Arrow, Left"),
    of(Other, "leftRightCircularArrow", "Circular Arrow, Both Ways"),
    of(Other, "swooshArrow", "Swoosh Arrow"),
    of(Other, "leftRightRibbon", "Left-Right Ribbon"),
    of(Other, "upDownArrowCallout", "Up-Down Arrow Callout"),
    of(Other, "flowChartOfflineStorage", "Offline Storage"),
    of(Other, "cornerTabs", "Corner Tabs"),
    of(Other, "squareTabs", "Square Tabs"),
    of(Other, "plaqueTabs", "Plaque Tabs"),
    of(Other, "chartX", "Chart Cross"),
    of(Other, "chartStar", "Chart Star"),
    of(Other, "chartPlus", "Chart Plus"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_is_there_once() {
        let mut names: Vec<_> = GALLERY.iter().map(|p| p.name).collect();
        names.sort_unstable();
        assert_eq!(names, crate::preset_names().collect::<Vec<_>>());
        let mut labels: Vec<_> = GALLERY.iter().map(|p| p.label).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), GALLERY.len());
        assert!(GALLERY.windows(2).all(|w| w[0].group <= w[1].group));
    }

    #[test]
    fn lines_are_known() {
        let lines: Vec<_> = GALLERY
            .iter()
            .filter(|p| p.is_line())
            .map(|p| p.name)
            .collect();
        assert_eq!(lines.len(), 11);
        assert!(
            GALLERY
                .iter()
                .any(|p| p.name == "flowChartConnector" && !p.is_line())
        );
    }
}
