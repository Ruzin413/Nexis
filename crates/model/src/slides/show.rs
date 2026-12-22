//! How a presentation is shown: the set up of the show and custom shows,
//! which are lists of some of its slides.

use super::*;

/// The most custom shows, and slides in one of them.
pub const MAX_SHOWS: usize = 1_000;
pub const MAX_SHOW_SLIDES: usize = 20_000;

/// Some slides in an order of their own; one may come more than once.
/// Slides that are no longer there are passed over, so that undo brings
/// them back.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CustomShow {
    pub id: u32,
    pub name: String,
    pub slides: Vec<SlideId>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ShowKind {
    /// The whole screen, for somebody who speaks.
    #[default]
    Speaker,
    /// A window, for somebody who reads.
    Window,
    /// The whole screen, going on by itself over and over.
    Kiosk,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ShowRange {
    #[default]
    All,
    /// The first and the last slide, counted from 1.
    Slides(u32, u32),
    /// The custom show with this id.
    Custom(u32),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShowSettings {
    pub kind: ShowKind,
    pub range: ShowRange,
    /// Begins again at the end, until Esc.
    pub again: bool,
    pub narration: bool,
    pub animation: bool,
    /// Goes on by itself where the slides have a time.
    pub timings: bool,
    /// The color of the pen in the show.
    pub pen: Color,
    pub shows: Vec<CustomShow>,
}

impl Default for ShowSettings {
    fn default() -> Self {
        ShowSettings {
            kind: ShowKind::default(),
            range: ShowRange::default(),
            again: false,
            narration: true,
            animation: true,
            timings: true,
            pen: Color::Rgb(0xFF0000),
            shows: Vec::new(),
        }
    }
}

impl ShowSettings {
    pub(crate) fn check(&self) -> Result<(), SlideError> {
        if self.shows.len() > MAX_SHOWS {
            return Err(SlideError::BadIndex(self.shows.len()));
        }
        for (i, s) in self.shows.iter().enumerate() {
            if self.shows[..i].iter().any(|o| o.id == s.id) || s.slides.len() > MAX_SHOW_SLIDES {
                return Err(SlideError::BadIndex(i));
            }
            if let Some(c) = s.name.chars().find(|c| !slide_char(*c) || *c == '\n') {
                return Err(SlideError::BadChar(c));
            }
        }
        Ok(())
    }

    pub fn show(&self, id: u32) -> Option<&CustomShow> {
        self.shows.iter().find(|s| s.id == id)
    }

    /// An id no custom show has.
    pub fn free_id(&self) -> u32 {
        let used = |id: &u32| self.shows.iter().any(|s| s.id == *id);
        (0..=self.shows.len() as u32)
            .find(|id| !used(id))
            .unwrap_or(0)
    }
}

impl Presentation {
    /// The slides a show steps through, by index, in order: those set up
    /// that are not hidden. A custom show shows also the hidden ones in it.
    pub fn show_order(&self, range: ShowRange) -> Vec<usize> {
        let seen = |i: &usize| self.slide(self.order[*i]).is_some_and(|s| !s.hidden);
        match range {
            ShowRange::Custom(id) if self.show.show(id).is_some() => {
                let places = self.order.iter().enumerate();
                let places: HashMap<SlideId, usize> = places.map(|(i, id)| (*id, i)).collect();
                let slides = self.show.show(id).map(|s| s.slides.as_slice());
                let slides = slides.unwrap_or_default().iter();
                slides.filter_map(|id| places.get(id).copied()).collect()
            }
            ShowRange::Slides(first, last) => {
                let first = first.max(1) as usize - 1;
                let end = (last as usize).min(self.order.len());
                (first..end.max(first)).filter(seen).collect()
            }
            _ => (0..self.order.len()).filter(seen).collect(),
        }
    }
}
