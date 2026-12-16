//! Editing commands the chrome sends to whichever editor is shown. Editor
//! views handle them; the shell dispatches them from its buttons.

gpui::actions!(
    editor,
    [Undo, Redo, Cut, Copy, Paste, Bold, Italic, Percent, AutoSum]
);

/// What the title strip, ribbon and status bar show about an editor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditState {
    pub can_undo: bool,
    pub can_redo: bool,
    /// Cut and Copy have something to take.
    pub has_selection: bool,
    /// Shown in the status bar when known.
    pub words: Option<usize>,
}
