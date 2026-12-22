//! Edits of lists, as operations to apply in order as one transaction.

use super::DocOp;
use crate::doc::*;

impl Doc {
    /// A new list with these levels, for [`ParaProp::List`]: its number and
    /// the operations that make it.
    pub fn add_list(&self, levels: Vec<Level>) -> (u32, Vec<DocOp>) {
        let last = self.numbering.abstracts.keys().next_back();
        let id = last.map_or(0, |m| m.saturating_add(1));
        let num = self.new_num();
        let def = AbstractNum {
            levels,
            ..AbstractNum::default()
        };
        let instance = Num {
            abstract_id: id,
            ..Num::default()
        };
        let ops = vec![
            DocOp::SetAbstractNum { id, def: Some(def) },
            DocOp::SetNum {
                id: num,
                def: Some(instance),
            },
        ];
        (num, ops)
    }

    fn new_num(&self) -> u32 {
        let last = self.numbering.nums.keys().next_back();
        // 0 stands for no list.
        last.map_or(1, |m| m.saturating_add(1))
    }

    /// The list and level of a paragraph, its style's if it has none.
    pub fn list_of(&self, block: BlockId) -> Option<(u32, u8)> {
        let f = self.resolve_para(&self.paragraph(block)?.format);
        let num = f.list?;
        self.list_definition(num)?;
        Some((num, f.list_level.unwrap_or(0).min(8)))
    }

    /// The paragraphs of a story up to `at`, and from it on.
    fn around(&self, at: BlockId) -> Result<(Vec<BlockId>, Vec<BlockId>), DocError> {
        let story = self.story(at).ok_or(DocError::NoBlock(at))?;
        let mut before = self.blocks_within(story);
        let i = before.iter().position(|b| *b == at);
        let after = before.split_off(i.ok_or(DocError::NoBlock(at))?);
        Ok((before, after))
    }

    /// Gives list `num` to those of `blocks` that are in list `was`.
    fn relist(&self, blocks: &[BlockId], was: u32, num: u32) -> Vec<DocOp> {
        let mut out = Vec::new();
        for &block in blocks {
            let Some((_, level)) = self.list_of(block).filter(|l| l.0 == was) else {
                continue;
            };
            let mut props = vec![ParaProp::List(Some(num))];
            // The level too, if both came from the style.
            if self
                .paragraph(block)
                .is_some_and(|p| p.format.list.is_none())
            {
                props.push(ParaProp::ListLevel(Some(level)));
            }
            out.push(DocOp::FormatParagraph { block, props });
        }
        out
    }

    /// Starts the list of the paragraph `at` again with `start` there; the
    /// paragraphs of the list that follow go on from it.
    pub fn restart_list(&self, at: BlockId, start: u32) -> Result<Vec<DocOp>, DocError> {
        let (num, level) = self.list_of(at).ok_or(DocError::NoList(at))?;
        let (before, after) = self.around(at)?;
        let mut def = self.numbering.nums[&num].clone();
        def.start_overrides = [(level, start)].into();
        let used = |b: &BlockId| self.list_of(*b).is_some_and(|l| l.0 == num);
        if !before.iter().any(used) {
            // The instance starts here already.
            return Ok(vec![DocOp::SetNum {
                id: num,
                def: Some(def),
            }]);
        }
        def.origin = None;
        let id = self.new_num();
        let mut ops = vec![DocOp::SetNum { id, def: Some(def) }];
        ops.extend(self.relist(&after, num, id));
        Ok(ops)
    }

    /// Lets the list that starts at `at` go on from the one before it; both
    /// have numbers, or both bullets. Empty if there is none before, or if
    /// the list goes on already.
    pub fn continue_list(&self, at: BlockId) -> Result<Vec<DocOp>, DocError> {
        let (num, level) = self.list_of(at).ok_or(DocError::NoList(at))?;
        let (before, after) = self.around(at)?;
        let bullet = |num: u32, level: u8| {
            let level = self.list_level(num, level);
            level.is_some_and(|l| l.format == NumFormat::Bullet)
        };
        let mut last = None;
        for b in before.iter().rev() {
            match self.list_of(*b) {
                Some((n, _)) if n == num => return Ok(Vec::new()),
                Some((n, l)) if last.is_none() && bullet(n, l) == bullet(num, level) => {
                    last = Some(n);
                }
                _ => {}
            }
        }
        Ok(last.map_or(Vec::new(), |to| self.relist(&after, num, to)))
    }

    /// Changes a level of a list: its format, label, start or indents. All
    /// lists with the same definition change, as in Word.
    pub fn set_list_level(&self, num: u32, level: u8, new: Level) -> Result<Vec<DocOp>, DocError> {
        let i = usize::from(level);
        let own = self.numbering.nums.get(&num);
        let own = own.ok_or(DocError::NoNumbering(num))?;
        if own.levels.contains_key(&level) {
            let mut own = own.clone();
            own.levels.insert(level, new);
            return Ok(vec![DocOp::SetNum {
                id: num,
                def: Some(own),
            }]);
        }
        let (id, def) = self
            .list_definition(num)
            .ok_or(DocError::NoNumbering(num))?;
        if i >= def.levels.len() {
            return Err(DocError::BadLevel(level));
        }
        let mut def = def.clone();
        def.levels[i] = new;
        Ok(vec![DocOp::SetAbstractNum { id, def: Some(def) }])
    }

    /// Numbers the headings through their styles, `Heading 1` with the first
    /// level and so on; [`ListPreset::Headings`] has the usual levels. A
    /// heading style that is missing is made.
    pub fn number_headings(&self, mut levels: Vec<Level>) -> Vec<DocOp> {
        levels.truncate(9);
        let mut styles = Vec::new();
        for (i, l) in levels.iter_mut().enumerate() {
            let name = format!("heading {}", i + 1);
            let there = self.style_named(&name).cloned();
            if let Some(style) = there.or_else(|| self.builtin_style(&name)) {
                l.style = Some(style.id.clone());
                styles.push((style, i as u8));
            }
        }
        let (num, mut ops) = self.add_list(levels);
        for (mut style, level) in styles {
            style.para.list = Some(num);
            style.para.list_level = (level > 0).then_some(level);
            // The indent is the level's.
            style.para.indent_left = None;
            style.para.indent_first = None;
            ops.push(DocOp::SetStyle {
                id: style.id.clone(),
                style: Some(style),
            });
        }
        ops
    }
}
