//! Edits of styles, as operations to apply in order as one transaction.
//! [`DocOp::SetStyle`] changes a style; these make, copy and delete them.

use super::DocOp;
use crate::doc::*;

/// The properties of text that a paragraph style can have, all unset.
fn char_props() -> Vec<CharProp> {
    use CharProp::*;
    vec![
        Bold(None),
        BoldCs(None),
        Italic(None),
        ItalicCs(None),
        Underline(None),
        Strike(None),
        DoubleStrike(None),
        Font(None),
        FontEastAsia(None),
        FontCs(None),
        Size(None),
        SizeCs(None),
        Color(None),
        Highlight(None),
        Vertical(None),
        Kern(None),
        Ligatures(None),
        Look(None),
        Language(None),
        LanguageCs(None),
        NoProof(None),
    ]
}

/// The same for paragraphs.
fn para_props() -> Vec<ParaProp> {
    use ParaProp::*;
    vec![
        Align(None),
        SpaceBefore(None),
        SpaceAfter(None),
        LineSpacing(None),
        IndentLeft(None),
        IndentRight(None),
        IndentFirst(None),
        List(None),
        ListLevel(None),
        Tabs(None),
        Outline(None),
        KeepNext(None),
        KeepLines(None),
        PageBreakBefore(None),
        WidowControl(None),
        Contextual(None),
        NoLineNumbers(None),
        NoHyphens(None),
        DropCap(None),
        Borders(None),
        Shading(None),
    ]
}

impl Doc {
    /// A new style for [`DocOp::SetStyle`], with a name that no other has
    /// and an id made from it. It starts out like the style it is based on,
    /// without `based_on` like the default one.
    pub fn new_style(
        &self,
        name: &str,
        kind: StyleKind,
        based_on: Option<&str>,
    ) -> Result<Style, DocError> {
        let name = name.trim();
        self.check_style_name(name)?;
        let base = match based_on {
            Some(id) => Some(self.styles.get(id).ok_or(DocError::NoStyle(id.into()))?),
            None => self.default_style(kind),
        };
        let mut id: String = name.chars().filter(|c| c.is_alphanumeric()).collect();
        if id.is_empty() {
            id = "Style".into();
        }
        let plain = id.clone();
        for n in 1.. {
            if !self.styles.contains_key(&id) {
                break;
            }
            id = format!("{plain}{n}");
        }
        Ok(Style {
            based_on: base.filter(|b| b.kind == kind).map(|b| b.id.clone()),
            in_gallery: matches!(kind, StyleKind::Paragraph | StyleKind::Character),
            ..Style::new(&id, name, kind)
        })
    }

    fn check_style_name(&self, name: &str) -> Result<(), DocError> {
        // Word separates a style's names with commas.
        let bad =
            name.is_empty() || name.contains([',', ';']) || name.chars().any(char::is_control);
        if bad || name.chars().count() > 253 || self.style_named(name).is_some() {
            return Err(DocError::StyleName(name.into()));
        }
        Ok(())
    }

    /// What a paragraph says about its look apart from its style: its own
    /// properties, and those that all its text has in common.
    fn direct(&self, block: BlockId) -> Result<(ParaFormat, CharFormat), DocError> {
        let p = self.paragraph(block).ok_or(DocError::NoBlock(block))?;
        let mut para = ParaFormat::default();
        para_props()
            .iter()
            .for_each(|x| para.apply(&x.of(&p.format)));
        let mut spans = p.text.spans.iter().map(|s| &s.format);
        let mut chars = spans.next().cloned().unwrap_or_default();
        for s in spans {
            for p in char_props() {
                if p.of(&chars) != p.of(s) {
                    chars.apply(&p);
                }
            }
        }
        let mut plain = CharFormat::default();
        char_props().iter().for_each(|p| plain.apply(&p.of(&chars)));
        Ok((para, plain))
    }

    /// A new paragraph style that looks like a paragraph, for "Create a
    /// style" with the caret in it.
    pub fn style_from(&self, block: BlockId, name: &str) -> Result<Style, DocError> {
        let (para, chars) = self.direct(block)?;
        let base = self
            .paragraph(block)
            .and_then(|p| p.format.style.as_deref());
        let base = base.filter(|b| self.styles.contains_key(*b));
        let mut style = self.new_style(name, StyleKind::Paragraph, base)?;
        (style.para, style.chars) = (para, chars);
        Ok(style)
    }

    /// Gives the style of a paragraph the look that the paragraph has, and
    /// takes that from the paragraph itself: "Update to match selection".
    pub fn update_style_from(&self, block: BlockId) -> Result<Vec<DocOp>, DocError> {
        let (para, chars) = self.direct(block)?;
        let p = self.paragraph(block).ok_or(DocError::NoBlock(block))?;
        let style = p.format.style.as_ref().and_then(|s| self.styles.get(s));
        let style = style.or_else(|| self.default_style(StyleKind::Paragraph));
        let mut style = style.cloned().ok_or(DocError::NoStyle(String::new()))?;
        style.para = style.para.overlay(&para);
        style.chars = style.chars.overlay(&chars);
        let mut ops = vec![DocOp::SetStyle {
            id: style.id.clone(),
            style: Some(style),
        }];
        let set = |p: &ParaProp| p.of(&para) != *p;
        let props: Vec<ParaProp> = para_props().into_iter().filter(set).collect();
        if !props.is_empty() {
            ops.push(DocOp::FormatParagraph { block, props });
        }
        let set = |p: &CharProp| p.of(&chars) != *p;
        let props: Vec<CharProp> = char_props().into_iter().filter(set).collect();
        if !props.is_empty() && !p.text.is_empty() {
            ops.push(DocOp::FormatText {
                at: Pos::new(block, 0),
                len: p.text.len(),
                props,
            });
        }
        Ok(ops)
    }

    /// Gives a style another name. Word's own keep theirs.
    pub fn rename_style(&self, id: &str, name: &str) -> Result<Vec<DocOp>, DocError> {
        let style = self.styles.get(id).ok_or(DocError::NoStyle(id.into()))?;
        let name = name.trim();
        if style.name == name {
            return Ok(Vec::new());
        }
        if style.is_default || self.builtin_style(&style.name).is_some() {
            return Err(DocError::BuiltinStyle(id.into()));
        }
        // Only the case of the letters may change without a check.
        if style.name.to_lowercase() != name.to_lowercase() {
            self.check_style_name(name)?;
        }
        let style = Style {
            name: name.into(),
            ..style.clone()
        };
        Ok(vec![DocOp::SetStyle {
            id: id.into(),
            style: Some(style),
        }])
    }

    /// Deletes a style. What used it gets the style it was based on. The
    /// default styles cannot go.
    pub fn delete_style(&self, id: &str) -> Result<Vec<DocOp>, DocError> {
        let gone = self.styles.get(id).ok_or(DocError::NoStyle(id.into()))?;
        if gone.is_default {
            return Err(DocError::BuiltinStyle(id.into()));
        }
        let base = gone.based_on.as_ref();
        // `None` in text is the default style.
        let default = self.default_style(gone.kind).map(|s| &s.id);
        let heir = base.filter(|b| Some(*b) != default && self.styles.contains_key(*b));
        let mut ops = Vec::new();
        for story in self.stories() {
            for block in self.blocks_within(story) {
                let Some(p) = self.paragraph(block) else {
                    continue;
                };
                if gone.kind == StyleKind::Paragraph && p.format.style.as_deref() == Some(id) {
                    let props = vec![ParaProp::Style(heir.cloned())];
                    ops.push(DocOp::FormatParagraph { block, props });
                }
                if gone.kind == StyleKind::Character {
                    let mut at = Pos::new(block, 0);
                    for s in &p.text.spans {
                        if s.format.style.as_deref() == Some(id) {
                            ops.push(DocOp::FormatText {
                                at,
                                len: s.len,
                                props: vec![CharProp::Style(heir.cloned())],
                            });
                        }
                        at.offset += s.len;
                    }
                }
            }
        }
        for s in self.styles.values().filter(|s| s.id != id) {
            let based = s.based_on.as_deref() == Some(id);
            let next = s.next.as_deref() == Some(id);
            if based || next {
                let mut s = s.clone();
                if based {
                    s.based_on = gone.based_on.clone();
                }
                if next {
                    s.next = None;
                }
                ops.push(DocOp::SetStyle {
                    id: s.id.clone(),
                    style: Some(s),
                });
            }
        }
        for (n, def) in &self.numbering.abstracts {
            if def.levels.iter().any(|l| l.style.as_deref() == Some(id)) {
                let mut def = def.clone();
                for l in &mut def.levels {
                    l.style.take_if(|s| s == id);
                }
                let def = Some(def);
                ops.push(DocOp::SetAbstractNum { id: *n, def });
            }
        }
        ops.push(DocOp::SetStyle {
            id: id.into(),
            style: None,
        });
        Ok(ops)
    }
}
