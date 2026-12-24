# Rules for agents working in this repository

Read `Plan.md` first. It is the source of truth for what we build and why.

## Working together

- Several agents work in this same checkout at once. You own the crate named in
  your task. Do not edit other crates, `Plan.md`, this file or the root
  `Cargo.toml`. If you need a change there, say so in your final report.
- Public types already in `render`, `text`, `editor` and `model` are contracts
  other agents code against. Add to them if you own the crate; do not rename or
  change what exists.
- Who builds what is in `Plan.md`, section 7, "Ribbon, tab by tab". New work goes
  into new files of your own; a file of somebody else gets only the `mod` line,
  match arm or call you need. Need more there? Write to its owner
  (`t3_thread_send`), and answer quickly when somebody writes to you.
- New crate: `Cargo.toml` and `src/lib.rs` appear in one step (make the folder
  elsewhere, then move it to `crates/`); with only one of them, all builds stop.
- Real Word, Excel and PowerPoint: use a process you started yourself and close
  only that one. Never touch a window you did not open.
- Keep the tree compiling: everybody builds on your crate. When you add a field
  or variant to a public type, make the small changes other crates need for it
  (a match arm, `..Default::default()`) in the same step; that is the one edit
  allowed in them. New code that does not compile yet stays out of the module
  tree (no `mod` line). Check with `python tools/check.py build <crates that use
  yours>`.
- Run your tests as soon as they can build, not at the end.
- Do not commit, push, stash, reset, checkout or switch branches.
- Start no further agents.

## Building

**Since 23 December 2026 nothing is built on this PC, by the user's wish.** No
queue, no `check.py`, no `cargo` except `cargo fmt -p`. `bash
target/handover/try.sh "<message>"` sends the present files to GitHub (branch
`ci/fix`), waits, and prints compile errors and failed tests; full outputs lie in
`target/github/<run>/`. It takes 6 to 18 minutes: collect repairs, read them
twice, run it in the background. What follows about the queue holds only if the
user wants builds here again.

One queue builds and tests for everybody: it builds once for all who wait and
runs each one's tests from that build. A build agent keeps it running.

- Never call `cargo` yourself, except `cargo fmt -p ed-<crate>`. Another choice
  of `-p` crates makes cargo compile GPUI again, which takes minutes and blocks
  all others. Ask the queue instead:
  - `python tools/check.py test ed-docx` builds and tests; several crates in one
    go are fine; `-- refs::` picks tests by name, `--only names` a test program.
  - `python tools/check.py build ed-docx` only compiles, tests included.
  - `python tools/check.py clippy ed-docx`
  - `python tools/check.py app` builds Nexis and prints the path of a copy to
    start; `python tools/check.py example ed-ui preview` does it for an example.
  - `python tools/check.py test ed-formula --only speed -- --include-ignored --nocapture`
    measures while nothing else is running.
  - A crate of others that does not compile now is replaced by its last version
    that did; the answer says so. Crates with several authors are divided by the
    names of the files: see `PARTS` in `tools/check.py`, and name new files so
    that they fall to you. If the queue takes the wrong part for yours, add
    `--mine sheet|formula|slides|deck|word|docx|refs|fonts|pdf|view|ai`.
  - `python tools/check.py status` shows the last result of every crate.
  - Waiting processes cost the memory a compiler needs. So only one of yours waits
    for all your questions; another one that has no answer after 50 s says `Noted`
    and ends with 4: its answer comes out of the one that waits. When that one says
    `Still waiting`, run `python tools/check.py wait` in the background. Write no
    loops of your own around the queue.
- Every two minutes, when 2 GB of memory are free, the queue compiles all files as they are now, without being
  asked. When they compile, that is the version everybody builds on. When not,
  `target/checks/errors.txt` lists the errors by owner: look there first. An
  error that stays in your file for five minutes is sent to you. So leave your
  files compiling after every edit: new code first, its `mod` line or call last.
- All tests run by themselves on the newest version that compiles; you hear only
  of tests of yours that newly fail. Ask for tests by name (`-- name`) while you
  work: they build less and go first.
- Collect your changes and ask once for a finished piece, not after every edit.
  Run the question in the background and go on writing; the answer covers the
  files as they are when the build starts, so leave them compiling.
- Dependencies are limited to the ones in your crate's `Cargo.toml`.
- Before you finish: `cargo fmt -p`, clippy without warnings, tests passing.

## Real Word, Excel and PowerPoint

`python tools/office.py out.docx` opens a file in the real app and says `clean`,
`repaired`, `refused`, `crashed` or `timed out`; `--save back.docx` and `--pdf
out.pdf` write it from there, `--run look.ps1` runs your PowerShell with
`param($app, $doc)`, and `--clean` takes personal names out of what is saved.
Use it instead of scripts of your own: agents take turns, and it ends only the
process it started. Try every kind of file you write at least once.

## Looking at Nexis itself

The user works at this PC. Never take their screen, mouse, keyboard or clipboard.
Make no sound either: a message box rings also on a hidden desktop, and so do
videos, Read Aloud and slide shows of the real Office. Never change settings of
Windows or Office, the registry included, not even for a minute.

- `python tools/window.py start <nexis.exe> [file]` opens Nexis where nobody sees
  it and prints its number; `python tools/window.py <number> click=120,60 key=ctrl+b
  "type=text" drag=10,10>90,10 shot=a.png` presses, types and takes pictures.
  `press=Bold` presses a button by its name, `names` lists the names.
  Several run at once, with no turns to wait for. This is the way to press
  buttons. Read its head for all steps; end your window when you have looked.
- `python tools/screen.py [--max 120] <command>` is only for what must be on the
  real screen: smoothness, time per key as seen. It starts when nobody touched
  the PC for two minutes, and ends at once when somebody does (exit code 5).
- Start no window in any other way: it would jump in front of the user's work.
  That holds for `nexis.exe` too: `--export=OUT` (with the equals sign) shows no
  window, a wrong option shows a message box in versions before 24 December.

## Code

- Languages: English and Devanagari. Nothing may assume one char is one
  letter or one column. Text in other scripts must survive opening and saving.

- Engine crates have no UI dependency.
- Parsers get untrusted files: return errors, never panic, no unbounded
  allocation from a length field, and add a proptest that feeds random bytes.
- No `unsafe`, except for the Windows printing calls in one file of
  `crates/print` and the call that places a window, in one file of the app. Simple and direct; comments only for what the code cannot say.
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
