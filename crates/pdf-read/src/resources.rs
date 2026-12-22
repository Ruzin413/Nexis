//! Resource dictionaries.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::document::Document;
use crate::object::{Dict, Object};

/// A resource dictionary that resolves each category once.
pub struct Resources {
    dict: Dict,
    categories: RefCell<HashMap<&'static str, Rc<Dict>>>,
}

impl Resources {
    pub fn new(dict: Dict) -> Self {
        Self {
            dict,
            categories: RefCell::default(),
        }
    }

    /// The resource `name` of one category, not resolved.
    pub fn find(&self, document: &Document, category: &'static str, name: &[u8]) -> Option<Object> {
        let mut categories = self.categories.borrow_mut();
        let dict = categories.entry(category).or_insert_with(|| {
            Rc::new(match document.lookup(&self.dict, category) {
                Ok(Object::Dict(dict)) => dict,
                _ => Dict::default(),
            })
        });
        dict.get_bytes(name).cloned()
    }
}

pub type Cache<T> = RefCell<HashMap<Vec<u8>, Option<T>>>;

/// The cached value for `name`, which `load` finds the first time.
pub fn cached<T: Clone, E>(
    cache: &Cache<T>,
    name: &[u8],
    load: impl FnOnce() -> Result<Option<T>, E>,
) -> Result<Option<T>, E> {
    if let Some(known) = cache.borrow().get(name) {
        return Ok(known.clone());
    }
    let value = load()?;
    cache.borrow_mut().insert(name.to_vec(), value.clone());
    Ok(value)
}
