//! All tests in one program, which links once. The measurements in
//! `speed.rs` have their own, because they run alone.

#[path = "../common/mod.rs"]
mod common;

mod dates;
mod eval;
mod excel;
mod forecast;
mod functions;
mod graph;
mod lambda;
mod names;
mod parse;
mod props;
mod reshape;
mod rewrite;
mod shared;
mod spill;
mod tables;
mod what_if;
