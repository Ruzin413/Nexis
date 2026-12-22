//! Fields in slide text, worked out while drawing, and the editor's
//! commands for the date, footer and slide number.

use std::sync::atomic::{AtomicI32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use ed_model::doc::{Inline, Opaque, RichText};
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{Clock, Footers, SlideError, SlideField, SlideId};
use ed_text::Shaper;

use crate::editor::SlideEditor;

const UNKNOWN: i32 = i32::MIN;

/// Seconds the local time is ahead of UTC.
static AHEAD: AtomicI32 = AtomicI32::new(UNKNOWN);

/// Tells how far the local time is ahead of UTC, which the standard library
/// does not know. Until then dates show as the file has them.
pub fn set_local_offset(seconds: i32) {
    AHEAD.store(seconds, Ordering::Relaxed);
}

/// Seconds the local time is ahead of UTC; 0 when it is not known.
pub fn local_offset() -> i64 {
    match AHEAD.load(Ordering::Relaxed) {
        UNKNOWN => 0,
        ahead => i64::from(ahead),
    }
}

/// The local time, once its offset is known.
pub fn now() -> Option<Clock> {
    let ahead = AHEAD.load(Ordering::Relaxed);
    if ahead == UNKNOWN {
        return None;
    }
    let utc = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some(Clock::from_unix(
        i64::try_from(utc).ok()? + i64::from(ahead),
    ))
}

/// What a field shows on the slide with this number at this moment; 0 is a
/// page that has none.
pub(crate) fn shown(o: &Opaque, number: usize, now: Option<Clock>) -> String {
    match (SlideField::of(o), now) {
        (Some(SlideField::Number), _) if number == 0 => "‹#›".into(),
        (Some(SlideField::Number), _) => number.to_string(),
        (Some(SlideField::Date(d)), Some(now)) => d.show(&now),
        _ => o.text.clone(),
    }
}

impl<S: Shaper> SlideEditor<S> {
    /// The date, footer and number of the shown slide.
    pub fn footers(&self) -> Footers {
        self.current_slide()
            .and_then(|id| self.presentation().slide(id))
            .map(|s| s.footers())
            .unwrap_or_default()
    }

    /// Gives the shown slide this date, footer and number.
    pub fn set_footers(&mut self, f: &Footers) -> Result<(), SlideError> {
        let Some(id) = self.current_slide() else {
            return Ok(());
        };
        let ops = self.deck.pres.footer_ops(id, f)?;
        self.edit_footers(ops)
    }

    /// Gives them to all slides, without title slides when `not_title`.
    pub fn set_all_footers(&mut self, f: &Footers, not_title: bool) -> Result<(), SlideError> {
        let ops = self.deck.pres.footer_ops_for_all(f, not_title)?;
        self.edit_footers(ops)
    }

    fn edit_footers(&mut self, ops: Vec<SlideOp>) -> Result<(), SlideError> {
        if ops.is_empty() {
            return Ok(());
        }
        self.end_text();
        self.end_merge();
        // The selected shapes may be the ones that go.
        self.edit("Header & Footer", None, ops, |_, v| crate::View {
            slide: v.slide,
            ..crate::View::default()
        })
    }

    /// A field at the caret, over the selected text. `false` when no text is
    /// being edited.
    pub fn insert_field(&mut self, field: SlideField) -> Result<bool, SlideError> {
        if self.editing_text().is_none() {
            return Ok(false);
        }
        let text = match (field, now()) {
            (SlideField::Number, _) => (self.current() + 1).to_string(),
            (SlideField::Date(d), Some(now)) => d.show(&now),
            (SlideField::Date(_), None) => String::new(),
        };
        self.insert_inline("Insert field", field.object(&text))?;
        Ok(true)
    }

    /// The footers a new slide after `before` starts with: that slide's own.
    pub(crate) fn footers_after(&self, before: Option<SlideId>) -> Footers {
        let pres = self.presentation();
        // After a title slide without footers, those of the next slide.
        let from = before.filter(|id| !(pres.no_title_footers && pres.is_title_slide(*id)));
        let from = from.or_else(|| {
            let mut ids = pres.slide_ids().iter().copied();
            ids.find(|id| !pres.is_title_slide(*id))
        });
        from.and_then(|id| pres.slide(id))
            .map(|s| s.footers())
            .unwrap_or_default()
    }
}

/// Text holding one object, formatted like the text around it.
pub(crate) fn one_object(o: Inline, format: ed_model::doc::CharFormat) -> RichText {
    let mut t = RichText::default();
    t.push_object(o, format);
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::slides::DateField;

    #[test]
    fn fields_show_the_number_and_the_day() {
        let opaque = |f: SlideField| match f.object("old") {
            Inline::Opaque(o) => o,
            _ => unreachable!(),
        };
        let now = Some(Clock::from_unix(951_827_696));
        assert_eq!(shown(&opaque(SlideField::Number), 7, now), "7");
        assert_eq!(shown(&opaque(SlideField::Number), 0, now), "‹#›");
        let date = opaque(SlideField::Date(DateField::new(4, false)));
        assert_eq!(shown(&date, 7, now), "February 29, 2000");
        assert_eq!(shown(&date, 7, None), "old");
    }
}
