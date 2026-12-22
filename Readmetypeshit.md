# Nexis

Our own office app for Windows. It opens, edits and saves Word, Excel,
PowerPoint and PDF files in one window. Microsoft Office is not needed. It is
written from scratch in Rust; only the window library (GPUI) is not ours.

This is the list of everything done so far. State: 22 December 2026, 20:45.

| | |
|---|---|
| Started | 16 December 2026 |
| Code | about 358,000 lines of Rust in 24 parts, tests included |
| Tests | 1,981 pass, 12 fail (listed at the end) |
| Start | under 1 second, about 50 MB of memory with a small file |
| Languages | English and Devanagari (Nepali) |

## How to start it

- On this PC: `target\try\nexis.exe` (not on GitHub).
- From the code: install Rust 1.100 with the Visual Studio build tools, then
  run `cargo run -p ed-app`. The first build takes long.

## The whole app

- Start page with recent files, new document, spreadsheet and presentation.
- File page: Info with properties and earlier versions, New, Open, Save, Save
  As, Print, Export as PDF, Settings.
- Print page with a live preview, for all four kinds of file: printer, copies,
  pages, paper, scale, several pages on a sheet, black and white, handouts and
  notes.
- Autosave, and recovery of unsaved work after a crash.
- Light and dark look.
- One Settings page: look, units, documents, saving, AI services, About.
- Ribbon like in Office that fits every window width.
- Chat panel at the right, like in VS Code. You choose the provider and model
  and use your own key. The AI can read and change the open file, and you
  accept or reject each change. (No new AI work for now.)

## Word

- **Home:** paste with or without formats, format painter, fonts, all kinds of
  underline, change case, highlighting, bullets, numbering, multilevel lists,
  sorting, spacing, show marks, styles with a preview, find and replace.
- **Insert:** blank page, page break, table, pictures, shapes, text box, link,
  bookmark, comment, header, footer, page number, date and time, symbol.
- **Design:** themes, colors, fonts.
- **Layout:** margins, orientation, size, columns, all breaks and sections, line
  numbers, hyphenation, indents, spacing.
- **References:** table of contents, footnotes, endnotes, captions, table of
  figures, cross-references, index.
- **Review:** word count, comments, track changes with a list of all changes,
  accept and reject, compare two files, combine two files, restrict editing,
  accessibility check.
- **View:** ruler, gridlines, navigation pane, zoom, one page, page width.
- **Extra tabs** for a table, a picture, a shape, and the header and footer.

## Excel

- **Home:** formats, borders, merging, number formats, conditional formatting
  (rules, data bars, color scales, icons), rows, columns and sheets, sort,
  filter, find and replace.
- **Insert:** tables, header and footer, and 52 kinds of chart: column, bar,
  line, pie, area, scatter, stock, surface, radar, combined. Recommended charts
  with previews of your own data.
- **Page Layout:** margins, orientation, size, print area, breaks, background,
  titles that repeat, scale to fit, printing gridlines and headings.
- **Formulas:** 253 functions with an explanation for each, Insert Function,
  AutoSum, names, arrows to the cells a formula uses, show formulas,
  calculation options.
- **Data:** sort, filter, data validation.
- **Review:** notes.
- **View:** page break preview, gridlines, headings, formula bar, freeze, zoom.
- **Extra tabs** for a table and a chart.

## PowerPoint

- **Home:** new slide, layout, reset, sections, duplicate, hide, text formats,
  shapes, align, group, fill, outline, shadow, format painter, find and replace.
- **Insert:** table, pictures with cropping, all 187 shapes of Office, 2,212
  icons, charts, link, action, comment, text box, header and footer, date and
  time, slide number, symbol.
- **Design:** themes, colors, fonts, backgrounds.
- **Transitions:** fade, through black, push, wipe, with timing.
- **Animations:** appear, fade and fly, in and out, with a pane and timing.
- **Slide Show:** from the beginning, from this slide, presenter view.
- **Review:** comments, accessibility check.
- **View:** slide sorter, notes, grid, guides.

## PDF

- Open and read, also files with a password. Search, outline, small pictures of
  the pages, zoom, copy text.
- Save as PDF from Word, Excel and PowerPoint.

## Built and tested, but no button in the app yet

- **Spelling** for English (152,000 words) and Nepali (86,000 words), simple
  grammar, AutoCorrect and a thesaurus. It finds 97 % of common English slips.
- **Equations** that look the same as in Word. Real Word opens all 142 that we
  tried.
- **20 ready-made diagrams:** process, cycle, pyramid, timeline, tree and more.
- **40 ways to bend text** for fancy titles.
- **PDF to Word.**

## Checked with the real Office

Files saved by Nexis were opened in the real Word, Excel and PowerPoint: with
columns, tables, charts, page setup, slides and equations. Office opened them
without a repair message. The sheet we compared prints on the same 6 pages as in
Excel.

## Not done yet

- **Word:** spelling on the page, equations, diagrams, charts, citations, cover
  pages, watermark, page borders, read and outline view.
- **Excel:** pivot tables (started), pictures, shapes, small charts in cells,
  Remove Duplicates, Text to Columns, Goal Seek, comments with replies,
  protecting sheets.
- **PowerPoint:** diagrams, equations, slide size, video and audio, more
  transitions and animations, editing the slide master.
- An installer. Never tried on a real printer, on macOS or on Linux.
- 12 tests that fail: 4 in charts, 3 in Excel tables and formula arrows, 3 in
  PowerPoint (layouts, sections, one icon), 2 in Word (index, text on both sides
  of a picture).

The full plan is in [Plan.md](Plan.md).
