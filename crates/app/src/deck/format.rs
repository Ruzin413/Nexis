//! The Format pane: fill, line, shadow, size, position and text box of the
//! selected shapes. What is typed shows on the slide at once.

use ed_model::doc::{Color, Emu};
use ed_model::slides::{Autofit, OPAQUE, Shadow, ShapeId, SlideId, TextAnchor};
use ed_shapes::EndKind;
use ed_slides::select_format::{Inside, ShapeChange as C, ShapeNumbers};
use ed_ui::color_picker::Colors;
use ed_ui::colors::Paint;
use ed_ui::controls::muted;
use ed_ui::dialog::{Dialog, Form, Input, Row};
use ed_ui::pane::{self, Pane};
use ed_ui::theme::{self, rgb};
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, Subscription, WeakEntity, Window,
    div, prelude::*, px as gpx,
};

use super::{EMU_PER_POINT, SlidesView};
use crate::view::{doc_color, doc_paint};

const PANE: &str = "slide-format";

const INSIDES: [&str; 3] = ["None", "One color", "Gradient"];
/// Where a gradient goes, in degrees; the last one from the middle.
const WAYS: [(&str, Option<i32>); 9] = [
    ("Down", Some(90)),
    ("Up", Some(270)),
    ("To the right", Some(0)),
    ("To the left", Some(180)),
    ("Right and down", Some(45)),
    ("Left and down", Some(135)),
    ("Left and up", Some(225)),
    ("Right and up", Some(315)),
    ("From the middle", None),
];
const DASHES: [(&str, &str); 8] = [
    ("Solid", "solid"),
    ("Round dots", "sysDot"),
    ("Square dots", "sysDash"),
    ("Dashes", "dash"),
    ("Dash and dot", "dashDot"),
    ("Long dashes", "lgDash"),
    ("Long dash and dot", "lgDashDot"),
    ("Long dash, two dots", "lgDashDotDot"),
];
const ENDS: [(&str, EndKind); 6] = [
    ("None", EndKind::None),
    ("Arrow", EndKind::Triangle),
    ("Open arrow", EndKind::Open),
    ("Narrow arrow", EndKind::Stealth),
    ("Diamond", EndKind::Diamond),
    ("Oval", EndKind::Oval),
];
const ANCHORS: [(&str, TextAnchor); 3] = [
    ("Top", TextAnchor::Top),
    ("Middle", TextAnchor::Middle),
    ("Bottom", TextAnchor::Bottom),
];
const TURNS: [(&str, &str); 3] = [
    ("Horizontal", "horz"),
    ("Turned 90°", "vert"),
    ("Turned 270°", "vert270"),
];
const FITS: [&str; 3] = ["Leave as it is", "Shrink text", "Resize shape"];
/// Points. 169 inches, the most PowerPoint takes.
const MOST: f64 = 12_168.0;

fn emu(points: f64) -> Emu {
    (points * f64::from(EMU_PER_POINT)).round() as Emu
}

fn points(v: Emu) -> f64 {
    v as f64 / f64::from(EMU_PER_POINT)
}

/// Opacity in 1000ths of a percent as transparency in percent.
fn seen_through(alpha: u32) -> f64 {
    100.0 - f64::from(alpha.min(OPAQUE)) / 1000.0
}

fn opacity(percent: f64) -> u32 {
    ((100.0 - percent.clamp(0.0, 100.0)) * 1000.0).round() as u32
}

fn way(angle: Option<i32>) -> Option<usize> {
    let degrees = angle.map(|a| (a.rem_euclid(21_600_000) + 30_000) / 60_000 % 360);
    WAYS.iter().position(|w| w.1 == degrees)
}

struct Theme([u32; 12]);

impl Theme {
    fn color(&self, id: &'static str, now: Option<&Color>, clear: Option<&'static str>) -> Input {
        let colors = Colors::new(self.0, now.map_or(Paint::Clear, doc_paint));
        Input::color(
            id,
            match clear {
                Some(words) => colors.clear(words),
                None => colors,
            },
        )
    }
}

fn percent(id: &'static str, now: f64) -> Input {
    Input::number(id, now).range(0.0, 100.0).step(1.0)
}

fn is(id: &'static str, choice: usize) -> impl Fn(&Form) -> bool {
    move |f| f.chosen(id) == Some(choice)
}

fn fill_rows(n: &ShapeNumbers, theme: &Theme, view: &Entity<SlidesView>) -> Vec<Row> {
    let white = Color::Rgb(0xFF_FFFF);
    let accent = doc_color(Paint::Theme { slot: 4, tint: 0 });
    let (kind, first, second, angle, alpha) = match &n.inside {
        Inside::None => (Some(0), None, None, None, OPAQUE),
        Inside::Plain(c, alpha) => (Some(1), Some(c), None, None, *alpha),
        Inside::Gradient(a, b, angle) => (Some(2), Some(a), Some(b), Some(*angle), OPAQUE),
        Inside::Picture { alpha, .. } => (None, None, None, None, *alpha),
        Inside::Other => (None, None, None, None, OPAQUE),
    };
    let picture = matches!(n.inside, Inside::Picture { .. });
    let view = view.clone();
    let mut rows = vec![
        Row::new("Fill", Input::pick("inside", INSIDES, kind)),
        Row::new(
            "Color",
            theme.color("color", first.or(accent.as_ref()), None),
        )
        .when(|f| matches!(f.chosen("inside"), Some(1 | 2))),
        Row::new("To color", theme.color("to", second.or(Some(&white)), None))
            .when(is("inside", 2)),
        Row::new(
            "Direction",
            Input::pick(
                "way",
                WAYS.map(|w| w.0),
                way(angle.unwrap_or(Some(5_400_000))),
            ),
        )
        .when(is("inside", 2)),
        Row::new("Transparency %", percent("alpha", seen_through(alpha))).when(move |f| {
            f.chosen("inside") == Some(1) || picture && f.chosen("inside").is_none()
        }),
        Row::wide(Input::button(
            "picture",
            "Picture from a File…",
            move |_, w, cx| {
                view.update(cx, |v, cx| {
                    v.command(ed_ui::actions::SlideCommand::FillPicture, w, cx);
                });
            },
        )),
    ];
    if picture {
        rows.push(Row::note("A picture fills the shape."));
    }
    rows
}

fn line_rows(n: &ShapeNumbers, theme: &Theme) -> Vec<Row> {
    let dash = DASHES.iter().position(|d| d.1 == n.dash);
    let end = |kind| ENDS.iter().position(|e| e.1 == kind);
    let ends = |id, kind| Input::pick(id, ENDS.map(|e| e.0), end(kind));
    let mut rows = vec![
        Row::new(
            "Color",
            theme.color("line", n.line.as_ref(), Some("No outline")),
        ),
        Row::new(
            "Width",
            Input::points("thick", points(n.line_width))
                .range(0.0, 1584.0)
                .step(0.25),
        ),
        Row::new("Dashes", Input::pick("dash", DASHES.map(|d| d.0), dash)),
    ];
    if n.open {
        rows.push(Row::new("Beginning", ends("start", n.ends.start.kind)));
        rows.push(Row::new("End", ends("end", n.ends.end.kind)));
    }
    rows
}

fn shadow_rows(n: &ShapeNumbers, theme: &Theme) -> Vec<Row> {
    let s = n.shadow.clone().unwrap_or_default();
    let on = |f: &Form| f.is_on("shadow");
    let length = |id, v| Input::points(id, points(v)).range(0.0, 200.0).step(1.0);
    vec![
        Row::wide(Input::check("shadow", "Shadow", n.shadow.is_some())),
        Row::new("Color", theme.color("dark", Some(&s.color), None)).when(on),
        Row::new("Transparency %", percent("dim", seen_through(s.alpha))).when(on),
        Row::new("Blur", length("blur", s.blur)).when(on),
        Row::new("Distance", length("far", s.distance)).when(on),
        Row::new(
            "Angle °",
            Input::number("falls", (f64::from(s.direction) / 60_000.0).round())
                .range(0.0, 359.0)
                .step(15.0),
        )
        .when(on),
    ]
}

fn place_rows(n: &ShapeNumbers) -> Vec<Row> {
    let Some(t) = n.frame else {
        return Vec::new();
    };
    let at = |id, v| Input::length(id, points(v)).range(-MOST, MOST);
    let long = |id, v| Input::length(id, points(v)).range(0.0, MOST);
    vec![
        Row::heading("Size"),
        Row::new("Width", long("width", t.width)),
        Row::new("Height", long("height", t.height)),
        Row::wide(Input::check(
            "ratio",
            "Keep the proportions",
            matches!(n.inside, Inside::Picture { .. }) || !n.drawn,
        )),
        Row::new(
            "Rotation °",
            Input::number("turn", (f64::from(t.rotation) / 600.0).round() / 100.0)
                .range(-3600.0, 3600.0)
                .step(1.0),
        ),
        Row::heading("Position on the slide"),
        Row::new("From the left", at("x", t.x)),
        Row::new("From the top", at("y", t.y)),
    ]
}

fn text_rows(n: &ShapeNumbers) -> Vec<Row> {
    let Some(b) = &n.body else {
        return vec![Row::note("There is no text in this one.")];
    };
    let anchor = ANCHORS.iter().position(|a| Some(a.1) == b.anchor);
    let turn = b.vertical.as_deref().unwrap_or("horz");
    let turn = TURNS.iter().position(|t| t.1 == turn);
    let fit = match b.autofit {
        Some(Autofit::Shrink { .. }) => 1,
        Some(Autofit::Resize) => 2,
        _ => 0,
    };
    let side = |id, v: Option<Emu>| Input::length(id, points(v.unwrap_or(0))).range(0.0, MOST);
    vec![
        Row::new("Place", Input::pick("anchor", ANCHORS.map(|a| a.0), anchor)),
        Row::new(
            "Direction",
            Input::pick("letters", TURNS.map(|t| t.0), turn),
        ),
        Row::new("Too much text", Input::pick("fit", FITS, fit)),
        Row::wide(Input::check(
            "wrap",
            "Wrap text in the shape",
            b.wrap != Some(false),
        )),
        Row::heading("Margins"),
        Row::new("Left", side("left", b.inset_left)),
        Row::new("Right", side("right", b.inset_right)),
        Row::new("Top", side("top", b.inset_top)),
        Row::new("Bottom", side("bottom", b.inset_bottom)),
        Row::heading("Columns"),
        Row::new(
            "Number",
            Input::number("columns", f64::from(b.columns.unwrap_or(1)))
                .range(1.0, 16.0)
                .step(1.0),
        ),
        Row::new("Space between", side("gap", b.column_gap)),
    ]
}

/// What a field that was changed says is to be done.
fn change(form: &mut Form, id: &str, n: &ShapeNumbers, cx: &mut Context<Form>) -> Option<C> {
    let color = |form: &Form, id: &str| doc_color(form.paint(id));
    let kind = |form: &Form, id: &str| Some(ENDS.get(form.chosen(id)?)?.1);
    Some(match id {
        "inside" | "color" | "to" | "way" => C::Inside(match form.chosen("inside")? {
            0 => Inside::None,
            1 => Inside::Plain(color(form, "color")?, opacity(form.number("alpha")?)),
            _ => {
                let angle = WAYS.get(form.chosen("way")?)?.1;
                Inside::Gradient(
                    color(form, "color")?,
                    color(form, "to")?,
                    angle.map(|a| a * 60_000),
                )
            }
        }),
        "alpha" => C::Opacity(opacity(form.number(id)?)),
        "line" => C::Line(color(form, id)),
        "thick" => C::LineWidth(emu(form.number(id)?)),
        "dash" => C::Dash(DASHES.get(form.chosen(id)?)?.1.into()),
        "start" | "end" => {
            let mut ends = n.ends;
            ends.start.kind = kind(form, "start")?;
            ends.end.kind = kind(form, "end")?;
            C::Ends(ends)
        }
        "shadow" if !form.is_on(id) => C::Shadow(None),
        "shadow" | "dark" | "dim" | "blur" | "far" | "falls" => C::Shadow(Some(Shadow {
            color: color(form, "dark")?,
            alpha: opacity(form.number("dim")?),
            blur: emu(form.number("blur")?),
            distance: emu(form.number("far")?),
            direction: (form.number("falls")? * 60_000.0).round() as i32,
        })),
        "width" | "height" => {
            let t = n.frame?;
            let (mut w, mut h) = (form.number("width")?, form.number("height")?);
            if form.is_on("ratio") && t.width > 0 && t.height > 0 {
                // From the size it had at first, so that it does not drift.
                let ratio = t.height as f64 / t.width as f64;
                if id == "width" {
                    h = w * ratio;
                    form.set_number("height", Some(h), cx);
                } else {
                    w = h / ratio;
                    form.set_number("width", Some(w), cx);
                }
            }
            C::Size(emu(w), emu(h))
        }
        "turn" => C::Rotation((form.number(id)? * 60_000.0).round() as i32),
        "x" => C::X(emu(form.number(id)?)),
        "y" => C::Y(emu(form.number(id)?)),
        "fit" => C::Autofit(match form.chosen(id)? {
            1 => Autofit::Shrink {
                font_scale: None,
                line_reduction: None,
            },
            2 => Autofit::Resize,
            _ => Autofit::None,
        }),
        "wrap" => C::Wrap(form.is_on(id)),
        "left" | "right" | "top" | "bottom" => C::Insets {
            left: emu(form.number("left")?),
            top: emu(form.number("top")?),
            right: emu(form.number("right")?),
            bottom: emu(form.number("bottom")?),
        },
        _ => return None,
    })
}

type Of = (u64, Option<SlideId>, Vec<ShapeId>);

struct FormatPane {
    view: WeakEntity<SlidesView>,
    focus: FocusHandle,
    form: Option<Entity<Form>>,
    /// The changes, the slide and the selection the numbers are of.
    of: Option<Of>,
    page: usize,
    _watch: Subscription,
}

impl Focusable for FormatPane {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.form {
            Some(form) => form.focus_handle(cx),
            None => self.focus.clone(),
        }
    }
}

fn of(v: &SlidesView) -> Of {
    let e = &v.editor;
    let chosen = e.selected_shapes().to_vec();
    (e.changes(), e.current_slide(), chosen)
}

impl FormatPane {
    fn new(view: &Entity<SlidesView>, page: usize, cx: &mut Context<Self>) -> Self {
        let _watch = cx.observe(view, |this: &mut Self, view, cx| {
            if this.of.as_ref() != Some(&of(view.read(cx))) {
                cx.notify();
            }
        });
        Self {
            view: view.downgrade(),
            focus: cx.focus_handle(),
            form: None,
            of: None,
            page,
            _watch,
        }
    }

    /// Makes the fields again when something else is selected, or when what
    /// is selected was changed in another way than by them.
    fn sync(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.view.upgrade() else {
            self.form = None;
            return;
        };
        let now = of(view.read(cx));
        if self.of.as_ref() == Some(&now) {
            return;
        }
        self.of = Some(now);
        if let Some(form) = &self.form {
            self.page = form.read(cx).seen_page();
        }
        self.form = view.read(cx).editor.shape_numbers().map(|n| {
            let colors = view.read(cx).theme_colors();
            self.fields(n, Theme(colors), &view, w, cx)
        });
    }

    fn fields(
        &self,
        n: ShapeNumbers,
        theme: Theme,
        view: &Entity<SlidesView>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Form> {
        let (pane, view) = (cx.entity().downgrade(), view.clone());
        let mut dialog = Dialog::new("Format");
        if n.drawn {
            dialog = dialog
                .page("Fill", fill_rows(&n, &theme, &view))
                .page("Line", line_rows(&n, &theme))
                .page("Shadow", shadow_rows(&n, &theme));
        }
        dialog
            .page("Size", place_rows(&n))
            .page("Text", text_rows(&n))
            .first_page(match n.drawn {
                true => self.page,
                false => self.page.saturating_sub(3),
            })
            .on_change(move |form, id, w, cx| {
                let done = change(form, id, &n, cx);
                view.update(cx, |v, cx| {
                    let e = &mut v.editor;
                    // Letters typed into a field are one step, choices are
                    // one each.
                    if form.number(id).is_none() {
                        e.end_merge();
                    }
                    let r = match (id, done) {
                        (_, Some(c)) => e.change_shape(id, &c),
                        ("anchor", _) => match form.chosen(id).and_then(|i| ANCHORS.get(i)) {
                            Some(a) => e.set_text_anchor(a.1),
                            None => Ok(()),
                        },
                        ("letters", _) => match form.chosen(id).and_then(|i| TURNS.get(i)) {
                            Some(t) => e.set_text_direction(t.1),
                            None => Ok(()),
                        },
                        ("columns" | "gap", _) => {
                            match (form.number("columns"), form.number("gap")) {
                                (Some(n), Some(gap)) => {
                                    e.set_text_columns(n.round() as u32, Some(emu(gap)))
                                }
                                _ => Ok(()),
                            }
                        }
                        _ => Ok(()),
                    };
                    let now = of(v);
                    // What the fields say is what the shape has now.
                    let _ = pane.update(cx, |p, _| p.of = Some(now));
                    v.report(r, w, cx);
                });
            })
            .docked(w, cx)
    }
}

impl Render for FormatPane {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync(w, cx);
        let body = div()
            .size_full()
            .track_focus(&self.focus)
            .text_size(gpx(13.))
            .text_color(rgb(theme::TEXT));
        match &self.form {
            Some(form) => body.child(form.clone()),
            None => body
                .px_3()
                .child(muted("Select a shape, a text or a picture on the slide.")),
        }
    }
}

impl SlidesView {
    /// The colors of the theme of the slide that is seen, as they show.
    pub(super) fn theme_colors(&self) -> [u32; 12] {
        let slide = self.editor.current_slide();
        let theme = slide.and_then(|s| self.editor.presentation().colors(s));
        theme.map_or(ed_ui::colors::OFFICE, |t| t.0.colors)
    }

    /// Opens the Format pane, at the numbers for size and place if `size`.
    /// The same button closes it.
    pub(super) fn toggle_format_pane(
        &mut self,
        size: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !size && pane::is_shown(PANE, w, cx) {
            return pane::hide(PANE, w, cx);
        }
        let this = cx.entity();
        // The pane reads the slide, which is being changed here.
        w.defer(cx, move |w, cx| {
            let view = cx.new(|cx| FormatPane::new(&this, if size { 3 } else { 0 }, cx));
            let page = this.focus_handle(cx);
            let pane = Pane::new(PANE, "Format", "paintbrush", view, cx);
            pane::show(pane.on_close(move |w, cx| w.focus(&page, cx)), w, cx);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparency_and_directions_are_as_people_say_them() {
        assert_eq!(seen_through(40_000), 60.0);
        assert_eq!(opacity(60.0), 40_000);
        assert_eq!(opacity(0.0), OPAQUE);
        assert_eq!(way(Some(5_400_000)), Some(0));
        assert_eq!(way(Some(-5_400_000)), Some(1));
        assert_eq!(way(None), Some(8));
        assert_eq!(way(Some(1_000_000)), None);
    }
}
