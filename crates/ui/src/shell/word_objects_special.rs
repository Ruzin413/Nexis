//! Files in a document and lines for signatures: how they come in, and what
//! can be done with the selected one.

use super::ribbon::{Button, Group};
use crate::actions::{ObjectKind, WordCommand, WordObjectCommand as O};

fn act(command: O) -> WordCommand {
    WordCommand::Object(command)
}

pub(super) fn signature_button() -> Button {
    Button::new("signature-line", "pen-line", "Signature Line")
        .letters("G")
        .help("A line with the name and title of the one who is to sign.")
        .does(act(O::Signature))
}

pub(super) fn screen_button() -> Button {
    Button::new("screenshot", "camera", "Screenshot")
        .letters("SC")
        .help("A picture of an open window, of the screen or of a part of it.")
        .does(act(O::Screen))
}

pub(super) fn object_button() -> Button {
    Button::new("insert-object", "paperclip", "Object")
        .letters("J")
        .help("Put a whole file into this document, such as a workbook or a PDF. It is shown as an icon, and a double click opens it.")
        .does(act(O::File))
}

/// The first group of the tab for the selected one.
pub(super) fn group(kind: ObjectKind) -> Group {
    match kind {
        ObjectKind::Signature => Group::new("signature", "Signature", "pen-line").item(
            Button::new("signature-setup", "settings", "Who Signs")
                .big()
                .letters("S")
                .help("The name, the title and what to know before signing.")
                .does(act(O::Signature)),
        ),
        _ => Group::new("object-file", "File", "paperclip").item(
            Button::new("object-open", "folder-open", "Open")
                .big()
                .letters("O")
                .help("Open a copy of the file, or save it to a folder.")
                .does(act(O::OpenFile)),
        ),
    }
}
