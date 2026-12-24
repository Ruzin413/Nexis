# Nexis

Our own office app for Windows and Linux. It opens, edits and saves Word, Excel and
PowerPoint files, and shows PDF files, all in one window. Microsoft Office is
not needed. It is written in Rust. Ours are the reading and writing of the
files, page layout, formulas, charts, shapes, equations, spelling and PDF. Open
libraries do the window (GPUI), letter shapes (HarfRust, Skrifa), line breaks
(ICU), zip and XML, the database (SQLite) and the network.
Fonts, icons, word lists and the definitions of the shapes also come from open
sources; their licenses are in the repository.

This is the list of everything done so far. State: 24 December 2026, 10:00.

**What the words mean here**

- **Checked:** the button was pressed in the real window and did the right
  thing, it was undone, the file was saved, and the real Office opened that file
  without a complaint.
- **Works in the window:** pressed and right, but undo or the saved file was not
  checked.
- **Not tried:** the button is there, but nobody has pressed it, or it was
  repaired and not pressed again. The automatic tests know it, no more.

Nobody has done a real day's work in Nexis yet, so expect faults.

| | |
|---|---|
| Started | 16 December 2026 |
| Code | about 485,000 lines of Rust in 25 parts, tests included |
| Tests | all pass on Windows (more than 2,700) and on Linux (about 1,960, without those of the window), run by GitHub at every push; slow ones and measurements are left out |
| Start | ready after about 0.4 seconds, measured beside other work; the very first start of a new version takes longer, as Windows checks the file. The version of 22 December opened a small file in 0.2 to 0.5 seconds; the real Word, Excel and PowerPoint on the same PC need 0.9 to 4.2 |
| Memory with a small file | about 45 MB; the real ones: 82 to 136 MB |
| Languages | English and Devanagari (Nepali) |

**A test that presses every button.** It presses each button and menu entry in a
hidden window, undoes and redoes it, saves the file and reads it again. On 23
December at 15:45 nothing was wrong in Word, Excel and PowerPoint, with almost 3,000
buttons and entries. It cannot tell whether a button does what its name says; that
is what the lists below are for. Entries that ask Windows for a file, or are grey
in the test file, are not pressed.

## How to start it

- **Download:** on GitHub under
  [Releases](../../releases), for Windows 10 and 11 and for Linux.
  "Nexis" is the good version, "newest version for trying" has the latest and its
  faults. `nexis.exe` starts without installing; the setup file installs it. Neither
  is signed, so Windows warns. The installer was not tried yet.
- **Linux** (64 bit, Ubuntu 22.04 or newer and the like): the `.deb` for Ubuntu and
  Debian, or `Nexis-linux-x86_64.tar.gz` for others. Opening the three kinds of
  files, typing, saving as PDF and printing were seen on GitHub's computer, under
  X11 and Wayland; nobody has tried it on a real Linux PC yet. Not there on Linux:
  video and sound, Read Aloud, a picture of another window; Nexis says so.
- **From the code:** install Rust 1.100 with the Visual Studio build tools, then
  run `cargo run -p ed-app`. The first build takes long.
- GitHub builds and tests every push by itself: `.github/workflows/build.yml`.

## The whole app

- Start page with recent files, a new document, spreadsheet or presentation.
- **Templates:** 20 designed presentations with pictures and a description of what
  each is for, two of them in Nepali, each in four sets of colors, and eight simple
  ones for documents and spreadsheets. A place of its own for own templates, and a
  page to make one: design, colors, fonts, background, decoration, with a live
  picture. Real PowerPoint opens all 20. Own templates of all three programs
  (`.potx`, `.dotx`, `.xltx`) open and save.
- File page: Info with properties and earlier versions, New, Open, Save, Save
  As, Print, Export as PDF, Settings.
- Print page with a live preview, for all four kinds of file: printer, copies,
  pages, paper, scale, several pages on a sheet, black and white, handouts and
  notes.
- Autosave, and recovery of unsaved work after a crash.
- Light and dark look. One Settings page.
- Ribbon like in Office that fits every window width.
- **Copy and paste with formats** from and to the real Word, Excel, browsers and
  others: fonts, colors, lists, tables, links, pictures; for cells the exact values,
  formulas, dates and merges. Tried with saved contents of the real programs and, for
  copying out, read by the real Word and Excel; not yet with the clipboard of a PC in
  use. On Linux text and pictures only.
- The fonts installed on the PC. Checked in Word: Times New Roman, Cambria and
  Georgia break every line of the test documents where the real Word breaks it.
  Fonts in Excel, PowerPoint, PDF and print: not looked at yet. Where a PC lacks
  Arial, Times New Roman, Courier New, Cambria, Georgia or Calibri, free fonts of the
  same widths that come with Nexis stand in, and the lines still break the same; the
  file keeps the name of the font.
- Chat panel at the right, like in VS Code, with a service, key and model of your
  choice. For OpenRouter, Vercel AI Gateway and Hugging Face one also chooses who
  runs the model: the cheapest, the fastest, or companies of one's own choice.
- **What the AI can do:** read and change all three kinds of files by about 60 tools,
  each change shown first. For slides it picks one of the templates by its
  description, fills blocks such as steps, cards, numbers and charts that Nexis sets
  neatly, draws, designs whole templates, looks at its slides and corrects them, and
  saves templates. Tried with DeepSeek V4.1 Flash: slides for a wedding, a lesson, a
  school program in Nepali, sales figures and a design of its own, each in 20 to 75
  seconds and for less than one cent. The templates and sums were right; now and then
  a slide still says the wrong thing, so read them before you accept.
  For Word it sets theme and cover, contents, charts, diagrams, icons, page size,
  header and footer, designs tables and looks at the pages. Tried with the same model:
  a report with cover and chart, a plan for a picnic and a notice in Nepali, each in 20
  to 31 seconds and for less than half a cent. Sums were right, but it once made up
  details nobody had given it, and the contents once named a wrong page.
  For Excel it makes tables with totals, pivot tables, dashboards, scenarios, goal seek,
  small charts in cells and the print setup. Tried: a wedding budget, a sales
  dashboard and a pivot table, all three right.
- **Changes on the page:** what the AI proposes stands in the file's own window: in Word
  new words in purple and deleted ones struck through, in Excel the new values on a
  tint, in PowerPoint the slide as it would be. Beside each change a tick and a cross,
  below a bar to go through them. Nothing of it is in the file before it is accepted.
  Tried with a real model in all three.
- **Rules for the AI in each document,** written by the user and kept inside the file,
  also an `agent.md` in a folder and rules for all documents. Those of a stranger
  are used only after a yes.
- **A template from one sentence:** All templates > Create a template > Describe it. One
  goes on by hand or with another sentence. Tried for real: a bakery and a talk about
  the monsoon came out well in 1.5 and 3.5 minutes, for Tihar once well and once not.
- **Pictures:** Nexis always asks where one comes from: the user's own, an icon or
  drawing, a free photo from Wikimedia Commons or Openverse with its credit, or
  painted by an AI, with the price shown before. Painting was tried only with a
  practice service.
- **Web search** for the AI, off at first, with OpenRouter and Anthropic. Tried once
  for real: the population of Nepal by its last census came right, with a footnote.
- **A limit for the money:** one question may cost at most $0.05 (Settings > AI >
  Limits changes it), at the price of the dearest company that may do the work; an
  answer has a longest length, and one that goes in circles is stopped.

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
- **Mailings:** merge fields, address block, greeting, rules, preview, labels,
  directory; real Word merged our files itself.
- **More of today:** borders and shading of paragraphs, most of the Table tab, text
  effects, whole themes, effects, objects, signature line, table of contents with
  real headings, bookmark, combining two files, protection.
- **Review:** spelling with red and blue lines, right-click suggestions, F7,
  thesaurus, AutoCorrect, language, track changes, accept, list of changes,
  comparing two files, comments, read-only with a password.

**Works in the window:** blank page, page break, page numbers, header and
footer, ruler, gridlines, navigation pane, hyphenation, read aloud, change
picture, change shape, choosing a font with a live preview, typing in an equation.

**Not tried:** the views Read, Web, Outline, Draft, Several Pages and Split; the
Equation button and tab; envelopes for a list; pasting, replace, own margins and
paper sizes, page number formats (i ii iii, A B C, १ २ ३), zoom buttons.

**Wrong, known:** a chart that was turned is not turned in the saved file; "She go"
and "They is" are not marked as mistakes.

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
  Subtotal, details, Advanced Filter, Flash Fill, From Text/CSV, Consolidate,
  Scenarios, Data Table.
- **Page Layout:** margins, orientation, size, print area, breaks, background,
  titles, scale, gridlines and headings in print; the view Page Layout with headers
  and footers typed on the page.
- **View:** split window.
- **Review:** spelling (also 100,000 cells), accessibility, comments with replies,
  protecting sheets and workbooks, ranges that
  may be edited, locked cells, hidden formulas.

**Works in the window:** Insert Function, AutoSum, error checking, Evaluate
Formula, watch window, arrows, show formulas, Recommended Charts, data
validation, thesaurus, statistics, double underline, raised letters and corner lines
in cells.

**Not tried:** themes, colors and fonts of a workbook, Forecast Sheet, a second
window, diagrams and fancy text, seven new kinds of chart (histogram, waterfall,
funnel, treemap and others).

**Older, tried only in part:** the rest of the Home tab (fonts, borders, merging,
conditional formatting, sort, filter, find), View (page breaks, freeze, zoom), 52
kinds of chart.

**Wrong, known:** a forecast with a season differs from Excel; columns of the usual
width are printed 3 % wider than in Excel; reading a text file of 100,000 rows takes
about 8 seconds.

## PowerPoint

**Checked**

- **Home:** layout, sections, text highlight, letter spacing, columns, turned text,
  shape styles, slides from another file.
- **Chart tab, Trigger,** the sound of a transition (saved right, never heard).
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
presenter view, pen, highlighter and laser in the show, change case, clear
formatting, selection and format pane.

**Not tried:** the tabs for a selected shape, picture, table and diagram; video and
audio; recording; photo album; comparing two files; gray views; thesaurus.

**Morph** moves shapes, pictures, words and letters as PowerPoint does, compared in
ten cases at five moments each; charts and diagrams only fade over. **Pan, Ferris
Wheel, Conveyor, Rotate, Window, Orbit and Fly Through** move only what is on the
slide while the background stays, compared in sixteen cases.

**Wrong, known:** about 20 of 50 transitions look simpler than in PowerPoint; the
first change of a show can stop for a third of a second; no highlight colors
beyond 16; videos over 128 MB are only linked.

**Older, tried only in part:** text formats, 187 shapes, arranging, tables,
themes, slide sorter, notes, guides.

## PDF

- Open and read, also files with a password. Search, outline, small pictures of
  the pages, zoom, copy text. A PDF cannot be changed yet.
- **Edit as a Word document** makes a new Word document out of a PDF, with real
  footnotes, tables, lists, headings and pictures. Tried in real Word with PDFs of
  others: a tax form (6 of 6 pages), an invoice with a stamp and three tables (all words
  can be edited) and a brochure (4 of 4 pages) came out almost as the original.
  Formulas and words inside drawings become pictures. Compare anything important.
- Save as PDF from Word, Excel and PowerPoint.

## Built and tested, but no button in the app yet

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

Since that count about 500 buttons and entries came in, many of them not tried by
hand yet. It was not counted again.

## Not done yet

Most used first:

- **Excel:** slicers, timeline, pivot chart.
- **PowerPoint:** equations, notes and handout master, corrections and new colors for
  pictures.
- **All:** the Draw tab with pens.
- Never tried on a real printer or on macOS. The program is not signed.

The full plan is in [Plan.md](Plan.md).
