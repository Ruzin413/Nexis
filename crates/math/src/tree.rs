//! An equation as a tree of rows.

/// What stands side by side on one line.
pub type Row = Vec<Node>;

/// Part of a row. `format` is the markup of its look in the file (`w:rPr` or
/// `a:rPr`: size, colour), which is not read here but kept.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub kind: Kind,
    pub format: Option<Box<str>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Text(Text),
    Fraction {
        line: FractionLine,
        num: Row,
        den: Row,
    },
    /// At least one of the two is there.
    Script {
        base: Row,
        sub: Option<Row>,
        sup: Option<Row>,
    },
    /// Scripts in front of their base.
    Before {
        sub: Row,
        sup: Row,
        base: Row,
    },
    Root {
        /// None for a square root.
        degree: Option<Row>,
        body: Row,
    },
    /// A sum, an integral or the like with what it is of.
    Nary {
        op: char,
        /// Whether the limits stand below and above, not at the side.
        limits: bool,
        sub: Option<Row>,
        sup: Option<Row>,
        body: Row,
    },
    /// Parts in brackets. Without a character there is no bracket there.
    Fenced {
        open: Option<char>,
        close: Option<char>,
        separator: Option<char>,
        /// Whether they grow with what is in them.
        grows: bool,
        items: Vec<Row>,
    },
    Function {
        name: Row,
        body: Row,
    },
    /// Something small below or, with `upper`, above.
    Limit {
        upper: bool,
        base: Row,
        limit: Row,
    },
    /// A sign over its base, as a combining character.
    Accent {
        mark: char,
        base: Row,
    },
    Bar {
        over: bool,
        base: Row,
    },
    /// A wide sign, such as a brace, over or under its base.
    Group {
        mark: char,
        over: bool,
        base: Row,
    },
    Matrix {
        columns: Vec<Align>,
        /// All of the same length.
        rows: Vec<Vec<Row>>,
    },
    /// Equations below each other, aligned at the signs `&` in them.
    Lines(Vec<Row>),
    /// With lines around it.
    Boxed {
        /// The lines that are missing: top, bottom, left, right.
        hidden: [bool; 4],
        /// Lines through it: level, upright, rising, falling.
        strikes: [bool; 4],
        base: Row,
    },
    /// Takes its place but may not show, or shows and takes no place.
    Phantom {
        shown: bool,
        /// What counts as nothing: width, height above the line, depth below.
        none: [bool; 3],
        base: Row,
    },
    /// Markup that is not known, kept as it is.
    Unknown(Box<str>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FractionLine {
    #[default]
    Bar,
    /// One above the other without a line, as in a binomial.
    None,
    Skewed,
    /// Side by side with a slash.
    Linear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Text {
    pub text: String,
    pub look: Look,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Look {
    /// Words, not symbols: upright and spaced as in a sentence.
    pub words: bool,
    /// Signs in it have no meaning for building up.
    pub literal: bool,
    /// None for the usual: letters lean, figures and signs do not.
    pub style: Option<Style>,
    pub script: Script,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Plain,
    Bold,
    Italic,
    BoldItalic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Script {
    #[default]
    Roman,
    Script,
    Fraktur,
    DoubleStruck,
    SansSerif,
    Monospace,
}

impl From<Kind> for Node {
    fn from(kind: Kind) -> Node {
        Node { kind, format: None }
    }
}

impl Node {
    pub fn text(text: impl Into<String>) -> Node {
        let look = Look::default();
        Kind::Text(Text {
            text: text.into(),
            look,
        })
        .into()
    }

    pub fn words(text: impl Into<String>) -> Node {
        let look = Look {
            words: true,
            ..Look::default()
        };
        Kind::Text(Text {
            text: text.into(),
            look,
        })
        .into()
    }

    pub fn as_text(&self) -> Option<&Text> {
        match &self.kind {
            Kind::Text(t) => Some(t),
            _ => None,
        }
    }

    /// The rows in it that can be typed into, in the order in which the caret
    /// goes through them.
    pub fn slots(&self) -> Vec<&Row> {
        use Kind::*;
        match &self.kind {
            Text(_) | Unknown(_) => Vec::new(),
            Fraction { num, den, .. } => vec![num, den],
            Script { base, sub, sup } => [Some(base), sub.as_ref(), sup.as_ref()]
                .into_iter()
                .flatten()
                .collect(),
            Before { sub, sup, base } => vec![sub, sup, base],
            Root { degree, body } => degree.iter().chain([body]).collect(),
            Nary { sub, sup, body, .. } => sub.iter().chain(sup).chain([body]).collect(),
            Fenced { items, .. } => items.iter().collect(),
            Function { name, body } => vec![name, body],
            Limit { base, limit, .. } => vec![base, limit],
            Accent { base, .. }
            | Bar { base, .. }
            | Group { base, .. }
            | Boxed { base, .. }
            | Phantom { base, .. } => vec![base],
            Matrix { rows, .. } => rows.iter().flatten().collect(),
            Lines(rows) => rows.iter().collect(),
        }
    }

    pub fn slots_mut(&mut self) -> Vec<&mut Row> {
        use Kind::*;
        match &mut self.kind {
            Text(_) | Unknown(_) => Vec::new(),
            Fraction { num, den, .. } => vec![num, den],
            Script { base, sub, sup } => [Some(base), sub.as_mut(), sup.as_mut()]
                .into_iter()
                .flatten()
                .collect(),
            Before { sub, sup, base } => vec![sub, sup, base],
            Root { degree, body } => degree.iter_mut().chain([body]).collect(),
            Nary { sub, sup, body, .. } => sub.iter_mut().chain(sup).chain([body]).collect(),
            Fenced { items, .. } => items.iter_mut().collect(),
            Function { name, body } => vec![name, body],
            Limit { base, limit, .. } => vec![base, limit],
            Accent { base, .. }
            | Bar { base, .. }
            | Group { base, .. }
            | Boxed { base, .. }
            | Phantom { base, .. } => vec![base],
            Matrix { rows, .. } => rows.iter_mut().flatten().collect(),
            Lines(rows) => rows.iter_mut().collect(),
        }
    }
}

/// Joins neighbours that are text of one look and drops empty text, here and
/// in all rows below.
pub fn tidy(row: &mut Row) {
    let mut out: Row = Vec::with_capacity(row.len());
    for mut node in row.drain(..) {
        for slot in node.slots_mut() {
            tidy(slot);
        }
        if let Kind::Text(t) = &node.kind {
            if t.text.is_empty() {
                continue;
            }
            if let Some(Node {
                kind: Kind::Text(last),
                format,
            }) = out.last_mut()
                && last.look == t.look
                && *format == node.format
            {
                last.text.push_str(&t.text);
                continue;
            }
        }
        out.push(node);
    }
    *row = out;
}
