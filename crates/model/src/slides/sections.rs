//! Making the named runs of slides.

use super::{CommentId, Section};

impl Section {
    /// A section of `len` slides with an id of its own.
    pub fn new(name: &str, len: usize) -> Section {
        let v = CommentId::random().0;
        let part = |shift: u32, digits: u32| (v >> shift) & ((1 << (digits * 4)) - 1);
        let (a, b, c) = (part(96, 8), part(80, 4), part(64, 4));
        let (d, e) = (part(48, 4), part(0, 12));
        Section {
            name: name.into(),
            id: format!("{{{a:08X}-{b:04X}-{c:04X}-{d:04X}-{e:012X}}}"),
            len,
        }
    }

    pub(crate) fn with_len(&self, len: usize) -> Section {
        Section {
            len,
            ..self.clone()
        }
    }
}
