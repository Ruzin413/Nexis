//! Plain-text editing core for the spike: buffer, wrapping, cursor, selection,
//! input-method composition. No UI dependency; the app forwards events here
//! and paints `display_list`.

use std::ops::Range;

use ed_render::{DisplayList, Point, Rect};
use ed_text::Shaper;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    LineStart,
    LineEnd,
    DocStart,
    DocEnd,
}

/// Positions are UTF-8 byte offsets into the whole text. Paragraphs end with
/// `\n`. The `_utf16` methods exist because GPUI's input handler counts UTF-16.
pub struct Editor<S: Shaper> {
    #[allow(dead_code)]
    shaper: S,
}

#[allow(unused_variables)]
impl<S: Shaper> Editor<S> {
    pub fn new(shaper: S, text: &str, font_size: f32) -> Self {
        Self { shaper }
    }
    pub fn shaper(&self) -> &S {
        &self.shaper
    }
    pub fn text(&self) -> String {
        todo!()
    }
    pub fn text_in(&self, range: Range<usize>) -> String {
        todo!()
    }
    /// Wrap width and viewport height, in logical pixels.
    pub fn set_viewport(&mut self, width: f32, height: f32) {
        todo!()
    }
    pub fn scroll_by(&mut self, dy: f32) {
        todo!()
    }

    /// Replace the selection (or the composition, if any) and end composition.
    pub fn insert(&mut self, text: &str) {
        todo!()
    }
    pub fn backspace(&mut self) {
        todo!()
    }
    pub fn delete_forward(&mut self) {
        todo!()
    }
    pub fn move_cursor(&mut self, motion: Motion, extend: bool) {
        todo!()
    }
    pub fn click(&mut self, at: Point, extend: bool) {
        todo!()
    }
    pub fn select_word_at(&mut self, at: Point) {
        todo!()
    }
    pub fn select_all(&mut self) {
        todo!()
    }
    /// `(anchor, head)`; the cursor is at `head`.
    pub fn selection(&self) -> (usize, usize) {
        todo!()
    }

    // Input method support, shaped after GPUI's `EntityInputHandler`.
    pub fn replace_utf16(&mut self, range: Option<Range<usize>>, text: &str) {
        todo!()
    }
    pub fn compose_utf16(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        todo!()
    }
    pub fn end_composition(&mut self) {
        todo!()
    }
    pub fn composition_utf16(&self) -> Option<Range<usize>> {
        todo!()
    }
    pub fn selection_utf16(&self) -> (Range<usize>, /* reversed */ bool) {
        todo!()
    }
    pub fn text_utf16(&self, range: Range<usize>) -> String {
        todo!()
    }
    /// Viewport coordinates, for placing the candidate window.
    pub fn bounds_utf16(&self, range: Range<usize>) -> Option<Rect> {
        todo!()
    }
    pub fn offset_utf16_at(&self, at: Point) -> usize {
        todo!()
    }

    /// Only what is visible: selection, text, composition underline, cursor.
    pub fn display_list(&mut self) -> DisplayList {
        todo!()
    }
}
