//! Operations on the sections of a presentation. There are few, so one
//! operation gives the presentation its whole list; slides are moved by
//! themselves.

use super::SlideOp;
use crate::slides::*;

/// What the slides before the first section are called, as in PowerPoint.
const FIRST: &str = "Default Section";

impl Presentation {
    pub(super) fn replace_sections(&mut self, new: &[Section]) -> Result<SlideOp, SlideError> {
        let slides: usize = new.iter().map(Section::len).sum();
        if !new.is_empty() && slides != self.order.len() {
            return Err(SlideError::BadSection(None));
        }
        let mut chars = new.iter().flat_map(|s| s.name.chars().chain(s.id.chars()));
        if let Some(c) = chars.find(|c| !slide_char(*c) || *c == '\n') {
            return Err(SlideError::BadChar(c));
        }
        let old = std::mem::replace(&mut self.sections, new.to_vec());
        Ok(SlideOp::SetSections(old))
    }

    /// Starts a section with the slide at `index`; the slides before it stay
    /// in theirs. `None` when a section starts there already.
    pub fn add_section(&self, index: usize, name: &str) -> Option<SlideOp> {
        let count = self.order.len();
        if index >= count {
            return None;
        }
        if self.sections.is_empty() {
            let mut all = Vec::new();
            if index > 0 {
                all.push(Section::new(FIRST, index));
            }
            all.push(Section::new(name, count - index));
            return Some(SlideOp::SetSections(all));
        }
        let ranges = self.sections();
        let i = ranges.iter().position(|(_, r)| r.contains(&index))?;
        let r = ranges[i].1.clone();
        if r.start == index {
            return None;
        }
        let mut all = self.sections.clone();
        all[i] = all[i].with_len(index - r.start);
        all.insert(i + 1, Section::new(name, r.end - index));
        Some(SlideOp::SetSections(all))
    }

    pub fn rename_section(&self, section: usize, name: &str) -> Option<SlideOp> {
        let mut all = self.sections.clone();
        let s = all.get_mut(section)?;
        if s.name == name {
            return None;
        }
        s.name = name.into();
        Some(SlideOp::SetSections(all))
    }

    /// Takes a section away; its slides join the one before it, those of the
    /// first the one after it.
    pub fn remove_section(&self, section: usize) -> Option<SlideOp> {
        let mut all = self.sections.clone();
        if section >= all.len() {
            return None;
        }
        let gone = all.remove(section);
        if let Some(to) = all.get_mut(section.saturating_sub(1)) {
            *to = to.with_len(to.len() + gone.len());
        }
        Some(SlideOp::SetSections(all))
    }

    /// Takes a section away with its slides.
    pub fn delete_section(&self, section: usize) -> Option<Vec<SlideOp>> {
        let (_, range) = self.sections().get(section).cloned()?;
        let mut ops: Vec<SlideOp> = self.order[range]
            .iter()
            .map(|id| SlideOp::DeleteSlide { id: *id })
            .collect();
        let mut left = self.sections.clone();
        left.remove(section);
        ops.push(SlideOp::SetSections(left));
        Some(ops)
    }

    /// Moves a section with its slides so that it is the one at `to`.
    pub fn move_section(&self, section: usize, to: usize) -> Option<Vec<SlideOp>> {
        let mut all = self.sections.clone();
        if section >= all.len() || to >= all.len() || section == to {
            return None;
        }
        let range = self.sections()[section].1.clone();
        let moved = all.remove(section);
        all.insert(to, moved);
        // The slides move while there are no sections.
        let mut ops = vec![SlideOp::SetSections(Vec::new())];
        let start: usize = all[..to].iter().map(Section::len).sum();
        let last = self.order.len().saturating_sub(1);
        for (i, id) in self.order[range.clone()].iter().enumerate() {
            let index = match start < range.start {
                true => start + i,
                // Each goes behind the ones moved before it.
                false => (start + range.len() - 1).min(last),
            };
            ops.push(SlideOp::MoveSlide {
                id: *id,
                index,
                section: None,
            });
        }
        ops.push(SlideOp::SetSections(all));
        Some(ops)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Document;

    /// Slides named by their notes, "0" and so on.
    fn deck(count: usize) -> Presentation {
        let mut pres = Presentation::new(SlideSize::default());
        let master = pres.add_master(Master::new(Default::default()));
        let layout = pres
            .add_layout(Layout {
                name: "One".into(),
                kind: None,
                master,
                background: Background::Inherit,
                shapes: Vec::new(),
                show_master_shapes: true,
                color_map: None,
                source: None,
            })
            .unwrap();
        for i in 0..count {
            let mut s = Slide::new(layout);
            s.notes = Some(i.to_string());
            pres.push_slide(s).unwrap();
        }
        pres
    }

    /// "Name:012 Other:3".
    fn shown(p: &Presentation) -> String {
        let all: Vec<String> = p
            .sections()
            .into_iter()
            .map(|(s, r)| {
                let slides = p.slide_ids()[r].iter();
                let notes = slides.map(|id| p.slide(*id).unwrap().notes.clone().unwrap());
                format!("{}:{}", s.name, notes.collect::<String>())
            })
            .collect();
        all.join(" ")
    }

    /// Applies the operations; undoing them must bring everything back.
    fn run(p: &mut Presentation, ops: Vec<SlideOp>) {
        let before = p.clone();
        let undo: Vec<SlideOp> = ops.iter().map(|op| p.apply(op).unwrap()).collect();
        let after = p.clone();
        let redo: Vec<SlideOp> = undo.iter().rev().map(|op| p.apply(op).unwrap()).collect();
        assert_eq!(*p, before);
        for op in redo.iter().rev() {
            p.apply(op).unwrap();
        }
        assert_eq!(*p, after);
    }

    fn sectioned() -> Presentation {
        let mut p = deck(6);
        for (at, name) in [(1, "A"), (3, "B"), (4, "C")] {
            let op = p.add_section(at, name).unwrap();
            run(&mut p, vec![op]);
        }
        p
    }

    #[test]
    fn sections_start_at_a_slide() {
        let mut p = sectioned();
        assert_eq!(shown(&p), "Default Section:0 A:12 B:3 C:45");
        assert_eq!(p.add_section(3, "again"), None);
        assert_eq!(p.add_section(6, "past the end"), None);
        let op = p.rename_section(1, "भाग १").unwrap();
        run(&mut p, vec![op]);
        assert_eq!(shown(&p), "Default Section:0 भाग १:12 B:3 C:45");
        assert_eq!(p.rename_section(1, "भाग १"), None);

        let mut p = deck(2);
        let op = p.add_section(0, "All").unwrap();
        run(&mut p, vec![op]);
        assert_eq!(shown(&p), "All:01");
    }

    #[test]
    fn removed_sections_leave_their_slides() {
        let mut p = sectioned();
        let op = p.remove_section(2).unwrap();
        run(&mut p, vec![op]);
        assert_eq!(shown(&p), "Default Section:0 A:123 C:45");
        let op = p.remove_section(0).unwrap();
        run(&mut p, vec![op]);
        assert_eq!(shown(&p), "A:0123 C:45");
        let ops = p.delete_section(0).unwrap();
        run(&mut p, ops);
        assert_eq!(shown(&p), "C:45");
        let op = p.remove_section(0).unwrap();
        run(&mut p, vec![op]);
        assert_eq!((shown(&p).as_str(), p.slide_ids().len()), ("", 2));
        assert_eq!(p.remove_section(0), None);
    }

    #[test]
    fn sections_move_with_their_slides() {
        for (from, to, want) in [
            (1, 3, "Default Section:0 B:3 C:45 A:12"),
            (1, 2, "Default Section:0 B:3 A:12 C:45"),
            (3, 0, "C:45 Default Section:0 A:12 B:3"),
            (0, 3, "A:12 B:3 C:45 Default Section:0"),
            (2, 1, "Default Section:0 B:3 A:12 C:45"),
        ] {
            let mut p = sectioned();
            let ops = p.move_section(from, to).unwrap();
            run(&mut p, ops);
            assert_eq!(shown(&p), want, "{from} to {to}");
        }
        assert_eq!(sectioned().move_section(1, 4), None);
    }

    #[test]
    fn a_list_that_does_not_cover_the_slides_is_refused() {
        let mut p = sectioned();
        let short = SlideOp::SetSections(vec![Section::new("x", 5)]);
        assert_eq!(p.apply(&short), Err(SlideError::BadSection(None)));
        let line = SlideOp::SetSections(vec![Section::new("a\nb", 6)]);
        assert_eq!(p.apply(&line), Err(SlideError::BadChar('\n')));
        // A GUID in braces, as PowerPoint writes them.
        let id = Section::new("x", 1).id;
        assert_eq!((id.len(), &id[0..1], &id[37..]), (38, "{", "}"));
        assert_eq!(id.matches('-').count(), 4);
    }
}
