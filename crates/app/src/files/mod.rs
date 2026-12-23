//! Opening and saving files, unsaved-changes questions, recent files and
//! crash recovery.
//!
//! Everything but [`window`] works without a window and is tested so.

pub mod disk;
pub mod folders;
pub mod form;
pub mod guard;
pub mod instructions;
pub mod link;
pub mod recent;
pub mod recovery;
pub mod sheet_file;
pub mod slides_file;
pub mod templates;
pub mod window;
pub mod word_file;

#[cfg(test)]
pub(crate) mod testdir;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ed_store::Store;

pub use folders::documents;

/// Where the files side keeps its data: the recent list and recovery
/// copies in the store, session locks in a folder.
pub struct Setup {
    pub store: Arc<Mutex<Store>>,
    /// `None` when the store lives only in memory.
    pub sessions: Option<PathBuf>,
    /// Why recent files and recovery copies cannot be kept, if they cannot.
    pub problem: Option<String>,
}

impl Setup {
    /// Opens the store file in `data_dir`, or an in-memory store when there
    /// is no folder or it fails. `checked` says that this process has just
    /// opened the same file and found it sound.
    pub fn open(data_dir: Option<&Path>, checked: bool) -> Setup {
        let opened = data_dir.ok_or(None::<String>).and_then(|dir| {
            std::fs::create_dir_all(dir).map_err(|e| Some(e.to_string()))?;
            let file = dir.join(crate::ai::settings::STORE_FILE);
            let store = if checked {
                Store::open_again(file)
            } else {
                Store::open(file)
            };
            store.map_err(|e| Some(e.to_string()))
        });
        match opened {
            Ok(store) => Setup {
                store: Arc::new(Mutex::new(store)),
                sessions: data_dir.map(|d| d.join("sessions")),
                problem: None,
            },
            Err(why) => Setup::in_memory(why.map(|why| {
                format!(
                    "Recent files and recovery copies cannot be kept, so they last until Nexis closes: {why}"
                )
            })),
        }
    }

    /// Without a file, because of `problem`.
    pub fn in_memory(problem: Option<String>) -> Setup {
        let store = Store::in_memory().expect("an in-memory SQLite database");
        Setup {
            store: Arc::new(Mutex::new(store)),
            sessions: None,
            problem,
        }
    }
}
