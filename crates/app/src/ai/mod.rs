//! The AI chat: settings, requests on a background thread, suggestions as
//! cards, and saved chats. See Plan.md, section 6.
//!
//! Everything but [`panel`] works without a window and is tested so.

pub mod convo;
mod dashboard;
pub mod designing;
pub mod eyes;
pub mod fake;
pub mod given;
pub mod hands;
pub mod keys;
pub mod limits;
pub mod pages;
pub mod painting;
pub mod panel;
pub mod pdf;
pub mod review;
mod review_places;
pub mod rules;
pub mod runner;
pub mod runners;
pub mod saved;
pub mod settings;
pub mod sheet_hands;
mod sheet_like;
pub mod shelf;
pub mod sign_in;
pub mod trial;
mod trial_sheet;
mod trial_template;
mod trial_word;
pub mod web;
pub mod word;

#[cfg(test)]
mod tests;
