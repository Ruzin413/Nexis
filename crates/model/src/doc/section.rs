//! How a section starts, its columns, and the break that ends it.

use super::*;

/// Where a section starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum SectionStart {
    #[default]
    NextPage,
    /// Right below the section before it, on the same page.
    Continuous,
    /// On the next even page, leaving a page blank if needed.
    EvenPage,
    OddPage,
    /// In the next column of the page.
    NextColumn,
}

/// The most columns a section can have.
pub const MAX_COLUMNS: usize = 45;

/// One text column: its width and the gap to the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Column {
    pub width: Twips,
    pub gap: Twips,
}

/// The text columns of a section.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Columns {
    /// How many, at least 1.
    pub count: u8,
    /// The gap between columns of equal width.
    pub gap: Twips,
    /// A line is drawn between the columns.
    pub separator: bool,
    /// Columns with widths of their own; those past `count` are zero. See
    /// [`Columns::custom`] and [`Columns::own`].
    pub own: Option<[Column; MAX_COLUMNS]>,
}

impl Default for Columns {
    fn default() -> Self {
        Columns::equal(1, 720)
    }
}

impl std::fmt::Debug for Columns {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Columns")
            .field("count", &self.count)
            .field("gap", &self.gap)
            .field("separator", &self.separator)
            .field("own", &self.own())
            .finish()
    }
}

impl Columns {
    /// `count` columns of equal width.
    pub fn equal(count: u8, gap: Twips) -> Self {
        Columns {
            count,
            gap,
            separator: false,
            own: None,
        }
    }

    /// Columns of these widths; `None` if there are none or too many. The
    /// gap of the last one means nothing.
    pub fn custom(columns: &[Column]) -> Option<Self> {
        if columns.is_empty() || columns.len() > MAX_COLUMNS {
            return None;
        }
        let mut own = [Column::default(); MAX_COLUMNS];
        own[..columns.len()].copy_from_slice(columns);
        own[columns.len() - 1].gap = 0;
        Some(Columns {
            count: columns.len() as u8,
            own: Some(own),
            ..Columns::default()
        })
    }

    /// The columns, if they have widths of their own.
    pub fn own(&self) -> Option<&[Column]> {
        self.own.as_ref()?.get(..usize::from(self.count))
    }

    /// The columns in a text area `width` wide, left to right. None is
    /// narrower than one twip; the last has no gap.
    pub fn layout(&self, width: Twips) -> Vec<Column> {
        if let Some(own) = self.own() {
            return own.to_vec();
        }
        let n = i32::from(self.count.max(1));
        let each = (width.saturating_sub(self.gap.saturating_mul(n - 1)) / n).max(1);
        let gap = |i| if i + 1 < n { self.gap } else { 0 };
        (0..n)
            .map(|i| Column {
                width: each,
                gap: gap(i),
            })
            .collect()
    }

    pub fn is_valid(&self) -> bool {
        let gap = 0..=31680;
        (1..=MAX_COLUMNS).contains(&usize::from(self.count))
            && gap.contains(&self.gap)
            && self.own().is_none_or(|own| {
                own.iter()
                    .all(|c| (1..=31680).contains(&c.width) && gap.contains(&c.gap))
            })
    }
}

/// The end of a section that is not the last one.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct SectionBreak {
    /// Page setup of the section that ends here.
    pub page: PageSetup,
    /// The markup it was read from.
    pub origin: Option<Arc<str>>,
}

impl PageSetup {
    /// Width of the text area between the margins.
    pub fn text_width(&self) -> Twips {
        (self.width - self.left - self.right - self.gutter).max(1)
    }
}

impl Doc {
    /// The section break at the end of a paragraph.
    pub fn section_break(&self, block: BlockId) -> Option<&SectionBreak> {
        self.breaks.get(&block)
    }

    /// Sets or removes the break at the end of a paragraph and returns the
    /// old one. For building a document, like [`Doc::append`].
    pub fn set_section_break(
        &mut self,
        block: BlockId,
        end: Option<SectionBreak>,
    ) -> Result<Option<SectionBreak>, DocError> {
        match self.block(block) {
            None => return Err(DocError::NoBlock(block)),
            Some(Block::Paragraph(_)) => {}
            Some(_) => return Err(DocError::NotParagraph(block)),
        }
        if end.as_ref().is_some_and(|b| !b.page.is_valid()) {
            return Err(DocError::BadPage);
        }
        Ok(match end {
            Some(b) => self.breaks.insert(block, b),
            None => self.breaks.remove(&block),
        })
    }

    /// The section that a block of the body is in, through any tables.
    pub fn section_of(&self, block: BlockId) -> Option<Section> {
        let mut top = block;
        loop {
            match self.parent(top)? {
                Container::Body => break,
                Container::Cell(c) => top = self.cell_table(c)?,
                _ => return None,
            }
        }
        if self.breaks.is_empty() {
            return Some(Section::Last);
        }
        let at = self.body.iter().position(|b| *b == top)?;
        let end = self.body[at..].iter().find(|b| self.breaks.contains_key(b));
        Some(end.map_or(Section::Last, |b| Section::EndedBy(*b)))
    }

    /// Exchanges the headers and footers of the sections two paragraphs end.
    fn swap_headers(&mut self, a: BlockId, b: BlockId) {
        let of = |doc: &mut Doc, block| -> Vec<(HeaderPlace, Vec<BlockId>)> {
            let section = Section::EndedBy(block);
            let places: Vec<HeaderPlace> = doc
                .headers
                .keys()
                .filter(|p| p.section == section)
                .copied()
                .collect();
            places
                .into_iter()
                .filter_map(|p| Some((p, doc.headers.remove(&p)?)))
                .collect()
        };
        let (of_a, of_b) = (of(self, a), of(self, b));
        for (list, to) in [(of_a, b), (of_b, a)] {
            for (place, ids) in list {
                let place = HeaderPlace {
                    section: Section::EndedBy(to),
                    ..place
                };
                for id in &ids {
                    if let Some(n) = self.nodes.get_mut(id) {
                        n.parent = Container::Header(place);
                    }
                }
                self.headers.insert(place, ids);
            }
        }
    }

    /// After `first` was split and `second` got its end: a section break
    /// goes along, unless the two were joined with the break staying put.
    pub(crate) fn split_break(&mut self, first: BlockId, second: BlockId) {
        if self.stays.remove(&second) || self.breaks.contains_key(&second) {
            return;
        }
        if let Some(b) = self.breaks.remove(&first) {
            self.breaks.insert(second, b);
            self.swap_headers(first, second);
        }
    }

    /// Before `second` is joined to `first`: the joined paragraph ends the
    /// section that `first` ends, or else the one `second` does.
    pub(crate) fn join_break(&mut self, first: BlockId, second: BlockId) {
        if self.breaks.contains_key(&first) {
            if !self.breaks.contains_key(&second) {
                self.stays.insert(second);
            }
        } else if let Some(b) = self.breaks.remove(&second) {
            self.breaks.insert(first, b);
            self.swap_headers(first, second);
        }
    }
}

/// The line of a page border.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum BorderLine {
    #[default]
    Single,
    Thick,
    Double,
    Triple,
    Dotted,
    Dashed,
    DotDash,
    DotDotDash,
    Wave,
    DoubleWave,
    /// A thin line outside and a thick one inside.
    ThinThick,
    ThickThin,
    /// One that the model does not know, such as a row of pictures. It is
    /// kept in the file until its side is changed.
    Other,
}

/// The border on one side of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PageBorder {
    pub line: BorderLine,
    /// In eighths of a point, 2 to 96.
    pub width: u8,
    /// Distance in points, at most 31, from the text or the page's edge.
    pub space: u8,
    /// 0xRRGGBB; `None` is the colour of text.
    pub color: Option<u32>,
    pub shadow: bool,
}

impl Default for PageBorder {
    /// Word's plain box: half a point wide.
    fn default() -> Self {
        PageBorder {
            line: BorderLine::Single,
            width: 4,
            space: 24,
            color: None,
            shadow: false,
        }
    }
}

/// One side of a paragraph's borders, where something is said about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BorderSide {
    /// No line, though the style has one.
    None,
    /// `space` is the distance from the text.
    Line(PageBorder),
}

/// Lines around a paragraph. Neighbours with the same borders and indents
/// are in one box, with `between` between them. `None`: as the style says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct ParaBorders {
    pub top: Option<BorderSide>,
    pub left: Option<BorderSide>,
    pub bottom: Option<BorderSide>,
    pub right: Option<BorderSide>,
    pub between: Option<BorderSide>,
}

impl ParaBorders {
    /// The same line on all four sides, or none on any.
    pub fn boxed(side: BorderSide) -> Self {
        let side = Some(side);
        ParaBorders {
            top: side,
            left: side,
            bottom: side,
            right: side,
            between: None,
        }
    }

    /// Top, left, bottom, right and between.
    pub fn sides(&self) -> [Option<BorderSide>; 5] {
        [self.top, self.left, self.bottom, self.right, self.between]
    }

    /// The lines that show, in the same order.
    pub fn lines(&self) -> [Option<PageBorder>; 5] {
        self.sides().map(|side| match side {
            Some(BorderSide::Line(line)) => Some(line),
            _ => None,
        })
    }

    pub fn overlay(&self, over: &ParaBorders) -> ParaBorders {
        ParaBorders {
            top: over.top.or(self.top),
            left: over.left.or(self.left),
            bottom: over.bottom.or(self.bottom),
            right: over.right.or(self.right),
            between: over.between.or(self.between),
        }
    }
}

/// Which pages of a section have its border.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum BorderPages {
    #[default]
    All,
    First,
    AllButFirst,
}

/// The borders around the pages of a section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct PageBorders {
    pub top: Option<PageBorder>,
    pub left: Option<PageBorder>,
    pub bottom: Option<PageBorder>,
    pub right: Option<PageBorder>,
    /// Distances count from the edge of the page, not from the text.
    pub from_edge: bool,
    pub pages: BorderPages,
}

impl PageBorders {
    /// The same border on all sides, measured from the page's edge.
    pub fn boxed(border: PageBorder) -> Self {
        let side = Some(border);
        PageBorders {
            top: side,
            left: side,
            bottom: side,
            right: side,
            from_edge: true,
            pages: BorderPages::All,
        }
    }

    /// Top, left, bottom and right.
    pub fn sides(&self) -> [Option<PageBorder>; 4] {
        [self.top, self.left, self.bottom, self.right]
    }

    pub fn is_empty(&self) -> bool {
        self.sides().iter().all(Option::is_none)
    }

    pub fn is_valid(&self) -> bool {
        let good = |b: &PageBorder| (2..=96).contains(&b.width) && b.space <= 31;
        self.sides().iter().flatten().all(good)
    }
}

/// Numbers beside the lines of a section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LineNumbers {
    /// The number of the first line.
    pub start: u32,
    /// Only the multiples of this number are shown.
    pub every: u32,
    /// From the numbers to the text; `None` leaves it to the program.
    pub distance: Option<Twips>,
    pub restart: LineRestart,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum LineRestart {
    #[default]
    Page,
    Section,
    /// The numbers go on from the section before.
    Never,
}

impl Default for LineNumbers {
    fn default() -> Self {
        LineNumbers {
            start: 1,
            every: 1,
            distance: None,
            restart: LineRestart::Page,
        }
    }
}

impl LineNumbers {
    pub fn is_valid(&self) -> bool {
        (1..=32767).contains(&self.start)
            && (1..=100).contains(&self.every)
            && self.distance.is_none_or(|d| (0..=31680).contains(&d))
    }
}

/// How words are divided at the ends of lines, in the whole document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hyphenation {
    pub auto: bool,
    /// A word is divided only if more room than this would stay empty.
    pub zone: Twips,
    /// How many lines in a row may end with a hyphen; 0 for any number.
    pub limit: u32,
    /// Words in capitals are divided too.
    pub caps: bool,
}

impl Default for Hyphenation {
    fn default() -> Self {
        Hyphenation {
            auto: false,
            zone: 360,
            limit: 0,
            caps: true,
        }
    }
}

impl Hyphenation {
    pub fn is_valid(&self) -> bool {
        (0..=31680).contains(&self.zone) && self.limit <= 32767
    }
}

/// How page numbers are written: the formats of [`NumFormat`] that count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum PageNumbers {
    #[default]
    Decimal,
    /// 01, 02, ...
    DecimalZero,
    /// - 1 -, - 2 -, ...
    Dashes,
    UpperRoman,
    LowerRoman,
    UpperLetter,
    LowerLetter,
    /// 1st, 2nd, ...
    Ordinal,
    /// One, Two, ...
    Words,
    /// Devanagari digits: १, २, ...
    Devanagari,
    /// क, ख, ग, ...
    DevanagariLetters,
    /// एक, दो, ...
    DevanagariWords,
    /// Another one, which stays in the file; shown as decimal.
    Other,
}

impl PageNumbers {
    pub fn format(self) -> NumFormat {
        match self {
            PageNumbers::Decimal | PageNumbers::Other => NumFormat::Decimal,
            PageNumbers::DecimalZero => NumFormat::DecimalZero,
            PageNumbers::Dashes => NumFormat::Other("numberInDash".into()),
            PageNumbers::UpperRoman => NumFormat::UpperRoman,
            PageNumbers::LowerRoman => NumFormat::LowerRoman,
            PageNumbers::UpperLetter => NumFormat::UpperLetter,
            PageNumbers::LowerLetter => NumFormat::LowerLetter,
            PageNumbers::Ordinal => NumFormat::Ordinal,
            PageNumbers::Words => NumFormat::Other("cardinalText".into()),
            PageNumbers::Devanagari => NumFormat::Devanagari,
            PageNumbers::DevanagariLetters => NumFormat::Other("hindiVowels".into()),
            PageNumbers::DevanagariWords => NumFormat::Other("hindiCounting".into()),
        }
    }
}
