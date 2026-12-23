# Nexis

Our own office app for Windows. It opens, edits and saves Word, Excel and
PowerPoint files, and shows PDF files, all in one window. Microsoft Office is
not needed. It is written in Rust. Ours are the reading and writing of the
files, page layout, formulas, charts, shapes, equations, spelling and PDF. Open
libraries do the window (GPUI), letter shapes (HarfRust, Skrifa), line breaks
(ICU), zip and XML, the database (SQLite) and the network.
Fonts, icons, word lists and the definitions of the shapes also come from open
sources; their licenses are in the repository.

This is the list of everything done so far. State: 23 December 2026, 10:10.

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
| Code | about 420,000 lines of Rust in 24 parts, tests included |
| Tests | 2,323 pass, 1 fails (Excel: the test did not yet know the new cell styles), 1 was stopped after 3 minutes without a result (PDF to Word, a slow test with random pages) |
| Start | ready after about 0.4 seconds, measured beside other work; the very first start of a new version takes longer, as Windows checks the file. The version of 22 December opened a small file in 0.2 to 0.5 seconds; the real Word, Excel and PowerPoint on the same PC need 0.9 to 4.2 |
| Memory with a small file | about 45 MB; the real ones: 82 to 136 MB |
| Languages | English and Devanagari (Nepali) |

**A test that presses every button.** It presses each button and menu entry in a
hidden window, undoes and redoes it, saves the file and reads it again. It cannot
tell whether a button does what its name says; that is what the lists below are
for. Result of 23 December, 10:03:

| | Word | Excel | PowerPoint |
|---|---|---|---|
| Buttons and menu entries | 650 | 1,177 | 616 |
| Changed the file; undo, redo and saving were right | 534 | 1,120 | 551 |
| Only change the view | 71 | 17 | 38 |
| Had nothing to do in the test file | 4 | 5 | 0 |
| Something was different after undo or saving | 5 | 0 | 0 |
| Not pressed (grey, or asks Windows for a file) | 36 | 35 | 27 |

Of Word's five, four are harmless: a text box gets a name in the file that it did
not have before. The fifth is a real fault: "First Page Differs" needs two undos.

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
  size, color, highlighting, UPPERCASE, clear formatting, format painter,
  alignment, indents, line spacing, bullets, numbers, multilevel lists, styles,
  show marks; the font buttons also on text boxes and shapes.
- **Insert:** pictures, shapes, icons, diagrams (20 kinds), charts with titles
  and grid lines, text box, fancy text (bent text too), drop cap, five cover
  pages, quick parts, date and time, symbol, comments, watermark.
- **Layout:** section breaks, columns, landscape, wide margins; for objects:
  position, wrapping, alignment, distributing, order, rotating, groups, several
  at once, Selection Pane.
- **Design:** page color with a live preview, page borders, style sets, paragraph
  spacing, theme colors and fonts.
- **References:** footnotes, endnotes, captions, table of figures,
  cross-references, index, citations, bibliography.
- **Review:** spelling with red and blue lines, right-click suggestions, F7,
  thesaurus, AutoCorrect, language, track changes, accept, list of changes,
  comparing two files, comments, read-only with a password.

**Works in the window:** blank page, page break, page numbers, header and
footer, ruler, gridlines, navigation pane, hyphenation, read aloud, change
picture, change shape.

**Not tried:** all buttons of the table tabs, pasting, replace, own margins and
paper sizes, page number formats (i ii iii, A B C, १ २ ३), table of contents with
real headings, bookmark, combining two files, zoom buttons.

**Wrong, known:** a chart that was turned is not turned in the saved file; "First
Page Differs" needs two undos; "She go" and "They is" are not marked as mistakes.

## Excel

**Checked**

- **Home:** more and fewer decimals, comma style, accounting (also Rs. and रू with
  lakhs), Format Cells with all six pages, turned text, cell styles, Clear (Clear
  Notes only in the window).
- **Insert:** tables with styles, total row and filter buttons; pivot tables;
  charts; pictures, shapes, icons, text boxes, links, symbols, sparklines;
  arranging and the Selection Pane.
- **Formulas:** about 400 functions, 1,058 values compared with the real Excel;
  names, name manager, manual calculation.
- **Data:** Remove Duplicates, Text to Columns, Goal Seek, Group, Ungroup,
  Subtotal, details, Advanced Filter, Flash Fill.
- **Review:** comments with replies, protecting sheets and workbooks, ranges that
  may be edited, locked cells, hidden formulas.

**Works in the window:** Insert Function, AutoSum, error checking, Evaluate
Formula, watch window, arrows, show formulas, Recommended Charts, data
validation.

**Older, tried only in part:** the rest of the Home tab (fonts, borders, merging,
conditional formatting, sort, filter, find), Page Layout (margins, print area,
breaks, titles, scale), View (page breaks, freeze, zoom), 52 kinds of chart.

**Wrong, known:** the patterns of a cell are drawn as one mixed color; borders of
slanted cells stay straight; no double underline or superscript in cells; which
sheet was open is not kept in the file.

## PowerPoint

**Checked**

- **Home:** layout, sections.
- **Insert:** diagrams (20 kinds, text to diagram), icons, cropping, fancy text,
  comments, links to web pages and files, header and footer, slide number, new
  slide with a gallery, changing a chart.
- **View:** slide master (layouts, placeholders, themes, background, footers),
  outline.
- **Review:** comments with replies, language.
- **Design:** slide size, variants.
- **Transitions, Animations:** six kinds of transition with their options;
  entrance, emphasis, exit and path, with start, duration, delay, repeat and
  painter.
- **Slide Show:** custom shows, show settings, rehearsing.

**Works in the window:** spelling, reset, ruler, zoom, fit, reading view,
presenter view, pen, highlighter and laser in the show.

**Not tried:** most of the 47 kinds of transition by eye, how the animations look
in the middle of their movement.

**Older, tried only in part:** text formats, 187 shapes, arranging, tables,
themes, slide sorter, notes, guides.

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

**The biggest difference is the fonts.** Nexis draws every text with two fonts
of its own: Carlito, which looks like Calibri, and Noto Sans Devanagari. A letter
in Times New Roman or Arial therefore looks different here and breaks its lines
in other places, on screen, in a PDF and in print. The file itself keeps the name
of its font. Work on using the fonts of the PC began on 23 December.

"There" does not mean tested; the lists above say what was tried. In polish and
trust Office is far ahead until somebody has used Nexis for real work.

Since that count Excel got the missing buttons of its Home tab.

## Not done yet

Most used first:

- **All three:** the fonts installed on the PC (see above).
- **All three:** copy and paste with other programs keeps only the plain text, no
  bold, colors or tables; PowerPoint takes no copied pictures. Inside Nexis the
  formats are kept.
- **Excel:** spelling, split window, themes, files with text or CSV, page layout
  view, slicers.
- **Word:** borders and shading of paragraphs, whole themes, mail merge with
  envelopes and labels, equations, the views Read, Web, Outline and Draft.
- **PowerPoint:** the tabs that Office shows for a selected shape, picture, table
  or chart; change case, clear formatting, text highlight, vertical text
  place, columns, equations, video and audio.
- **All:** the Draw tab with pens.
- An installer. Never tried on a real printer, on macOS or on Linux.

The full plan is in [Plan.md](Plan.md).
