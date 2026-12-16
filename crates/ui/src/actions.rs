//! Editing commands the chrome sends to whichever editor is shown. Editor
//! views handle them; the shell dispatches them from its buttons.

gpui::actions!(
    editor,
    [Undo, Redo, Cut, Copy, Paste, Bold, Italic, Percent, AutoSum]
);

// File commands, answered by the shell wherever the focus is.
gpui::actions!(file, [Open, Save, SaveAs]);

/// Keys for the file commands. Call once at startup.
pub fn bind_file_keys(cx: &mut gpui::App) {
    use gpui::KeyBinding;
    cx.bind_keys([
        KeyBinding::new("ctrl-o", Open, None),
        KeyBinding::new("ctrl-s", Save, None),
        KeyBinding::new("ctrl-shift-s", SaveAs, None),
        KeyBinding::new("f12", SaveAs, None),
    ]);
}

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
