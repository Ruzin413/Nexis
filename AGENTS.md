# Rules for agents working in this repository

Read `Plan.md` first. It is the source of truth for what we build and why.

## Working together

- Several agents work in this same checkout at once. You own the crate named in
  your task. Do not edit other crates, `Plan.md`, this file or the root
  `Cargo.toml`. If you need a change there, say so in your final report.
- Public types already in `render`, `text`, `editor` and `model` are contracts
  other agents code against. Add to them if you own the crate; do not rename or
  change what exists.
- Keep the tree compiling: everybody builds on your crate. When you add a field
  or variant to a public type, make the small changes other crates need for it
  (a match arm, `..Default::default()`) in the same step; that is the one edit
  allowed in them. New code that does not compile yet stays out of the module
  tree (no `mod` line). Check with `cargo check -p <crates that use yours>`.
- Run your tests as soon as they can build, not at the end.
- Do not commit, push, stash, reset, checkout or switch branches.
- Start no further agents.

## Building

- The PC has 8 GB of RAM. Build and test only your own crate:
  `cargo test -p ed-<crate>`. Never `--workspace`, never `--release`, never
  `cargo clean`. Cargo may wait for another agent's build lock: let it wait.
- If `cargo` is not found, use `~/.cargo/bin/cargo`
  (`%USERPROFILE%\.cargo\bin\cargo.exe`).
- Dependencies are limited to the ones in your crate's `Cargo.toml`.
- Before you finish: `cargo fmt -p`, `cargo clippy -p ... --all-targets` without
  warnings, and tests passing.

## Code

- Languages: English and Devanagari. Nothing may assume one char is one
  letter or one column. Text in other scripts must survive opening and saving.

- Engine crates have no UI dependency.
- Parsers get untrusted files: return errors, never panic, no unbounded
  allocation from a length field, and add a proptest that feeds random bytes.
- No `unsafe`. Simple and direct; comments only for what the code cannot say.
- Tests must check behaviour against known-good values, not against the code's
  own output.

## Speed

- Nexis must feel faster than Office, on a PC with 8 GB of RAM.
- Work done per key press, scroll or frame depends on what is visible or
  changed, never on the size of the document. No whole-document clone, layout
  or recalculation there; cache, and invalidate only what changed.
- Choose the right algorithm and data structure first: no accidental O(n²), no
  needless copies or allocations in loops.
- Measure before tuning, on a large input (10,000 paragraphs, 100,000 cells,
  200 slides), and give the numbers in your report. Correct and simple still
  come first: no clever code without a measured gain.

## Final report

Under 25 lines: what works, what does not, the exact test result line, anything
you needed changed in another crate, and what you did not verify.
