//! The look of the selected objects: fill, outline and shadow, in colors of
//! the theme or any other.

use ed_model::doc::{Color, Emu};
use ed_model::slides::{Fill, Outline, Shadow, ShadowSetting, Shape, ShapeKind, TextAnchor};
use gpui::Context;

use crate::objects::{MediaMap, kind_of, shape_of};
use crate::view::SheetView;

fn solid(color: Option<Color>) -> Option<Fill> {
    Some(color.map_or(Fill::None, Fill::Solid))
}

impl SheetView {
    /// Changes every shape and picture among the selected objects, those in
    /// groups too, as one undo step.
    fn restyle(&mut self, label: &str, cx: &mut Context<Self>, f: impl Fn(&mut Shape)) {
        if !self.finish_edit(cx) {
            return;
        }
        let chosen = self.chosen();
        let theme = self.book.object_theme();
        let mut list = self.book.drawings(self.sheet).to_vec();
        let mut changed = false;
        for i in &chosen {
            let d = &mut list[*i];
            let mut media = MediaMap::new();
            let old = shape_of(d, &theme, &mut media);
            let mut new = old.clone();
            new.visit_mut(&mut |s| {
                if matches!(s.kind, ShapeKind::Auto(_) | ShapeKind::Picture(_)) {
                    f(s);
                }
            });
            if new == old {
                continue;
            }
            match kind_of(&new, Some(&d.kind), &theme, &media) {
                Ok(kind) => d.kind = kind,
                Err(e) => {
                    self.message = Some(e);
                    return self.done(cx);
                }
            }
            changed = true;
        }
        if changed {
            self.change_drawings(label, list, cx);
            self.choose(chosen);
        }
        self.done(cx);
    }

    fn change_outline(&mut self, label: &str, cx: &mut Context<Self>, f: impl Fn(&mut Outline)) {
        self.restyle(label, cx, |s| f(s.outline.get_or_insert_default()));
    }

    /// `None` is no fill.
    pub fn fill_objects(&mut self, color: Option<Color>, cx: &mut Context<Self>) {
        let fill = solid(color);
        self.restyle("Fill", cx, |s| {
            s.fill.clone_from(&fill);
            s.fill_detail = None;
        });
    }

    /// `None` is no outline.
    pub fn outline_objects(&mut self, color: Option<Color>, cx: &mut Context<Self>) {
        let fill = solid(color);
        self.change_outline("Outline", cx, |o| {
            o.fill.clone_from(&fill);
            // A width of zero would hide the color.
            if o.width == Some(0) {
                o.width = None;
            }
        });
    }

    pub fn weigh_outline(&mut self, width: Emu, cx: &mut Context<Self>) {
        self.change_outline("Outline width", cx, |o| o.width = Some(width));
    }

    /// `dash` is a name of the file format, such as `solid` or `sysDot`.
    pub fn dash_outline(&mut self, dash: &str, cx: &mut Context<Self>) {
        self.change_outline("Dashes", cx, |o| o.dash = Some(dash.to_owned()));
    }

    /// Where the text stands in the shapes.
    pub fn anchor_text(&mut self, anchor: TextAnchor, cx: &mut Context<Self>) {
        self.restyle("Alignment", cx, |s| {
            if let ShapeKind::Auto(a) = &mut s.kind
                && let Some(text) = &mut a.text
            {
                text.props.anchor = Some(anchor);
            }
        });
    }

    pub fn shade_objects(&mut self, shadow: bool, cx: &mut Context<Self>) {
        let setting = match shadow {
            true => ShadowSetting::On(Shadow::default()),
            false => ShadowSetting::Off,
        };
        self.restyle("Shadow", cx, |s| s.shadow = Some(setting.clone()));
    }
}
