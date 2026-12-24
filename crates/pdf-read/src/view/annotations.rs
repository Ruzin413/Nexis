//! Annotations and form fields, drawn over the page.

use super::*;
use crate::annotations::{HIDDEN, NO_VIEW};

impl Drawer<'_> {
    pub(super) fn draw_annotations(&mut self, page: &Page, base: Matrix) -> Result<(), Stop> {
        let document = self.document;
        for (_, dict) in document.annotation_dicts(&page.dict) {
            let get = |key: &str| document.lookup(&dict, key).unwrap_or(Object::Null);
            let subtype = get("Subtype");
            let flags = get("F").as_int().unwrap_or(0);
            // The frame around a link is no part of the page.
            let is_frame = self.texts.is_some() && subtype.is_name("Link");
            let is_hidden = is_frame
                || flags & (HIDDEN | NO_VIEW) != 0
                || subtype.is_name("Popup")
                || dict.get("OC").is_some_and(|layer| self.is_off(layer));
            let Some(rect) = document.rect(&get("Rect")).filter(|_| !is_hidden) else {
                continue;
            };
            let own = match get("AP") {
                Object::Dict(looks) => document.lookup(&looks, "N").unwrap_or(Object::Null),
                _ => Object::Null,
            };
            // One look for each state, such as checked or not.
            let own = match own {
                Object::Dict(states) => {
                    let state = get("AS");
                    let state = state.as_name().and_then(|state| states.get_bytes(state));
                    let state = state.and_then(|state| document.resolve(state).ok());
                    if state.is_none() {
                        continue;
                    }
                    state.unwrap_or(Object::Null)
                }
                other => other,
            };
            let stream = match own {
                Object::Stream(stream) => Some(stream),
                _ => document.appearance(&dict),
            };
            let Some(stream) = stream else { continue };
            let Some(content) = self.decode(&stream)? else {
                continue;
            };
            let form = self.form(&stream.dict, content);
            let Some(bounds) = &form.bounds else { continue };

            // The box of the form, as its matrix leaves it, goes to the place
            // of the annotation (12.5.5).
            let corners = rect_path(bounds).map(|seg| seg.map(form.matrix));
            let from = crate::path::bounds(&corners);
            let scale = |to: f64, from: f64| if from > 0.0 { to / from } else { 1.0 };
            let sx = scale(rect.width(), from.width());
            let sy = scale(rect.height(), from.height());
            let (x, y) = (rect.x0 - from.x0 * sx, rect.y0 - from.y0 * sy);
            let page_rect = &self.page_rect;
            self.state = State::new(
                multiply([sx, 0.0, 0.0, sy, x, y], base),
                page_rect.width(),
                page_rect.height(),
            );
            self.saved.clear();
            self.marked.clear();
            self.path.clear();
            // Text stays readable below a highlight, whatever its look says.
            if subtype.is_name("Highlight") {
                self.state.blend = Blend::Multiply;
            }
            let resources = Rc::new(PageResources::new(page.resources.clone()));
            self.blended(|this| this.draw_form(&form, &resources))?;
        }
        Ok(())
    }
}
