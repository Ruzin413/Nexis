//! Pictures that are wanted: the user is asked where each comes from, and
//! it is brought into its place.

mod card;
mod choice;
mod desk;
mod fitting;

use ed_grid::SheetView;
use gpui::EventEmitter;

use crate::deck::SlidesView;
use crate::view::DocumentView;

pub use choice::within;
pub use desk::{Desk, DeskEvent, Offer, Pages};

/// The user pressed Insert > Picture there.
pub struct WantPicture;

impl EventEmitter<WantPicture> for SlidesView {}
impl EventEmitter<WantPicture> for DocumentView {}
impl EventEmitter<WantPicture> for SheetView {}

/// The one picture asked for with Insert > Picture.
pub const TITLE: &str = "Insert a picture";
