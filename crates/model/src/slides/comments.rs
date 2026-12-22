//! Review comments on slides: a remark at a place on the slide, the replies
//! to it, and whether it is resolved.

use std::hash::{BuildHasher, Hasher, RandomState};

use super::*;

/// The most comments a slide takes from a file, and replies a comment.
pub const MAX_COMMENTS: usize = 10_000;

/// Unique among all presentations, as the GUID in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CommentId(pub u128);

impl CommentId {
    /// An id nothing else has.
    pub fn random() -> Self {
        // Each `RandomState` has other keys, seeded by the system.
        let half = || u128::from(RandomState::new().build_hasher().finish());
        // The marks of a random GUID, which readers may look for.
        let v = (half() << 64 | half()) & !(0xF << 76) & !(0x3 << 62);
        CommentId(v | 0x4 << 76 | 0x2 << 62)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct CommentAuthor {
    pub name: String,
    pub initials: String,
    /// The account and its service in the file, both empty for a plain name.
    pub user: String,
    pub provider: String,
}

impl CommentAuthor {
    /// Somebody known by name alone.
    pub fn new(name: &str) -> Self {
        let words = name.split_whitespace();
        let initials = words.filter_map(|w| w.chars().next()).take(3);
        CommentAuthor {
            name: name.into(),
            initials: initials.flat_map(char::to_uppercase).collect(),
            ..Self::default()
        }
    }
}

/// What one person wrote at one time.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Remark {
    pub id: CommentId,
    pub author: Arc<CommentAuthor>,
    /// Milliseconds since 1970, UTC.
    pub created: i64,
    /// Plain text, one paragraph per line.
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Comment {
    pub first: Remark,
    /// Where its mark is on the slide: x and y.
    pub at: (Emu, Emu),
    pub resolved: bool,
    pub replies: Vec<Remark>,
}

impl Comment {
    pub fn id(&self) -> CommentId {
        self.first.id
    }

    pub fn remarks(&self) -> impl Iterator<Item = &Remark> {
        std::iter::once(&self.first).chain(&self.replies)
    }

    pub fn remarks_mut(&mut self) -> impl Iterator<Item = &mut Remark> {
        std::iter::once(&mut self.first).chain(&mut self.replies)
    }
}

impl Slide {
    pub fn comment(&self, id: CommentId) -> Option<&Comment> {
        self.comments.iter().find(|c| c.id() == id)
    }
}

impl Presentation {
    /// Every comment with its slide, in the order of the slides.
    pub fn comments(&self) -> impl Iterator<Item = (SlideId, &Comment)> {
        let slides = self.slide_ids().iter();
        slides.flat_map(|id| {
            let comments = self.slide(*id).map(|s| s.comments.as_slice());
            comments.unwrap_or_default().iter().map(|c| (*id, c))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_differ_and_are_random_guids() {
        let ids: std::collections::HashSet<_> = (0..1000).map(|_| CommentId::random()).collect();
        assert_eq!(ids.len(), 1000);
        for CommentId(v) in ids {
            // xxxxxxxx-xxxx-4xxx-[89AB]xxx-xxxxxxxxxxxx
            assert_eq!(v >> 76 & 0xF, 4);
            assert_eq!(v >> 62 & 3, 2);
        }
    }

    #[test]
    fn initials_of_names() {
        for (name, want) in [
            ("Asha Rai", "AR"),
            ("asha", "A"),
            ("  Maria del Carmen Ruiz ", "MDC"),
            ("", ""),
            ("आशा राई", "आर"),
        ] {
            assert_eq!(CommentAuthor::new(name).initials, want);
        }
    }
}
