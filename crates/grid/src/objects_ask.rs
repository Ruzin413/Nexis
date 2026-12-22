//! Dialogs about the selected objects, and their right-click menu.

use ed_model::slides::Transform;
use gpui::{Context, SharedString};

use crate::form::{Control, Dialog, Row, checked, text};
use crate::menu::Item;
use crate::objects_edit::{ObjectOrder, ObjectSort};
use crate::view::SheetView;

const INCH: f64 = 914_400.0;
/// As large as Excel lets one be, in inches.
const LARGEST: f64 = 169.0;

struct AltText;

impl Dialog for AltText {
    fn title(&self) -> SharedString {
        "Alt text".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![Row::new(
            "What the object shows, for people who cannot see it",
            [0],
        )]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        view.describe_object(&text(controls, 0, cx), cx);
        Ok(())
    }
}

/// Size and rotation in numbers.
struct Size {
    /// What the boxes said when the dialog opened: only what was changed is
    /// set, so that several objects keep the rest of their own.
    before: [String; 3],
    ratio: f64,
}

/// `2.5`, `2.5"`, `6 cm` or `30 mm` in inches.
fn inches(s: &str) -> Option<f64> {
    let s = s.trim().to_lowercase();
    let units = [
        ("cm", 2.54),
        ("mm", 25.4),
        ("in", 1.0),
        ("\"", 1.0),
        ("pt", 72.0),
    ];
    let unit = units.iter().find(|u| s.ends_with(u.0));
    let (number, per) = unit.map_or((&s[..], 1.0), |u| (&s[..s.len() - u.0.len()], u.1));
    let n = number.trim().replace(',', ".").parse::<f64>().ok()? / per;
    n.is_finite().then_some(n)
}

fn shown(n: f64) -> String {
    let s = format!("{n:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

impl Dialog for Size {
    fn title(&self) -> SharedString {
        "Size and rotation".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![
            Row::new("Height in inches", [0]),
            Row::new("Width in inches", [1]),
            Row::new("Rotation in degrees", [2]),
            Row::new("Keep the proportions", [3]),
        ]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let new = [0, 1, 2].map(|i| Some(text(controls, i, cx)).filter(|t| *t != self.before[i]));
        let side = |t: &Option<String>, name: &str| match t {
            None => Ok(None),
            Some(t) => match inches(t).filter(|n| (0.0..=LARGEST).contains(n)) {
                Some(n) => Ok(Some(n)),
                None => Err(format!("The {name} is a number from 0 to {LARGEST}.")),
            },
        };
        let (mut h, mut w) = (side(&new[0], "height")?, side(&new[1], "width")?);
        if checked(controls, 3) && self.ratio > 0.0 {
            match (h, w) {
                (Some(high), None) => w = Some(high * self.ratio),
                (None, Some(wide)) => h = Some(wide / self.ratio),
                _ => {}
            }
        }
        let turn = match &new[2] {
            None => None,
            Some(t) => {
                let n = t.trim().trim_end_matches('°').replace(',', ".");
                let n = n.parse::<f64>().ok().filter(|n| n.abs() <= 3600.0);
                let n = n.ok_or("The rotation is a number of degrees.")?;
                Some((n * 60_000.0).round() as i32)
            }
        };
        let emu = |inches: Option<f64>, old: i64| inches.map_or(old, |n| (n * INCH).round() as i64);
        view.place_objects("Size", cx, |t| Transform {
            width: emu(w, t.width),
            height: emu(h, t.height),
            rotation: turn.map_or(t.rotation, |r| r.rem_euclid(21_600_000)),
            ..t
        });
        Ok(())
    }
}

impl SheetView {
    /// Asks for a description of the selected object.
    pub fn ask_alt_text(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.object_state() else {
            return;
        };
        let field = self.new_text(&state.description, "A chart of sales by month", cx);
        self.open_form(AltText, vec![field], cx);
    }

    /// Asks for the size and rotation of the selected objects.
    pub fn ask_object_size(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.object_state() else {
            return;
        };
        let (w, h) = (state.size.0 as f64 / INCH, state.size.1 as f64 / INCH);
        let degrees = f64::from(state.rotation) / 60_000.0;
        let before = [shown(h), shown(w), shown(degrees)];
        let mut controls: Vec<Control> = Vec::new();
        for t in &before {
            controls.push(self.new_field(t, "", cx));
        }
        let picture = state.sort == ObjectSort::Picture;
        controls.push(Control::Check(picture));
        let ratio = if h > 0.0 { w / h } else { 0.0 };
        self.open_form(Size { before, ratio }, controls, cx);
    }

    /// What a right click on an object offers.
    pub(crate) fn object_items(&self) -> Vec<Item> {
        let Some(state) = self.object_state() else {
            return Vec::new();
        };
        let mut out: Vec<Item> = Vec::new();
        if state.sort == ObjectSort::Chart && state.count == 1 {
            out.push(Some(("Change the chart…", |v, cx| v.open_chart(cx))));
            out.push(None);
        }
        out.push(Some(("Cut", |v, cx| v.cut(cx))));
        out.push(Some(("Copy", |v, cx| v.copy(cx))));
        out.push(Some(("Paste", |v, cx| v.paste(cx))));
        out.push(Some(("Duplicate", |v, cx| {
            v.duplicate_objects(cx);
        })));
        out.push(None);
        if state.count == 1 && state.takes_text {
            out.push(Some(("Edit text", |v, cx| v.write_in_object(cx))));
        }
        if state.can_group {
            out.push(Some(("Group", |v, cx| v.group_objects(cx))));
        }
        if state.can_ungroup {
            out.push(Some(("Ungroup", |v, cx| v.ungroup_objects(cx))));
        }
        match self.link() {
            None if state.sort != ObjectSort::Chart => {
                out.push(Some(("Link…", |v, cx| v.ask_link(cx))));
            }
            None => {}
            Some(_) => {
                out.push(Some(("Open the link", |v, cx| v.open_link(cx))));
                out.push(Some(("Edit the link…", |v, cx| v.ask_link(cx))));
                out.push(Some(("Remove the link", |v, cx| v.remove_link(cx))));
            }
        }
        if out.last().is_some_and(Option::is_some) {
            out.push(None);
        }
        out.push(Some(("Bring forward", |v, cx| {
            v.order_objects(ObjectOrder::Forward, cx)
        })));
        out.push(Some(("Bring to front", |v, cx| {
            v.order_objects(ObjectOrder::ToFront, cx)
        })));
        out.push(Some(("Send backward", |v, cx| {
            v.order_objects(ObjectOrder::Backward, cx)
        })));
        out.push(Some(("Send to back", |v, cx| {
            v.order_objects(ObjectOrder::ToBack, cx)
        })));
        out.push(None);
        if state.sort != ObjectSort::Chart {
            out.push(Some(("Size and rotation…", |v, cx| {
                v.ask_object_size(cx)
            })));
        }
        out.push(Some(("Alt text…", |v, cx| v.ask_alt_text(cx))));
        out.push(None);
        out.push(Some(("Delete", |v, cx| v.delete_drawing(cx))));
        out
    }

    /// Puts the caret in the text of the selected object.
    pub fn write_in_object(&mut self, cx: &mut Context<Self>) {
        if let [one] = self.chosen()[..] {
            self.start_typing(one, None);
        }
        self.done(cx);
    }

    /// Makes one object of the selected ones.
    pub fn group_objects(&mut self, cx: &mut Context<Self>) {
        self.change_objects("Group", cx, |e| e.group());
    }

    pub fn ungroup_objects(&mut self, cx: &mut Context<Self>) {
        self.change_objects("Ungroup", cx, |e| e.ungroup());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_taken_in_the_usual_units() {
        assert_eq!(inches("2.5"), Some(2.5));
        assert_eq!(inches(" 2,5\" "), Some(2.5));
        assert_eq!(inches("5.08 cm"), Some(2.0));
        assert_eq!(inches("254mm"), Some(10.0));
        assert_eq!(inches("144 pt"), Some(2.0));
        assert_eq!((inches("wide"), inches("")), (None, None));
        assert_eq!(
            (shown(2.5), shown(2.0), shown(0.0)),
            ("2.5".into(), "2".into(), "0".into())
        );
    }
}
