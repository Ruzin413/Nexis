//! How footnotes and endnotes are numbered.

use super::{NoteKind, NumFormat, format_number};

/// Where the numbers begin again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum NoteRestart {
    #[default]
    Never,
    Section,
    /// Kept for the file. Pages are not known here: counted as `Never`.
    Page,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NoteNumbers {
    pub format: NumFormat,
    pub start: u32,
    pub restart: NoteRestart,
}

impl NoteNumbers {
    /// As Word has them when a file says nothing.
    pub fn usual(kind: NoteKind) -> Self {
        NoteNumbers {
            format: match kind {
                NoteKind::Footnote => NumFormat::Decimal,
                NoteKind::Endnote => NumFormat::LowerRoman,
            },
            start: 1,
            restart: NoteRestart::Never,
        }
    }

    pub fn is_valid(&self) -> bool {
        (1..=16383).contains(&self.start)
    }

    /// What the `n`-th note shows, from 1.
    pub fn label(&self, n: u32) -> String {
        let n = n.saturating_add(self.start.saturating_sub(1));
        format_number(n, &self.format)
    }
}

/// The numbers of both kinds, in the whole document.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NoteSetup {
    pub footnotes: NoteNumbers,
    pub endnotes: NoteNumbers,
}

impl Default for NoteSetup {
    fn default() -> Self {
        NoteSetup {
            footnotes: NoteNumbers::usual(NoteKind::Footnote),
            endnotes: NoteNumbers::usual(NoteKind::Endnote),
        }
    }
}

impl NoteSetup {
    pub fn of(&self, kind: NoteKind) -> &NoteNumbers {
        match kind {
            NoteKind::Footnote => &self.footnotes,
            NoteKind::Endnote => &self.endnotes,
        }
    }

    pub fn of_mut(&mut self, kind: NoteKind) -> &mut NoteNumbers {
        match kind {
            NoteKind::Footnote => &mut self.footnotes,
            NoteKind::Endnote => &mut self.endnotes,
        }
    }
}
