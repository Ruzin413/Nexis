# Nexis

Our own office app for Windows. It opens, edits and saves Word, Excel and
PowerPoint files, and shows PDF files, all in one window. Microsoft Office is
not needed. It is written in Rust. Ours are the reading and writing of the
files, page layout, formulas, charts, shapes, equations, spelling and PDF. Open
libraries do the window (GPUI), letter shapes (HarfRust, Skrifa), line breaks
(ICU), zip and XML, the database (SQLite) and the network.
Fonts, icons, word lists and the definitions of the shapes also come from open
sources; their licenses are in the repository.

This is the list of everything done so far. State: 23 December 2026, 00:50.

**What the words mean here**

- **Checked:** the button was pressed in the real window and did the right
  thing, it was undone, the file was saved, and the real Office opened that file
  without a complaint.
- **Works in the window:** pressed and right, but undo or the saved file was not
  checked.
- **Not tried:** the button is there, but nobody has pressed it, or it was
  repaired and not pressed again.

Nobody has done a real day's work in Nexis yet, so expect faults.

| | |
|---|---|
| Started | 16 December 2026 |
| Code | about 414,000 lines of Rust in 24 parts, tests included |
| Tests | 2,300 pass, 2 fail (both in Word: columns and page numbers) |
| Start with a small file | the version of 22 December, 20:40: 0.2 to 0.5 seconds; the real Word, Excel and PowerPoint on the same PC: 0.9 to 4.2. **Today's version starts about 0.9 seconds slower. This is a fault that is being repaired.** |
| Memory with a small file | about 45 MB; the real ones: 82 to 136 MB |
| Languages | English and Devanagari (Nepali) |

**A test that presses every button.** It presses each button and menu entry in a
hidden window, undoes and redoes it, saves the file and reads it again. It cannot
tell whether a button does what its name says; that is what the lists below are
for. It also does not reach most of the tabs that come with a selected table,
picture or header yet. Result of 23 December, 00:47:

| | Word | Excel | PowerPoint |
|---|---|---|---|
| Buttons and menu entries | 490 | 803 | 560 |
| Changed the file; undo, redo and saving were right | 291 | 686 | 230 |
| Only change the view | 52 | 6 | 20 |
| Had nothing to do in the test file | 53 | 64 | 18 |
| Something was different after undo or saving | 64 | 19 | 237 |
| Not pressed (grey, or asks Windows for a file) | 30 | 28 | 55 |

Of PowerPoint's 237, 212 are one fault: most animations are called "Effect" in
the list after a file is opened again. Most of Word's 64 are formats given to a
selected picture or shape, which are not saved.

## How to start it

- On this PC: `target\try\nexis.exe` (not on GitHub).
- From the code: install Rust 1.100 with the Visual Studio build tools, then
  run `cargo run -p ed-app`. The first build takes long.

## The whole app

- Start page with recent files, a new document, spreadsheet or presentation,
  and ten templates.
- File page: Info with properties and earlier versions, New, Open, Save, Save
  As, Print, Export as PDF, Settings.
- Print page with a live preview, for all four kinds of file: printer, copies,
  pages, paper, scale, several pages on a sheet, black and white, handouts and
  notes.
- Autosave, and recovery of unsaved work after a crash.
- Light and dark look. One Settings page.
- Ribbon like in Office that fits every window width.
- Chat panel at the right, like in VS Code, with a provider and key of your
  choice. No new AI work for now.

## Word

**Checked**

- **Home:** bold, italic, all underlines, strikethrough, sub- and superscript,
  size, colour, highlighting, UPPERCASE, clear formatting, format painter,
  alignment, indents, line spacing, bullets, numbers, multilevel lists, styles,
  show marks.
- **Insert:** pictures, shapes, icons, diagrams (20 kinds), charts, text box,
  fancy text (bent text too), drop cap, quick parts, date and time, symbol,
  comments, watermark.
- **Layout:** section breaks, columns, landscape, wide margins; for objects:
  position, wrapping, alignment, order, rotating, groups.
- **Design:** page colour with a live preview, page borders.
- **References:** footnotes, endnotes, captions, table of figures,
  cross-references, index, citations, bibliography.
- **Review:** spelling with red and blue lines, right-click suggestions, F7,
  thesaurus, AutoCorrect, language, track changes, accept, list of changes,
  comparing two files, comments, read-only with a password.

**Works in the window:** blank page, page break, page numbers, header and
footer, ruler, gridlines, navigation pane, hyphenation, read aloud, change
picture, change shape.

**Not tried:** all buttons of the table tabs, pasting, replace, own margins and
paper sizes, line numbers, page number formats (i ii iii, A B C, १ २ ३), table
of contents with real headings, bookmark, combining two files, cover pages after
their repair, selecting several objects, style sets, zoom buttons.

**Wrong, known:** a PDF leaves out the page colour; the watermark is larger than
in Word; text can stand shifted for a moment after going back to one column;
"She go" and "They is" are not marked as mistakes.

## Excel

**Checked**

- **Insert:** tables with styles, total row and filter buttons; pivot tables;
  charts.
- **Formulas:** about 400 functions, 1,058 values compared with the real Excel;
  names, name manager, manual calculation.
- **Data:** Remove Duplicates, Text to Columns, Goal Seek, Group, Ungroup,
  Subtotal, details, Advanced Filter.

**Works in the window:** Insert Function, AutoSum, error checking, Evaluate
Formula, watch window, arrows, show formulas, Recommended Charts, data
validation.

**Not tried:** pictures, shapes, icons, text boxes, links, symbols, sparklines,
Selection Pane, new comments with replies, protecting sheets and workbooks, Flash
Fill.

**Older, tried only in part:** the Home tab (formats, borders, merging,
conditional formatting, sort, filter, find), Page Layout (margins, print area,
breaks, titles, scale), View (page breaks, freeze, zoom), 52 kinds of chart.

**Wrong, known:** some grid lines look double.

## PowerPoint

**Checked**

- **Home:** layout, sections.
- **Insert:** diagrams (20 kinds, text to diagram), icons, cropping, fancy text,
  comments, links to web pages and files, header and footer, slide number, new
  slide with a gallery, changing a chart.
- **View:** slide master (layouts, placeholders, themes, background, footers),
  outline.
- **Review:** comments with replies, language.

**Works in the window:** spelling, reset, ruler, zoom, fit, reading view.

**Not tried:** 47 transitions, all animations with motion paths and painter,
slide size, custom shows, show settings, rehearsing, pen and laser in the show.

**Older, tried only in part:** text formats, 187 shapes, arranging, tables,
themes, presenter view, slide sorter, notes, guides.

## PDF

- Open and read, also files with a password. Search, outline, small pictures of
  the pages, zoom, copy text. A PDF cannot be changed yet.
- Save as PDF from Word, Excel and PowerPoint.

## Built and tested, but no button in the app yet

- **Equations** that look the same as in Word. Real Word opens all 142 that we
  tried.
- **PDF to Word.**

## How close to Microsoft Office?

Counted on 23 December against Microsoft's own list of all its ribbon buttons.
Only the buttons on the tabs that are always there, without the ones for
Microsoft's online services, add-ins and languages we do not support. Matched by
hand, so a few can be judged differently:

| | Buttons of Office | There in Nexis |
|---|---|---|
| Word | 227 | 136 (60 %) |
| Excel | 232 | 138 (59 %) |
| PowerPoint | 185 | 109 (59 %) |

"There" does not mean tested; the lists above say what was tried. In polish and
trust Office is far ahead until somebody has used Nexis for real work.

## Not done yet

Most used first:

- **Excel:** the Format Cells window, more and fewer decimals, comma style, cell
  styles, Clear, turned text; spelling; split window; themes; files with text
  or CSV; slicers.
- **Word:** borders and shading of paragraphs, whole themes, mail merge with
  envelopes and labels, equations, the views Read, Web, Outline and Draft.
- **PowerPoint:** change case, clear formatting, text highlight, vertical text
  place, columns, equations, video and audio.
- **All:** the Draw tab with pens.
- An installer. Never tried on a real printer, on macOS or on Linux.

The full plan is in [Plan.md](Plan.md).
