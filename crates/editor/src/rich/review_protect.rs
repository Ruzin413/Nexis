//! Protected documents: which edits still go through.

use ed_model::doc::{Allowed, DocError, Protection};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::DocEditor;

/// What an edit is, for a document that allows only some.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Kind {
    #[default]
    Any,
    Comment,
    Form,
}

impl<S: Shaper> DocEditor<S> {
    /// The protection in force.
    pub fn protection(&self) -> Option<&Protection> {
        let p = self.core.doc.protection.as_ref();
        p.filter(|p| p.enforced)
    }

    /// Allows only some edits from now on. This is no undo step: undo must
    /// not end it.
    pub fn protect(&mut self, allowed: Allowed, password: &str) {
        self.history.end_merge();
        self.core.composition = None;
        if allowed == Allowed::Tracked {
            self.set_tracking(true);
        }
        self.core.doc.protection = Some(Protection::new(allowed, password));
        self.refused = false;
        self.changes += 1;
        self.mark_unsaved();
    }

    /// Ends the protection. False when the password is wrong.
    pub fn unprotect(&mut self, password: &str) -> bool {
        match self.protection() {
            Some(p) if !p.opens(password) => return false,
            Some(_) => {}
            None => return true,
        }
        self.core.doc.protection = None;
        self.refused = false;
        self.changes += 1;
        self.mark_unsaved();
        true
    }

    /// Whether an edit was refused since this was last asked.
    pub fn take_refused(&mut self) -> bool {
        std::mem::take(&mut self.refused)
    }

    /// Whether the text itself can be changed.
    pub fn can_edit(&self) -> bool {
        self.allows(Kind::Any)
    }

    /// Whether changes can be accepted, rejected or made without a mark.
    pub fn can_settle(&self) -> bool {
        self.protection().is_none()
    }

    fn allows(&self, kind: Kind) -> bool {
        if self.page_view() == super::PageView::Read {
            return false;
        }
        match self.protection().map(|p| p.allowed) {
            None | Some(Allowed::Tracked) => true,
            Some(Allowed::Comments) => kind == Kind::Comment,
            Some(Allowed::Forms) => kind == Kind::Form,
            Some(Allowed::Nothing) => false,
        }
    }

    /// Asked before every edit.
    pub(crate) fn check_protection(&mut self) -> Result<(), DocError> {
        let kind = std::mem::take(&mut self.edit_kind);
        if self.allows(kind) {
            return Ok(());
        }
        self.refused = true;
        Err(DocError::Protected)
    }

    /// Like [`DocEditor::apply_ops`], for an edit that a protected document
    /// may allow.
    pub(crate) fn apply_as(
        &mut self,
        kind: Kind,
        label: &str,
        ops: Vec<DocOp>,
    ) -> Result<(), DocError> {
        self.edit_kind = kind;
        let r = self.apply_ops(label, ops);
        self.edit_kind = Kind::Any;
        r
    }

    /// Whether settling changes goes through; notes it when not.
    pub(crate) fn check_settle(&mut self) -> bool {
        let can = self.can_settle();
        self.refused |= !can;
        can
    }
}
