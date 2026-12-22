//! Changes to the pages of a document: turning, deleting, moving, and adding
//! new ones or those of another file.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::Error;
use crate::document::{Document, INHERITED, Inherited, PageNode, Rect};
use crate::object::{Dict, Object, Reference, Source};

/// Deeper page trees are damaged.
const MAX_DEPTH: usize = 64;

/// How far a value may lie in others that belong to one object.
const MAX_NESTING: usize = 100;

impl Document {
    /// The object number of a page. A page that is no object of its own, as
    /// in some damaged files, becomes one.
    pub(crate) fn page_number(&mut self, index: usize) -> Result<u32, Error> {
        let node = self.pages().get(index).ok_or(Error::NoSuchPage(index))?;
        if let Object::Reference(reference) = node.object {
            return Ok(reference.number);
        }
        self.rebuild_tree()?;
        let node = self.pages().get(index).ok_or(Error::NoSuchPage(index))?;
        let number = node.object.as_reference().map(|reference| reference.number);
        number.ok_or(Error::Damaged("a page is missing"))
    }

    /// The dictionary of a page with all that it inherits written down.
    fn whole_page(&self, index: usize) -> Result<Dict, Error> {
        let page = self.page(index)?;
        let mut dict = page.dict;
        let node = &self.pages()[index];
        for (key, value) in INHERITED.iter().zip(&node.inherited.values) {
            if let (None, Some(value)) = (dict.get(key), value) {
                dict.set(key, (**value).clone());
            }
        }
        // So that it takes nothing from its new place.
        let sides = |r: &Rect| Object::numbers(&[r.x0, r.y0, r.x1, r.y1]);
        for (key, value) in [
            ("Resources", Object::Dict(Dict::default())),
            ("MediaBox", sides(&page.media_box)),
            ("CropBox", sides(&page.crop_box)),
            ("Rotate", Object::Int(page.rotation.into())),
        ] {
            if dict.get(key).is_none() {
                dict.set(key, value);
            }
        }
        Ok(dict)
    }

    /// Puts all pages into one new list, for trees that are damaged.
    fn rebuild_tree(&mut self) -> Result<(), Error> {
        let mut catalog = self.catalog()?;
        let root = self.new_number();
        let mut kids = Vec::new();
        for index in 0..self.pages().len() {
            let mut dict = self.whole_page(index)?;
            dict.set("Parent", Object::reference(root));
            let object = match self.pages()[index].object {
                Object::Reference(reference) if !kids.contains(&Object::Reference(reference)) => {
                    self.replace(reference.number, Object::Dict(dict));
                    Object::Reference(reference)
                }
                _ => self.add(Object::Dict(dict)),
            };
            self.pages_mut()[index] = PageNode {
                object: object.clone(),
                inherited: Inherited::default(),
            };
            kids.push(object);
        }
        let mut dict = Dict::default();
        dict.set("Type", Object::name("Pages"));
        dict.set("Count", Object::Int(kids.len() as i64));
        dict.set("Kids", Object::Array(kids));
        self.replace(root, Object::Dict(dict));
        catalog.set("Pages", Object::reference(root));
        self.set_catalog(catalog);
        Ok(())
    }

    pub(crate) fn set_catalog(&mut self, catalog: Dict) {
        let root = self.trailer().get("Root").and_then(Object::as_reference);
        match root {
            Some(root) => self.replace(root.number, Object::Dict(catalog)),
            None => {
                let root = self.add(Object::Dict(catalog));
                self.set_trailer("Root", root);
            }
        }
    }

    fn dict_of(&self, number: u32) -> Option<Dict> {
        match self.object(number) {
            Ok(Object::Dict(dict)) => Some(dict),
            _ => None,
        }
    }

    /// The node of the tree that a page hangs on, and where in its list.
    fn place_in_tree(&self, index: usize) -> Option<(u32, usize)> {
        let object = &self.pages().get(index)?.object;
        let page = self.dict_of(object.as_reference()?.number)?;
        let parent = page.get("Parent")?.as_reference()?.number;
        let node = self.dict_of(parent)?;
        let kids = self.lookup(&node, "Kids").ok()?;
        // A page may be listed more than once.
        let same = |node: &PageNode| node.object.as_reference() == object.as_reference();
        let before = self.pages()[..index]
            .iter()
            .filter(|node| same(node))
            .count();
        let kids = kids.as_array()?.iter().enumerate();
        let mut found = kids.filter(|(_, kid)| *kid == object);
        found.nth(before).map(|(place, _)| (parent, place))
    }

    /// Changes the list of a node and the counts of all nodes above it.
    fn change_kids(
        &mut self,
        node: u32,
        more: i64,
        change: impl FnOnce(&mut Vec<Object>),
    ) -> Result<(), Error> {
        const DAMAGED: Error = Error::Damaged("the page tree is damaged");
        let dict = self.dict_of(node).ok_or(DAMAGED)?;
        let kids = self.lookup(&dict, "Kids")?;
        let mut kids = kids.as_array().ok_or(DAMAGED)?.to_vec();
        change(&mut kids);
        let is_empty = kids.is_empty();
        let mut next = Some((node, dict, Some(kids)));
        let mut depth = 0;
        while let Some((number, mut dict, kids)) = next.take() {
            depth += 1;
            if depth > MAX_DEPTH {
                return Err(DAMAGED);
            }
            if let Some(kids) = kids {
                dict.set("Kids", Object::Array(kids));
            }
            let count = self.lookup(&dict, "Count")?.as_int().unwrap_or(0);
            dict.set("Count", Object::Int((count + more).max(0)));
            let parent = dict.get("Parent").and_then(Object::as_reference);
            self.replace(number, Object::Dict(dict));
            if let Some(parent) = parent {
                let dict = self.dict_of(parent.number).ok_or(DAMAGED)?;
                let mut kids = None;
                // Some readers trip over a node without pages.
                if depth == 1 && is_empty {
                    let own = Object::reference(number);
                    let old = self.lookup(&dict, "Kids")?;
                    let old = old.as_array().unwrap_or_default().iter();
                    let left: Vec<Object> = old.filter(|kid| **kid != own).cloned().collect();
                    if !left.is_empty() {
                        kids = Some(left);
                    }
                }
                next = Some((parent.number, dict, kids));
            }
        }
        Ok(())
    }

    /// Like [`Self::place_in_tree`], after a repair if need be.
    fn place(&mut self, index: usize) -> Result<(u32, usize), Error> {
        if let Some(place) = self.place_in_tree(index) {
            return Ok(place);
        }
        self.rebuild_tree()?;
        self.place_in_tree(index)
            .ok_or(Error::Damaged("the page tree is damaged"))
    }

    /// Hangs a page into the tree so that it is the one at `index`.
    fn attach(&mut self, index: usize, number: u32) -> Result<(), Error> {
        let count = self.pages().len();
        let (parent, place) = if count == 0 {
            self.rebuild_tree()?;
            let root = self.catalog()?.get("Pages").and_then(Object::as_reference);
            (root.map_or(0, |root| root.number), 0)
        } else if index < count {
            self.place(index)?
        } else {
            let (parent, place) = self.place(count - 1)?;
            (parent, place + 1)
        };
        let object = Object::reference(number);
        let mut dict = self
            .dict_of(number)
            .ok_or(Error::Damaged("a page is missing"))?;
        dict.set("Parent", Object::reference(parent));
        self.replace(number, Object::Dict(dict));
        self.change_kids(parent, 1, |kids| {
            kids.insert(place.min(kids.len()), object.clone());
        })?;
        let node = PageNode {
            object,
            inherited: Inherited::default(),
        };
        self.pages_mut().insert(index.min(count), node);
        Ok(())
    }

    /// Turns a page clockwise by a multiple of 90 degrees.
    pub fn rotate_page(&mut self, index: usize, degrees: i32) -> Result<(), Error> {
        let number = self.page_number(index)?;
        let page = self.page(index)?;
        let turned = (i64::from(page.rotation) + i64::from(degrees)).rem_euclid(360) / 90 * 90;
        let mut dict = page.dict;
        dict.set("Rotate", Object::Int(turned));
        self.replace(number, Object::Dict(dict));
        Ok(())
    }

    /// Takes a page out. A document keeps at least one page.
    pub fn delete_page(&mut self, index: usize) -> Result<(), Error> {
        if index >= self.pages().len() {
            return Err(Error::NoSuchPage(index));
        }
        if self.pages().len() == 1 {
            return Err(Error::LastPage);
        }
        let (parent, place) = self.place(index)?;
        self.change_kids(parent, -1, |kids| {
            kids.remove(place);
        })?;
        self.pages_mut().remove(index);
        Ok(())
    }

    /// Moves a page so that it is the one at `to` afterwards.
    pub fn move_page(&mut self, from: usize, to: usize) -> Result<(), Error> {
        let count = self.pages().len();
        for index in [from, to] {
            if index >= count {
                return Err(Error::NoSuchPage(index));
            }
        }
        if from == to {
            return Ok(());
        }
        let number = self.page_number(from)?;
        let dict = self.whole_page(from)?;
        self.delete_page(from)?;
        self.replace(number, Object::Dict(dict));
        self.attach(to, number)
    }

    /// Inserts an empty page that is then the one at `index`.
    pub fn insert_blank_page(
        &mut self,
        index: usize,
        width: f64,
        height: f64,
    ) -> Result<(), Error> {
        if index > self.pages().len() {
            return Err(Error::NoSuchPage(index));
        }
        let side = |v: f64| {
            if v.is_finite() {
                v.clamp(3.0, 14_400.0)
            } else {
                612.0
            }
        };
        let mut dict = Dict::default();
        dict.set("Type", Object::name("Page"));
        dict.set(
            "MediaBox",
            Object::numbers(&[0.0, 0.0, side(width), side(height)]),
        );
        dict.set("Resources", Object::Dict(Dict::default()));
        // Not those of the pages around it.
        dict.set(
            "CropBox",
            dict.get("MediaBox").cloned().unwrap_or(Object::Null),
        );
        dict.set("Rotate", Object::Int(0));
        let number = self.new_number();
        self.replace(number, Object::Dict(dict));
        self.attach(index, number)
    }

    /// Inserts copies of pages of another document, or of this one, before
    /// the page at `index`. With all pages of a file this merges the two.
    /// Form fields come along; bookmarks do not.
    pub fn insert_pages(
        &mut self,
        index: usize,
        other: &Document,
        pages: &[usize],
    ) -> Result<(), Error> {
        if index > self.pages().len() {
            return Err(Error::NoSuchPage(index));
        }
        if self.pages().len() + pages.len() > self.limits().pages {
            return Err(Error::LimitExceeded("it has too many pages"));
        }
        if let Some(&page) = pages.iter().find(|page| **page >= other.pages().len()) {
            return Err(Error::NoSuchPage(page));
        }
        let mut numbers = vec![0; pages.len()];
        // A page that is asked for again needs its own annotations, so it
        // waits for the next round.
        let mut waiting: Vec<usize> = (0..pages.len()).collect();
        while !waiting.is_empty() {
            let mut taken = HashSet::new();
            let (round, rest) = waiting.into_iter().partition(|&at| taken.insert(pages[at]));
            waiting = rest;
            self.import_round(other, pages, round, &mut numbers)?;
        }
        for (offset, number) in numbers.into_iter().enumerate() {
            self.attach(index + offset, number)?;
        }
        Ok(())
    }

    /// Copies the pages at the places `round` of the list `pages`, which are
    /// all different.
    fn import_round(
        &mut self,
        other: &Document,
        pages: &[usize],
        round: Vec<usize>,
        numbers: &mut [u32],
    ) -> Result<(), Error> {
        let mut import = Import::new(self, other);
        for &at in &round {
            numbers[at] = self.new_number();
            if let Object::Reference(reference) = other.pages()[pages[at]].object {
                import.numbers.insert(reference.number, numbers[at]);
            }
        }
        let mut annotated = Vec::new();
        for at in round {
            let mut dict = other.whole_page(pages[at])?;
            annotated.push(other.annotation_dicts(&dict));
            for key in ["Parent", "B"] {
                dict.remove(key);
            }
            // The list itself is not to be shared either.
            if let Ok(list @ Object::Array(_)) = other.lookup(&dict, "Annots") {
                dict.set("Annots", list);
            }
            let object = import.value(self, &Object::Dict(dict), 0);
            self.replace(numbers[at], object);
        }
        import.finish(self)?;
        self.import_fields(other, &annotated, &mut import)?;
        self.import_layers(other, &import.numbers)
    }

    /// Keeps layers of copied pages switched off that were off.
    fn import_layers(
        &mut self,
        other: &Document,
        numbers: &HashMap<u32, u32>,
    ) -> Result<(), Error> {
        let properties = |document: &Document| {
            let catalog = document.catalog().ok()?;
            match document.lookup(&catalog, "OCProperties") {
                Ok(Object::Dict(dict)) => Some(dict),
                _ => None,
            }
        };
        let list = |document: &Document, dict: &Dict, key: &str| -> Vec<Object> {
            let list = document.lookup(dict, key).unwrap_or(Object::Null);
            list.as_array().unwrap_or_default().to_vec()
        };
        let state = |document: &Document, dict: &Dict| match document.lookup(dict, "D") {
            Ok(Object::Dict(state)) => state,
            _ => Dict::default(),
        };
        let Some(theirs) = properties(other) else {
            return Ok(());
        };
        let copied = |groups: Vec<Object>| {
            groups.into_iter().filter_map(|group| {
                let number = group.as_reference()?.number;
                let new = *numbers.get(&number)?;
                (new != number).then_some(Object::reference(new))
            })
        };
        let groups: Vec<Object> = copied(list(other, &theirs, "OCGs")).collect();
        if groups.is_empty() {
            return Ok(());
        }
        let mut own = properties(self).unwrap_or_default();
        let mut all = list(self, &own, "OCGs");
        all.extend(groups);
        let mut view = state(self, &own);
        let mut off = list(self, &view, "OFF");
        off.extend(copied(list(other, &state(other, &theirs), "OFF")));
        view.set("OFF", Object::Array(off));
        own.set("OCGs", Object::Array(all));
        own.set("D", Object::Dict(view));
        let mut catalog = self.catalog()?;
        catalog.set("OCProperties", Object::Dict(own));
        self.set_catalog(catalog);
        Ok(())
    }
}

/// Copies objects of another file.
pub(crate) struct Import<'a> {
    other: &'a Document,
    /// The new number of each object that was copied or will be.
    pub numbers: HashMap<u32, u32>,
    waiting: VecDeque<u32>,
    /// The pages of the other file.
    pages: HashSet<u32>,
    /// The pages of this file, if both are versions of one.
    own_pages: Option<HashSet<u32>>,
}

fn page_numbers(document: &Document) -> HashSet<u32> {
    let pages = document.pages().iter();
    pages
        .filter_map(|page| Some(page.object.as_reference()?.number))
        .collect()
}

impl<'a> Import<'a> {
    pub fn new(document: &Document, other: &'a Document) -> Self {
        let is_same = document.has_same_file(other);
        Self {
            other,
            numbers: HashMap::new(),
            waiting: VecDeque::new(),
            pages: page_numbers(other),
            own_pages: is_same.then(|| page_numbers(document)),
        }
    }

    /// Whether an object of another version of the same file can serve both.
    /// Editing changes only annotations and fields.
    fn is_shared(&self, document: &Document, number: u32) -> bool {
        let Some(own_pages) = &self.own_pages else {
            return false;
        };
        if self.pages.contains(&number) {
            return own_pages.contains(&number);
        }
        let changed = |document: &Document| document.changed().contains_key(&number);
        changed(document) == changed(self.other)
            && match self.other.object(number) {
                Ok(Object::Dict(dict)) => ["Rect", "FT", "Kids", "T"]
                    .iter()
                    .all(|key| dict.get(key).is_none()),
                Ok(_) => true,
                Err(_) => false,
            }
    }

    /// A value with its references changed to those of the copies.
    pub fn value(&mut self, document: &Document, value: &Object, depth: usize) -> Object {
        if depth > MAX_NESTING {
            return Object::Null;
        }
        match value {
            Object::Reference(Reference { number, .. }) => {
                if let Some(new) = self.numbers.get(number) {
                    return Object::reference(*new);
                }
                if self.is_shared(document, *number) {
                    self.numbers.insert(*number, *number);
                    return value.clone();
                }
                // Pages that stay behind would bring all others along.
                if self.pages.contains(number) {
                    return Object::Null;
                }
                let new = document.new_number();
                self.numbers.insert(*number, new);
                self.waiting.push_back(*number);
                Object::reference(new)
            }
            Object::Array(items) => {
                let items = items
                    .iter()
                    .map(|item| self.value(document, item, depth + 1));
                Object::Array(items.collect())
            }
            Object::Dict(dict) => Object::Dict(self.dict(document, dict, depth)),
            Object::Stream(stream) => {
                let mut copy = stream.clone();
                copy.dict = self.dict(document, &stream.dict, depth);
                match copy.source {
                    Source::Memory(_) => {}
                    // The same data in memory, without a copy.
                    Source::File => copy.source = Source::Memory(self.other.shared_data()),
                    Source::Protected { .. } => {
                        let data = self.other.raw(stream).into_owned();
                        (copy.offset, copy.length) = (0, data.len());
                        copy.source = Source::Memory(data.into());
                    }
                }
                Object::Stream(copy)
            }
            other => other.clone(),
        }
    }

    fn dict(&mut self, document: &Document, dict: &Dict, depth: usize) -> Dict {
        let entries = dict.entries.iter();
        let entries = entries.filter(|(key, _)| key != b"StructParent" && key != b"StructParents");
        let entries = entries
            .map(|(key, value)| (key.clone(), self.value(document, value, depth + 1)))
            .collect();
        Dict { entries }
    }

    /// Copies all objects that were referred to.
    pub fn finish(&mut self, document: &mut Document) -> Result<(), Error> {
        while let Some(number) = self.waiting.pop_front() {
            let object = match self.other.object(number) {
                // The page tree and the catalog are not for copying.
                Ok(Object::Dict(dict)) if dict.is_type("Pages") || dict.is_type("Catalog") => {
                    Object::Null
                }
                Ok(object) => self.value(document, &object, 0),
                Err(error @ Error::LimitExceeded(_)) => return Err(error),
                Err(_) => Object::Null,
            };
            document.replace(self.numbers[&number], object);
        }
        Ok(())
    }
}
