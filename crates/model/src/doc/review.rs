//! Comments, footnotes, endnotes and tracked changes: the types, and what
//! can be asked about them. Edits are made in `doc_ops`.
//!
//! The content of a comment or note is a story of blocks in a container of
//! its own ([`Container::Comment`], [`Container::Note`]). The text holds
//! [`Anchor`] objects: two around a commented range and one where the
//! comment or note is referred to. They move, copy and undo with the text.
//!
//! A tracked change is formatting: [`CharFormat::inserted`],
//! [`CharFormat::deleted`] and [`CharFormat::change`] on text, the same
//! three on a paragraph mark ([`ParaFormat::mark`]), and
//! [`ParaFormat::change`]. Deleted text is real text until the deletion is
//! accepted.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CommentId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum NoteKind {
    Footnote,
    Endnote,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NoteId {
    pub kind: NoteKind,
    pub id: u32,
}

/// Who wrote a comment and what it answers. It is kept on the first
/// paragraph of the comment, as [`ParaFormat::comment`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct CommentInfo {
    pub author: String,
    pub initials: String,
    /// ISO 8601, such as `2026-12-22T10:05:00Z`.
    pub date: Option<String>,
    pub resolved: bool,
    /// The comment that starts the thread this one is a reply in.
    pub reply_to: Option<CommentId>,
}

/// An object in the text that belongs to a comment or note.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Anchor {
    /// The commented range starts here.
    CommentStart(CommentId),
    CommentEnd(CommentId),
    /// The comment's own place, right after its range.
    Comment(CommentId),
    /// The number of a footnote or endnote.
    Note(NoteId),
}

/// [`Opaque::kind`] of the object inside a note that shows its number.
pub const NOTE_NUMBER: &str = "note number";
/// [`Opaque::kind`] of the invisible object that starts a comment in files.
pub const COMMENT_MARK: &str = "comment mark";

impl Anchor {
    /// [`Opaque::kind`] of an object that is this anchor.
    pub fn kind(self) -> &'static str {
        match self {
            Anchor::CommentStart(_) => "comment start",
            Anchor::CommentEnd(_) => "comment end",
            Anchor::Comment(_) => "comment",
            Anchor::Note(n) => match n.kind {
                NoteKind::Footnote => "footnote",
                NoteKind::Endnote => "endnote",
            },
        }
    }

    pub fn id(self) -> u32 {
        match self {
            Anchor::CommentStart(c) | Anchor::CommentEnd(c) | Anchor::Comment(c) => c.0,
            Anchor::Note(n) => n.id,
        }
    }

    /// A new anchor, for putting into text. A writer makes its markup.
    pub fn inline(self) -> Inline {
        self.with_markup(String::new(), &format!("id=\"{}\"", self.id()))
    }

    /// An anchor read from a file: the number it showed, and its markup,
    /// whose last `id` attribute is the id.
    pub fn with_markup(self, shown: String, raw: &str) -> Inline {
        Inline::Opaque(Opaque {
            kind: self.kind().to_string(),
            text: shown,
            raw: Arc::from(raw),
        })
    }
}

/// The value of the last attribute named `id`, whatever its prefix.
fn last_id(raw: &str) -> Option<u32> {
    raw.rmatch_indices("id=").find_map(|(i, _)| {
        if !(i == 0 || raw[..i].ends_with([':', ' '])) {
            return None;
        }
        let value = &raw[i + 3..];
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        value[1..].split(quote).next()?.parse().ok()
    })
}

impl Opaque {
    /// The comment or note this object belongs to, if any.
    pub fn anchor(&self) -> Option<Anchor> {
        let note = |kind| {
            let id = last_id(&self.raw)?;
            Some(Anchor::Note(NoteId { kind, id }))
        };
        let comment = || last_id(&self.raw).map(CommentId);
        match self.kind.as_str() {
            "comment start" => comment().map(Anchor::CommentStart),
            "comment end" => comment().map(Anchor::CommentEnd),
            "comment" => comment().map(Anchor::Comment),
            "footnote" => note(NoteKind::Footnote),
            "endnote" => note(NoteKind::Endnote),
            _ => None,
        }
    }

    /// Whether this object only marks a place and shows nothing: a comment
    /// anchor, a bookmark, the edge of a moved range. Show it with no
    /// width; deleting text with changes tracked leaves it in place.
    pub fn is_marker(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "comment start"
                | "comment end"
                | "comment"
                | COMMENT_MARK
                | "bookmark"
                | "permission"
                | "move range"
        )
    }
}

impl Inline {
    /// See [`Opaque::anchor`].
    pub fn anchor(&self) -> Option<Anchor> {
        match self {
            Inline::Opaque(o) => o.anchor(),
            _ => None,
        }
    }

    /// See [`Opaque::is_marker`].
    pub fn is_marker(&self) -> bool {
        match self {
            Inline::Opaque(o) => o.is_marker(),
            Inline::Watermark(_) => true,
            _ => false,
        }
    }
}

// ---------------------------------------------------------------------------
// Tracked changes

/// Who made a change, and when.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Revision {
    pub author: String,
    /// ISO 8601, such as `2026-12-22T10:05:00Z`.
    pub date: Option<String>,
    /// The text was moved: here to (inserted) or from here (deleted).
    pub moved: bool,
    /// The markup this revision was read from.
    pub origin: Option<Arc<str>>,
}

impl Revision {
    /// A revision by `author`. The seconds of an ISO date are set to zero,
    /// as in Word, so that text typed within a minute is one change.
    pub fn new(author: &str, date: &str) -> Self {
        let b = date.as_bytes();
        let seconds = b.len() >= 19 && date.is_ascii() && b[10] == b'T' && b[16] == b':';
        let date = if seconds {
            let zone = if date.ends_with('Z') { "Z" } else { "" };
            format!("{}:00{zone}", &date[..16])
        } else {
            date.to_string()
        };
        Revision {
            author: author.to_string(),
            date: (!date.is_empty()).then_some(date),
            moved: false,
            origin: None,
        }
    }
}

/// A tracked change of character formatting.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct FormatChange {
    pub revision: Revision,
    /// The formatting before the change.
    pub old: CharFormat,
}

/// A tracked change of paragraph formatting.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct ParaChange {
    pub revision: Revision,
    /// The formatting before the change.
    pub old: ParaFormat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChangeKind {
    Inserted,
    Deleted,
    /// Character formatting.
    Formatted,
    ParagraphFormatted,
    /// Whole table rows, with what the same author did to their text.
    RowInserted,
    RowDeleted,
    /// Single cells, such as those of a new column.
    CellInserted,
    CellDeleted,
    /// Formatting of a table, row or cell.
    TableFormatted,
}

/// One tracked change: neighbouring text and paragraph marks that the same
/// author changed in the same way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub kind: ChangeKind,
    pub moved: bool,
    pub start: Pos,
    pub end: Pos,
    /// The change also covers the mark that ends the paragraph of `end`.
    pub mark: bool,
    pub author: String,
    /// The date of its first part.
    pub date: Option<String>,
}

/// Part of a paragraph, and whether its paragraph mark is included.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Segment {
    pub block: BlockId,
    pub from: usize,
    pub to: usize,
    pub mark: bool,
}

/// Where a comment is in the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommentRange {
    pub id: CommentId,
    /// The first commented character. Equal to `end` when the comment is on
    /// a place and not on text.
    pub start: Pos,
    /// The end of the commented text.
    pub end: Pos,
    /// Where the object that refers to the comment is.
    pub reference: Pos,
}

/// A footnote or endnote reference in the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteRef {
    pub id: NoteId,
    pub at: Pos,
    /// The number it shows, `1` or `iv`, or the mark of its own, such as `*`.
    pub label: String,
}

impl RichText {
    /// The objects with their byte offsets.
    pub fn objects_at(&self) -> impl Iterator<Item = (usize, &Inline)> {
        // Paragraphs without objects must not cost a scan.
        let text = if self.objects.is_empty() {
            ""
        } else {
            &self.text
        };
        text.match_indices(OBJECT)
            .map(|(i, _)| i)
            .zip(&self.objects)
    }
}

impl Doc {
    /// Every story of the document: the body, headers and footers, notes,
    /// comments and text boxes.
    pub fn stories(&self) -> Vec<Container> {
        std::iter::once(Container::Body)
            .chain(self.headers.keys().copied().map(Container::Header))
            .chain(self.notes.keys().copied().map(Container::Note))
            .chain(self.comments.keys().copied().map(Container::Comment))
            .chain(self.boxes.keys().copied().map(Container::Box))
            .collect()
    }

    /// Every paragraph in `story` in reading order, those in tables too.
    pub fn paragraphs_of(&self, story: Container) -> Vec<BlockId> {
        self.paragraphs_within(story)
    }

    /// Every paragraph in `story` in reading order.
    pub(crate) fn paragraphs_within(&self, story: Container) -> Vec<BlockId> {
        let mut ids = self.blocks_within(story);
        ids.retain(|b| self.paragraph(*b).is_some());
        ids
    }

    // -----------------------------------------------------------------------
    // Comments

    /// The ids of all comments, replies included. Their place in the text is
    /// in [`Doc::comment_ranges`].
    pub fn comments(&self) -> impl Iterator<Item = CommentId> + '_ {
        self.comments.keys().copied()
    }

    /// The paragraph of a comment that holds its [`CommentInfo`], and that.
    pub(crate) fn comment_head(&self, id: CommentId) -> Option<(BlockId, Option<&CommentInfo>)> {
        let ids = self.paragraphs_within(Container::Comment(id));
        let info = |b: &BlockId| self.paragraph(*b)?.format.comment.as_deref();
        match ids.iter().find_map(|b| Some((*b, info(b)?))) {
            Some((b, i)) => Some((b, Some(i))),
            None => Some((*ids.first()?, None)),
        }
    }

    /// Who wrote a comment, when, and whether it is resolved.
    pub fn comment(&self, id: CommentId) -> Option<CommentInfo> {
        let (_, info) = self.comment_head(id)?;
        Some(info.cloned().unwrap_or_default())
    }

    /// The plain text of a comment or note, a line per paragraph.
    pub fn story_text(&self, story: Container) -> String {
        let mut out = String::new();
        for (i, b) in self.paragraphs_within(story).into_iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            if let Some(p) = self.paragraph(b) {
                out.extend(p.text.text.chars().filter(|c| *c != OBJECT));
            }
        }
        out.trim_start_matches(' ').to_string()
    }

    /// The first comment of the thread `id` is in.
    pub fn comment_thread(&self, id: CommentId) -> CommentId {
        let mut at = id;
        for _ in 0..16 {
            let parent = self
                .comment(at)
                .and_then(|c| c.reply_to)
                .filter(|p| self.comments.contains_key(p));
            match parent {
                Some(p) if p != id => at = p,
                _ => break,
            }
        }
        at
    }

    /// The replies in the thread that `id` starts, in the order they were
    /// made.
    pub fn comment_replies(&self, id: CommentId) -> Vec<CommentId> {
        self.comments()
            .filter(|c| *c != id && self.comment_thread(*c) == id)
            .collect()
    }

    /// Where every comment is, in reading order. One pass over the
    /// document: keep the result until an edit touches an object.
    pub fn comment_ranges(&self) -> Vec<CommentRange> {
        let mut out: Vec<CommentRange> = Vec::new();
        let mut starts: HashMap<CommentId, Pos> = HashMap::new();
        let mut ends: HashMap<CommentId, Pos> = HashMap::new();
        let mut done = std::collections::HashSet::new();
        for story in self.stories() {
            if matches!(story, Container::Comment(_)) {
                continue;
            }
            self.each_anchor(story, |at, a| match a {
                Anchor::CommentStart(id) => {
                    let after = Pos::new(at.block, at.offset + OBJECT.len_utf8());
                    starts.entry(id).or_insert(after);
                }
                Anchor::CommentEnd(id) => {
                    ends.entry(id).or_insert(at);
                }
                Anchor::Comment(id) if done.insert(id) => {
                    let end = ends.get(&id).copied().unwrap_or(at);
                    out.push(CommentRange {
                        id,
                        start: starts.get(&id).copied().unwrap_or(end),
                        end,
                        reference: at,
                    });
                }
                _ => {}
            });
        }
        out
    }

    /// Calls `f` for every anchor in a story, in reading order.
    pub(crate) fn each_anchor(&self, story: Container, mut f: impl FnMut(Pos, Anchor)) {
        for id in self.blocks_within(story) {
            let Some(p) = self.paragraph(id) else {
                continue;
            };
            for (at, o) in p.text.objects_at() {
                if let Some(a) = o.anchor() {
                    f(Pos::new(id, at), a);
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Footnotes and endnotes

    /// The references to notes of one kind in reading order, with the
    /// numbers they show, as [`Doc::note_numbers`] says.
    /// One pass over the document: keep the result until an edit adds,
    /// removes or moves an object.
    pub fn note_refs(&self, kind: NoteKind) -> Vec<NoteRef> {
        let mut out = Vec::new();
        let numbers = self.note_numbers.of(kind);
        let mut n = 0;
        for block in self.blocks_in_order() {
            let Some(p) = self.paragraph(block) else {
                continue;
            };
            for (at, o) in p.text.objects_at() {
                let Some(Anchor::Note(id)) = o.anchor() else {
                    continue;
                };
                if id.kind != kind {
                    continue;
                }
                let label = match o {
                    Inline::Opaque(o)
                        if o.raw.contains("customMarkFollows=\"1\"")
                            || o.raw.contains("customMarkFollows=\"true\"") =>
                    {
                        o.text.clone()
                    }
                    _ => {
                        n += 1;
                        numbers.label(n)
                    }
                };
                out.push(NoteRef {
                    id,
                    at: Pos::new(block, at),
                    label,
                });
            }
            if numbers.restart == NoteRestart::Section && self.section_break(block).is_some() {
                n = 0;
            }
        }
        out
    }

    // -----------------------------------------------------------------------
    // Tracked changes

    /// The tracked changes between two positions of one story, in reading
    /// order. For painting, read `inserted`, `deleted` and `change` of the
    /// formatting runs instead: they are on every run.
    pub fn changes_in(&self, start: Pos, end: Pos) -> Result<Vec<Change>, DocError> {
        Ok(self.collect_changes(&self.segments(start, end)?))
    }

    /// Every tracked change in a story, the last paragraph's mark included.
    pub fn changes_of(&self, story: Container) -> Vec<Change> {
        self.collect_changes(&self.story_segments(story))
    }

    /// Every tracked change in the document, story by story.
    pub fn changes(&self) -> Vec<Change> {
        self.stories()
            .into_iter()
            .flat_map(|s| self.changes_of(s))
            .collect()
    }

    pub(crate) fn story_segments(&self, story: Container) -> Vec<Segment> {
        self.whole_segments(self.paragraphs_within(story))
    }

    pub(crate) fn whole_segments(&self, paragraphs: Vec<BlockId>) -> Vec<Segment> {
        paragraphs
            .into_iter()
            .map(|block| Segment {
                block,
                from: 0,
                to: self.paragraph(block).map_or(0, |p| p.text.len()),
                mark: true,
            })
            .collect()
    }

    /// The parts of paragraphs between two positions, given in any order.
    /// Within one paragraph this does not depend on the document's size.
    pub(crate) fn segments(&self, start: Pos, end: Pos) -> Result<Vec<Segment>, DocError> {
        self.check_pos(start)?;
        self.check_pos(end)?;
        if start.block == end.block {
            return Ok(vec![Segment {
                block: start.block,
                from: start.offset.min(end.offset),
                to: start.offset.max(end.offset),
                mark: false,
            }]);
        }
        let story = self
            .story(start.block)
            .ok_or(DocError::NoBlock(start.block))?;
        let order = self.paragraphs_within(story);
        let find = |p: Pos| {
            order
                .iter()
                .position(|b| *b == p.block)
                .ok_or(DocError::NotInContainer(p.block))
        };
        let (a, b) = (find(start)?, find(end)?);
        let (a, b, start, end) = if a < b {
            (a, b, start, end)
        } else {
            (b, a, end, start)
        };
        Ok((a..=b)
            .map(|i| Segment {
                block: order[i],
                from: if i == a { start.offset } else { 0 },
                to: if i == b {
                    end.offset
                } else {
                    self.paragraph(order[i]).map_or(0, |p| p.text.len())
                },
                mark: i < b,
            })
            .collect())
    }

    fn collect_changes(&self, segments: &[Segment]) -> Vec<Change> {
        let mut c = Collector::default();
        let mut tables = self.table_changes(segments);
        for s in segments {
            let Some(p) = self.paragraph(s.block) else {
                continue;
            };
            if let Some(changes) = tables.before.remove(&s.block) {
                c.out.extend(changes);
                c.open = Default::default();
            }
            c.cells = tables.cells.remove(&s.block).unwrap_or_default();
            if let Some(change) = &p.format.change
                && (s.mark || (s.from == 0 && s.to == p.text.len()))
            {
                let r = &change.revision;
                c.out.push(Change {
                    kind: ChangeKind::ParagraphFormatted,
                    moved: false,
                    start: Pos::new(s.block, 0),
                    end: Pos::new(s.block, p.text.len()),
                    mark: true,
                    author: r.author.clone(),
                    date: r.date.clone(),
                });
            }
            let mut at = 0;
            let mut objects = p.text.objects_at().peekable();
            for span in &p.text.spans {
                let (a, b) = (at.max(s.from), (at + span.len).min(s.to));
                at += span.len;
                // A comment inside a change does not make two of it.
                let mut markers = 0;
                while let Some((_, o)) = objects.next_if(|(i, _)| *i < at) {
                    markers += usize::from(o.is_marker());
                }
                let f = &span.format;
                let plain = f.inserted.is_none() && f.deleted.is_none() && f.change.is_none();
                if plain && markers * OBJECT.len_utf8() == span.len {
                    continue;
                }
                if a < b {
                    c.add(
                        &span.format,
                        Pos::new(s.block, a),
                        Pos::new(s.block, b),
                        false,
                    );
                }
                if at >= s.to {
                    break;
                }
            }
            if s.mark {
                let end = Pos::new(s.block, p.text.len());
                match &p.format.mark {
                    Some(m) => c.add(m, end, end, true),
                    None => c.open = Default::default(),
                }
            }
        }
        c.out
    }
}

/// Joins neighbouring pieces of the same change.
#[derive(Default)]
struct Collector {
    out: Vec<Change>,
    /// The change of each kind that reaches up to the current place.
    open: [Option<usize>; 3],
    /// The tracked table cells the current place is in.
    cells: Vec<Arc<CellTrack>>,
}

impl Collector {
    fn add(&mut self, f: &CharFormat, start: Pos, end: Pos, mark: bool) {
        let found = [
            (ChangeKind::Inserted, f.inserted.as_deref()),
            (ChangeKind::Deleted, f.deleted.as_deref()),
            (
                ChangeKind::Formatted,
                f.change.as_deref().map(|c| &c.revision),
            ),
        ];
        for (open, (kind, revision)) in self.open.iter_mut().zip(found) {
            let mut cells = self.cells.iter();
            let own = |r: &&Revision| !cells.any(|t| t.takes_along(kind, &r.author));
            let Some(r) = revision.filter(own) else {
                *open = None;
                continue;
            };
            let same = open
                .and_then(|i| self.out.get_mut(i))
                .filter(|c| c.author == r.author && c.moved == r.moved);
            if let Some(c) = same {
                c.end = end;
                c.mark = mark;
                continue;
            }
            *open = Some(self.out.len());
            self.out.push(Change {
                kind,
                moved: r.moved,
                start,
                end,
                mark,
                author: r.author.clone(),
                date: r.date.clone(),
            });
        }
    }
}

/// What the `n`-th note of a kind shows when the document says nothing.
pub fn note_label(kind: NoteKind, n: u32) -> String {
    NoteNumbers::usual(kind).label(n)
}
