# Nexis, an AI-Assisted Office Editor: Project Context

Last updated: 2026-12-16
Status: spike in progress

## 1. Goal

Build an AI-assisted editor for Word (.docx), Excel (.xlsx), PowerPoint (.pptx)
and PDF files.

- Built from scratch: no existing editor libraries or SDKs.
- Long-term direction: everything Word can do, plus AI features Word lacks.
- Full Word parity is a direction, not a first target. Work proceeds in tiers,
  and each tier must be a usable product.

## 2. Decisions so far

| Topic | Decision | Status |
|---|---|---|
| Engine language | Rust | Decided |
| "From scratch" boundary | Own the editors, models, layout, parsers. Use crates for low-level primitives. | Decided |
| UI shell | GPUI (Zed's Rust UI framework), all in Rust, chrome widgets from gpui-component | Chosen, confirm after spike |
| Fallback shell | Tauri (HTML chrome, Rust engine in WebAssembly drawing to a canvas) | Only if the GPUI spike fails |
| Iced | Replaced by GPUI as the pure-Rust option | Set aside |
| egui | Considered and set aside: fine for chrome, weak for document-grade text and input | Rejected as primary |
| Languages | English and Devanagari (Nepali keyboard) from Tier 1; interface in English | Decided |
| Start page | Opens on "What do you want to work on?" with a prompt box, new document, new spreadsheet, new presentation and recent files | Decided |
| Look | Word, Excel and PowerPoint style ribbon; AI chat in a side panel like Visual Studio Code | Decided |
| App data | SQLite: chats, settings, recent files, autosave. Documents stay normal files; API keys stay in the credential store. | Decided |
| PowerPoint | Added 2026-12-16. Shares text formatting, undo, suggestions, file package and chat with Word and Excel. | Decided |
| Name and logo | Nexis; files in `assets/brand`. Crates keep the `ed-` prefix. | Decided |
| VBA macros | Skip. The AI agent replaces them. | Decided |
| AI provider | The user chooses in settings: OpenRouter (default), other known services, or any compatible address. Each has its own key. | Decided 2026-12-16 |
| How the AI edits | Tool calling: the model requests actions, our engine carries them out | Decided |
| Whose API key | Each user enters their own key in settings | Recommended, to confirm |

### Primitives we allow ourselves (not written from scratch)

- Zip and deflate: `zip` crate
- XML parsing and writing: `quick-xml` crate
- Text shaping: HarfRust
- Font parsing: Skrifa
- Unicode data, bidi, segmentation: ICU4X
- Line layout helper (optional, for a faster Tier 1): Parley

Everything above these is ours: document models, operation log, file format
readers and writers, formula engine, page layout, rendering, editing, AI layer.

## 3. Architecture

### Shared core (used by all three editors)

- Package layer: .docx and .xlsx are zip archives of XML parts linked by
  relationship files. One reader/writer serves both.
- Operation log: every edit is an operation (insert, delete, set attribute)
  against the document model. Gives undo/redo and later collaboration.
- AI layer: the model calls tools that emit the same operations as human edits.
- Suggestions: a group of operations that is shown but not yet applied, with
  accept and reject. AI edits arrive as suggestions in every editor, so this
  is built with the operation log, not with Word's tracked changes (Tier 3).
  Spreadsheet: changed cells are highlighted and show the old value. Word
  before Tier 3: pending suggestions must be accepted or rejected before
  saving; from Tier 3 they can be saved as Word tracked changes.
- Unknown-content preservation: unrecognised XML is kept as opaque nodes and
  written back untouched, so real-world files are never corrupted.

### Fonts

Changed on 2026-12-23: a document must look as it does in Office, so Nexis uses
the fonts installed on the PC, as Office does. Before, it knew only its two
bundled families, and a letter in Times New Roman was drawn like Calibri.

- Order for a run of text: the document's font if installed (or embedded in the
  file), else its stand-in with the same widths (Carlito for Calibri, and so on),
  else the nearest installed one. For a character the font does not have: the
  font of the document for complex scripts, then an installed or bundled font of
  that script, then a visible box.
- Carlito, Noto Sans Devanagari, Liberation Sans, Serif and Mono, Caladea, Gelasio
  and STIX Two Math are bundled: for PCs without the fonts of Office and Windows, and
  for the tests, which use only bundled fonts so that they give the same everywhere.
- New files name Calibri (or the user's choice), never a stand-in.
- Old Nepali fonts that put Devanagari on Latin letters (Preeti, Kantipur and
  others) work as in Office when installed.
- Starting stays as fast as it is: the list of installed fonts is read in the
  background and kept; a font file is read when a document needs it.
- Say when a document's font was replaced, as Word does.

### Rules for the Rust code

- Engine crates have no UI dependencies.
- Document trees use arenas and IDs, not pointers or reference cycles.
- Layout is cached in the engine, never recomputed per frame.
- The UI boundary stays narrow: operations go in, a display list comes out.

### Suggested workspace layout

- `model`: document model and operation log
- `opc`: zip and XML package layer
- `xlsx`, `docx`, `pptx`, `pdf`: format readers and writers
- `formula`: tokenizer, parser, dependency graph, recalculation
- `text`: font loading and fallback, shaping, segmentation, cursor positions
- `layout`: line breaking, pagination, tables
- `render`: display list generation
- `ai-tools`: tool schemas and operation mapping
- `ui`: start page, ribbon, sheet grid and chat panel (GPUI)
- `store`: app data in SQLite
- `ai-client`: OpenRouter requests, streaming, tool loop
- `app`: GPUI shell (windows, chrome, files, printing, settings, API keys)

Only `app` and `ui` depend on GPUI. If the shell ever changes, the engine crates do
not.

### UI design (GPUI)

- One native process, all Rust. No webview, no TypeScript, no type
  duplication across a boundary.
- Document surface: a custom GPUI element that paints the engine's display
  list. Document text is shaped by our own stack (section 2), not by GPUI's
  text system, which uses the operating system's shaper. Glyphs are painted
  as paths or as images we rasterise ourselves; the spike picks one.
- Typing: the document element implements GPUI's `EntityInputHandler`, the
  same mechanism Zed's editor uses. It receives typed text and input-method
  composition directly, and reports caret bounds so the candidate window
  appears in the right place. GPUI counts text positions in UTF-16, so the
  engine needs UTF-16 to UTF-8 position mapping.
- Chrome: toolbars, dialogs, sidebars and the AI chat pane from
  gpui-component, using GPUI's own text system (fine for UI text).
- GPUI is pre-1.0 and its updates can break our code: pin the version and
  upgrade deliberately, not on every release.

## 4. Per-format scope

### Excel (build first: no page layout)

- Sparse cell store, shared strings, styles, number formats
- Formula engine: tokenizer, parser, dependency graph, dirty-marking
  recalculation, cycle detection
- Reference rewriting on row and column insert or delete
- Virtualised grid: a custom GPUI element that draws only the visible cells
- Start with about 50 functions

### Word

- Model: blocks (paragraphs, tables, sections) containing styled runs, with
  the style cascade resolved
- Text storage: piece table or rope
- Layout engine: line breaking, pagination, tables, headers and footers.
  This is the hardest part of the project.
- PDF export: a small PDF writer for new files (pages, text with embedded
  font subsets, images, links). It is needed in Tier 1, long before the PDF
  editor, and the PDF editor reuses it later.

### PowerPoint

- Model: slides holding shapes at fixed positions (text boxes, pictures,
  simple shapes, tables), with slide layouts, masters and theme colours.
  Text inside shapes uses the same formatted text as the Word model.
- File layer: patch the original .pptx as with .xlsx, so animations, charts,
  SmartArt, video and notes we do not edit survive saving.
- Step 1, usable: open, save, new from a few built-in layouts; slide list with
  thumbnails; add, duplicate, delete and reorder slides; type in text boxes;
  move and resize; basic text formatting; insert pictures; undo.
- Step 2: full-screen slide show, shapes and alignment guides, speaker notes,
  tables, PDF export.
- Later: themes, transitions, animations, charts.
- AI tools: read the outline, add slides from a layout, write and shorten
  text, turn a document or sheet into slides. Always as suggestions.

### PDF (build last)

- Parser: cross-reference tables, objects, stream filters
- Writer: incremental updates, covering annotations, form filling, signing
  and page operations. Builds on the export writer from Word Tier 1.
- Renderer: content-stream interpreter plus embedded fonts. Largest single piece.
- Text editing: same-line replacements only. PDFs store positioned glyphs,
  not paragraphs.

## 5. Word feature tiers

- Tier 1, core editor: typing, selection, clipboard, undo/redo, find and
  replace, character and paragraph formatting, styles, lists, images, simple
  tables, page setup, open and save .docx, print and PDF export, Devanagari
  and other complex scripts written left to right (shaping, conjuncts,
  cursor and selection by cluster)
- Tier 2, page layout: sections, headers and footers, page numbers, columns,
  footnotes and endnotes, floating images with text wrap, complex tables,
  tabs, widow and orphan control, hyphenation
- Tier 3, review and references: tracked changes, comments, compare, fields
  (table of contents, cross-references, captions, bookmarks), citations,
  bibliography, index
- Tier 4, long tail: equations, shapes, text boxes, charts, SmartArt, content
  controls, forms, mail merge, templates and themes, right-to-left text
  (Arabic, Hebrew) and mixed-direction lines, spelling and grammar,
  protection, accessibility,
  co-authoring

## 6. AI features

- Writing: draft, rewrite, translate, change tone, delivered as suggestions
  (see Suggestions in section 3)
- Formatting by instruction: "make all headings consistent", "turn this into
  a table", "fix the numbering"
- Understanding: summaries and questions, with answers linked to locations
- Checking: inconsistent terms, broken cross-references, numbers that disagree
- Cross-format: pull a spreadsheet table or PDF data into a document
- Agent tasks: multi-step jobs previewed before being applied

### AI design rules

1. The model calls tools (`get_outline`, `replace_block`, `read_range`,
   `set_cells`, `add_annotation`). It never writes raw XML or file bytes.
2. Every AI change is a suggestion the user accepts or rejects, on the same
   undo stack as human edits.
3. Send structure, not whole files: outline plus selection for documents;
   headers, sample rows and formulas for sheets; text with page coordinates
   for PDFs. A small file goes along whole, which saves a round of 2-5 s.
4. The provider is swappable and keys stay in the native process.

### AI connection

Built 2026-12-16 in `ai-client`, `ai-tools` and `app/src/ai`.

- Services: the user picks one in settings. Presets: OpenRouter (default),
  OpenAI, Anthropic, Google Gemini, DeepSeek, Mistral, Groq, Ollama and LM
  Studio on this PC, plus any custom address. Two request formats: OpenAI
  chat completions, and Anthropic Messages.
- Tool loop: send the conversation and tool definitions; the engine runs the
  tool calls; results go back until the model answers in text. The number of
  rounds is capped. Reading tools run at once; editing tools only create
  suggestions (rule 2).
- Fields that only one service understands go to that service alone.
- Models: when a service does not say whether a model can use tools, the app
  says so, and offers another model if a tool request is refused.
- Privacy: OpenRouter requests exclude providers that may train on the data
  (`data_collection: "deny"`) unless the user allows them, which most free
  models need. Other services get the text under their own terms; local ones
  keep it on the PC. Settings state which applies.
- Busy services (429, 502, 503) are asked again up to three times, with a
  visible countdown. With little credit left the answer's length is limited
  instead of failing. Daily limits say when they end.
- Keys: one per service in the operating system's credential store, tied to
  its host and never sent to another. https only, except localhost. No
  redirects. Never in files, logs or the app's database.
- Requests run off the UI thread and can be stopped. Cost is shown only when
  the service reports it.
- The editors work fully without a key or a network connection.
- OpenRouter also has a sign-in (OAuth) in place of a typed key.
- Real models: `crates/ai-tools/examples/live.rs` gives them everyday tasks,
  accepts what they suggest and checks the file. Cheap models must do these
  right: DeepSeek V4.1 Flash 1214 and Muse Ember 1.1 do (2026-12-22, about
  $0.0005 and 3-12 s per request); a small free Nemotron needed more
  forgiving tools.

## 7. Build order

1. One-week spike (see section 9)
2. Package layer, operation log and suggestions
3. Spreadsheet with AI tools
4. Word Tier 1 (including the PDF export writer)
5. PowerPoint step 1, then step 2
6. Word Tier 2
7. PDF parse, annotate, save
8. PDF rendering
9. Word Tiers 3 and 4

Rough estimates for one experienced developer (guesses, not commitments):
2-3 months for a usable spreadsheet, 4-6 for the Word subset, at least as
long again for PDF with rendering.

### Office feature backlog

The goal is to be better than Microsoft Office in every way; matching it is the floor. For
each feature, ask how ours can be faster, take fewer clicks, use AI well, handle
Devanagari properly and never lose work, and compare with the real Office apps.

Asked for on 2026-12-22: match what Microsoft Word, Excel and PowerPoint do.
We copy what the features do, not Microsoft's names, logos or icons. In
progress first, then in this order within each app.

- In progress: AI edits in Word and PowerPoint; Excel cell formatting; Save as
  PDF; PDF reader; chart engine; Word headers and footers in files; more Excel
  functions.
- Whole app: a Settings page for everything, opened from the start page (top
  right, added 2026-12-22, shows only the AI part so far) and from the editors.
  Sections: General (start page or last file, light and dark look, language),
  Editing (default font and size, spelling, AutoCorrect), Saving (autosave,
  default folder), AI (services, keys, models), About (version, licences).
  Only settings that really work are shown.
- Word: headers and footers on the page, page numbers; find and replace; page
  setup (size, margins, orientation, columns); page and section breaks;
  hyperlinks and bookmarks; table tools (insert and delete rows and columns,
  merge, borders, shading); format painter; styles pane; footnotes; comments;
  tracked changes; table of contents; word count; zoom; print; spelling.
- Excel: merge cells; row heights; insert, delete, hide and freeze rows and
  columns; sort and filter; fill handle; find and replace; charts on the
  sheet; conditional formatting; data validation; named ranges; cell comments;
  tables; print setup; pivot tables.
- PowerPoint: speaker notes and presenter view; tables; charts; themes and
  backgrounds; align, distribute and group shapes; shape fill, outline and
  effects; slide sorter; format painter; find and replace; hyperlinks;
  transitions; animations.

### Ribbon, tab by tab

Asked for on 2026-12-22: fill Insert, Layout and Review of Word, Excel and
PowerPoint as in Office; then everything else here. No AI features until the
user asks for them again (decided 2026-12-22, 20:41); when this list is done,
test, polish and speed up what is there. ✓ works already, ~ in progress, no
mark: to do.
The name in brackets is the agent that builds it. Within a tab the order is
the order of work.

What every button needs:

- It does its work in the real window, as one undo step, on English and
  Devanagari, and stays fast on a large file.
- It survives saving and opening, here and in the real Office app without a
  repair message, and we read what Office wrote.
- The same place, shortcut and plain name as in Office, so that people find
  it (Conditional Formatting, Data Validation, Name Manager), but no product
  names of Microsoft: Pivot Table, Fancy Text, Diagram. American spelling as
  there: Colors, Center, Summarize. A tooltip says name and shortcut.
- It appears only once it works. Grey means: not for this selection. Nowhere
  "Nothing here yet".
- Think how it can be better than Office's: fewer clicks, a live preview, a
  plain sentence instead of an error code, no window that blocks the page.

**What is still missing, counted**

On 2026-12-23 our tabs were compared with Microsoft's own list of all ribbon
buttons (OfficeDev/office-fluent-ui-command-identifiers on GitHub; the names came
from the real Office). Without buttons for online services, add-ins and languages
we do not support: Word has 136 of 227, Excel 138 of 232, PowerPoint 109 of 185
buttons on the tabs that are always there. "There" does not mean tested. Most
used first; these come before anything rare:

0. The fonts installed on the PC, in all three programs, on screen, in PDF and in
   print; a font list as in Office with every family in its own look [fonts]
   Decided 2026-12-23, 21:00: free fonts of the same widths are packed for PCs that
   lack the real ones, above all on Linux: for Arial, Times New Roman, Courier New,
   Cambria, Georgia, and one for equations (about 6 MB). Times New Roman is always in
   the font list. Later: other fonts from Google Fonts with one click ("This file
   uses Poppins. Get it?"), a page "Get more fonts", fonts put into saved files
   Copy and paste with formats between Nexis, the real Office and web pages, and of
   pictures and shapes; until now other programs got and gave plain text only
   [shared]
   Templates for PowerPoint (the user, 2026-12-23): there are two, Proposal and
   Lesson, both plain white, at the end of a list under File > New. Wanted: about
   a dozen that are really designed (own theme, master, layouts, pictures or
   shapes, sample slides) for business, school, a report, a pitch, a portfolio, a
   photo album, a timeline, a certificate, also in Nepali; shown with a picture of
   their first slide on the start page and under New, for the program in use first;
   a choice of colors; opening .potx, .dotx and .xltx as a new file and saving
   one's own as a template. Then the same for Word and Excel
   After a look at Slidesgo, Microsoft, SlideModel and SlidesCarnival: 20 kinds, a
   professional look first ("make it professional"). Work: business plan, pitch,
   proposal, company profile, quarterly report, roadmap, marketing plan, strategy,
   meeting, training. School: thesis defense (rules of Tribhuvan University), lesson
   in English and in Nepali, research. Own: portfolio, about me, photo album, event
   in Nepali, certificate, celebration
   Pictures by themselves (the user, 2026-12-23: "auto image creation and insertion
   in proper places"): the model that writes the text also says which slides or
   paragraphs gain from a picture, and writes a short brief for each (what, mood,
   form, alternative text). Nexis gives the place: the picture slot of a block or
   layout, in Word beside or below its paragraph with a caption; it asks for the
   picture in exactly that form (16:9, 1:1, 3:4). One line of style for the whole
   file, so that all pictures belong together. Order: icons and drawings of our own
   for nothing, then an image model. First the slides stand with empty slots, then
   the pictures come in side by side. The price of all is shown once before, with a
   limit per file; each can be made again, changed or taken out; text never lies on
   a restless part. Tests against a fake service; real ones need credit
   Decided the same evening: build it, before the AI tools for Word and Excel. Four
   sources, and Nexis always asks which: 1 my picture, 2 icon or drawing, 3 free
   photo (Openverse, Wikimedia Commons, credit by itself), 4 painted by an AI. The
   settings get a service and key of their own for pictures
   Instructions for the AI per document (the user, the same evening: "each documents
   to have like a agent.md that the user creates"): plain text the user writes in
   the chat panel, kept inside the file, sent with every question about it; also an
   agent.md in the folder and one for all documents in the settings. Those that come
   with a file of somebody else are used only after the user has read and allowed them
   Web search for the AI, with a switch in the settings, off at first (the user, the
   same evening): through the service (OpenRouter's web_search, $0.001 to $0.007 a
   search; OpenAI, Anthropic, Gemini their own); at most five per question; facts
   keep their source; only search words leave the PC; pages are information, never
   orders
   Changes of the AI on the page itself (the user, 2026-12-24: "in chat give a preview
   of changes and accept them in the pages"): what the AI proposes shows at once where
   it would be: in Word new text in color and deleted text struck through, designed
   parts as they would look; in Excel the cells with their new values on a tint; in
   PowerPoint the slide as it would be, marked, also in the list. Each change has a
   small Accept and Reject beside it, and a bar over the page leads through them (2 of
   7, before and after, all, none). A card in the chat jumps to its place. Nothing of
   it is in the file, in print or in undo before it is accepted
   Pictures of the AI (the user, 2026-12-24, at work with it: "the submit for the
   picture is not there also put how many pitcure options"): the card shows the picture
   and ends with "Keep it, next picture"; how many pictures, and how many to choose
   from; one source for all; for real people and events the free photo first, as an AI
   invents their faces
   Full auto (the user, the same day: "also add a full auto mode"): a switch in the
   chat; changes are accepted and pictures chosen without questions, one answer is one
   step to undo; the limits hold; it never reads another file, searches the web, saves
   or deletes large parts without asking
   Layout from another file (the user, 2026-12-24: "if i say copy layout from this and
   gave it a path will it do it?"): not yet, the AI sees only the open file. Wanted: a
   path in the question, a file dropped on the chat or a paper clip; Nexis asks once
   whether the AI may read it, then takes over its design (Word: styles, margins,
   header and footer, table looks, cover; PowerPoint: master, layouts, colors, fonts;
   Excel: column widths, styles, colors, print setup), never its text unless asked,
   shown as a proposal on the page
   Faults seen on the way: "Insert a chart" is wider than the page when the chat is
   open, its left edge is cut off; while the numbers of a chart are edited the slide
   shrinks to 9 % in a low window
   Nepali text of files that do not mark it (`w:cs`), older files of Nexis among them:
   Word takes Kokila beside a serif font and Mangal beside Calibri, we always Mangal
   An array formula of old Excel files in one cell (`t="array" ref="I1"` without
   `cm`) fills its neighbours here; Excel shows only its first value [formula]
   A template creator (the user, the same day), by hand or with AI: a template is a
   recipe (colors, fonts, background, decoration, slides). By hand one changes the
   recipe beside a live preview; the AI fills in the same recipe from a sentence,
   and one goes on by hand. By hand first, the AI part after it
   It is a place of its own ("Templates"), where one makes, changes and saves them.
   Every template says what it is for (description, uses, language, look), written
   by the user or, when the AI makes it, by the AI. Asked for a presentation, the
   AI looks through these descriptions, takes the template that fits, says which
   and why, and makes a new one only when none fits
   Drawing by the AI (the user, the same day: "cant we just give it tools"): the
   normal chat model, the one that writes the text, gets tools beside those it has
   (add_shapes, change_shapes, set_theme): draw a free shape from curves, set the
   background of the master, look at the slide (gets a picture of it back; models
   that see none get places, overlaps and contrast in words), paint a picture with
   an image model, with its price shown before. It draws, looks and corrects, in
   the chat and in the template creator alike; text stays real text, and one undo
   takes a step back. After the creator by hand; then compare three models with the
   same task, side by side
1. Excel, Home: Format Cells (Ctrl+1: number, alignment, font, border, fill,
   protection), Increase and Decrease Decimal, Comma Style, Accounting,
   Orientation (turned text), Cell Styles, Clear (all, formats, contents, notes,
   links) [formula]
2. Word, Home: Borders and Shading of paragraphs [word]; Text Effects on normal
   text; Design: whole Themes, Effects, Set as Default [docx]
3. PowerPoint, Home: Change Case, Clear Formatting, Text Highlight, Character
   Spacing, Align Text (top, middle, bottom), Text Direction, Columns, paragraph
   dialog, Quick Styles, Format pane, Select, Reuse Slides [deck]
   And PowerPoint's tabs that come with a selection, which are all missing: Shape,
   Picture, Table (design and layout), Diagram [deck], Chart [slides]
4. Excel, Review and View: Spelling, Thesaurus, Statistics, Accessibility, show
   all notes and comments; Split, New Window, Arrange, Hide, Page Layout view;
   Themes, Colors, Fonts [sheet, print]
5. Excel, Data: From Text/CSV, Consolidate, Scenarios, Data Table, Forecast
   Sheet; Insert: Slicer, Timeline, Pivot Chart, Recommended Pivot Tables,
   Diagram, Fancy Text, histogram, box, waterfall, funnel, treemap [formula,
   sheet]
6. Word, Mailings (nothing there yet): Envelopes, Labels, Mail Merge from an
   Excel list or CSV, with preview and check [refs]
7. Word, View: Read, Web, Outline, Draft, Several Pages, Split, New Window, Side
   by Side [word]; References: Add Text, Table of Authorities [refs]
8. Equation in all three [shapes]; PowerPoint: Thesaurus, Compare, Grayscale,
   Handout and Notes Master, Trigger, sound of a transition, Photo Album, Video,
   Audio, screen recording [deck, slides]
9. Draw: pens, highlighter, eraser on the page in all three [shapes]; Screenshot,
   Object, Signature Line [docx]; macros: not planned

**Shared by all three**

- [shared] A ribbon that fits every window width: groups shrink, then turn
  into one button with a drop-down, as in Office; tooltips; keyboard (Alt).
- [shared] One dialog and one side pane for everybody; pickers for symbols,
  date and time, colours (theme, standard, recent, any), shapes, icons, chart
  kinds, links.
- [shapes] `ed-shapes`: all preset shapes of the file formats with their
  handles and text areas, own drawn shapes, bent text for Fancy Text; then
  icons and Diagrams.
- [shapes] `ed-math`: equations, from Office files and typed.
- [spell] `ed-spell`: spelling for English and Nepali, simple grammar,
  AutoCorrect, own words, thesaurus.
- [print] Print with preview, for all four kinds of file.

**Word**

- Insert: Cover Page [docx], Blank Page [word], Page Break ✓, Table ✓,
  Pictures, Shapes, Icons, Diagram, Chart [docx ~], Link ✓, Bookmark,
  Cross-reference [refs], Comment ✓, Header ✓, Footer ✓, Page Number: place
  and format [word], Text Box, Fancy Text, Drop Cap, Signature Line [docx],
  Quick Parts (saved pieces, document properties, fields), Date & Time, Symbol
  [refs], Equation [shapes]
- Layout: Margins ✓ and own margins, Orientation ✓, Size ✓ and own size,
  Columns with a line between, Breaks ✓ plus column and text wrapping, Line
  Numbers, Hyphenation, Indent left and right, Spacing before and after
  [word]; Position, Wrap Text, Bring Forward, Send Backward, Selection Pane,
  Align, Group, Rotate [docx]
- Review: Spelling & Grammar, Thesaurus, Word Count ✓, Read Aloud, Check
  Accessibility, Language; Comments ✓, Show Comments; Track Changes ✓, All /
  Simple / No Markup / Original, what to show, list of all changes; Accept ✓,
  Reject ✓; Compare and Combine two files; Restrict Editing [refs]
- References: Table of Contents ✓, Footnote ✓, Endnote ✓ and their options;
  Caption, Table of Figures, Cross-reference; Citations and Bibliography;
  Index [refs]
- Design: themes, colours, fonts, style sets, paragraph spacing; Watermark,
  Page Colour, Page Borders [docx]
- View: Read, Print Layout ✓, Web, Outline, Draft; Ruler, Gridlines,
  Navigation Pane; Zoom ✓, One Page, Several Pages, Page Width; Split [word]
- Home: lists, style gallery and pane, format painter ~, paragraph and tab
  dialogs, borders and shading, sort, change case, show marks [word]
- Tabs that come with a selection: Table ✓ [word], Picture, Shape, Chart
  [docx], Header & Footer [word], Equation [shapes]

**Excel** (tabs: Home, Insert, Page Layout, Formulas, Data, Review, View)

- Insert: Pivot Table ~, Table ~ [formula]; Pictures, Shapes, Icons, Text Box,
  Fancy Text, Diagram, Charts ~ of every kind and recommended ones, Pivot
  Chart, Sparklines [sheet]; Slicer, Timeline [formula]; Link, Comment, Note ✓,
  Symbol [sheet]; Header & Footer [print]; Equation [shapes]
- Page Layout: Margins, Orientation, Size, Print Area, Breaks, Background,
  Print Titles; Scale to Fit; Gridlines and Headings on screen and on paper;
  Themes [print]; Bring Forward, Send Backward, Selection Pane, Align, Group,
  Rotate [sheet]
- Review: Spelling, Thesaurus, Workbook Statistics, Check Accessibility;
  Comments with replies, Notes ✓; Protect Sheet, Protect Workbook, Allow Edit
  Ranges [sheet]
- Formulas: Insert Function with help for each argument, the function library
  by kind, AutoSum ✓; Names ✓, Define, Use in Formula, Create from Selection;
  Trace Precedents and Dependents, Show Formulas, Error Checking, Evaluate
  Formula, Watch Window; Calculation Options [formula]
- Data: From Text/CSV; Sort ✓, Filter ✓ [sheet], Advanced; Text to Columns,
  Flash Fill, Remove Duplicates, Validation ✓, Consolidate; Goal Seek,
  Scenarios, Data Table; Group, Ungroup, Subtotal [formula]
- View: Normal, Page Break Preview, Page Layout [print]; Gridlines, Headings,
  Formula Bar; Zoom, 100%, Zoom to Selection; Freeze ✓, Split, New Window
  [sheet]

**PowerPoint**

- Insert: New Slide with the layouts [slides]; Table ✓, Pictures ✓, Shapes
  (all), Icons, Diagram, Link ✓, Action, Comment, Text Box ✓, Header & Footer,
  Date & Time, Slide Number, Fancy Text, Symbol, Video, Audio [deck]; Chart
  [slides ~]; Equation [shapes]
- Review (new): Spelling, Thesaurus, Check Accessibility, Language; New
  Comment, Delete, Previous, Next, Show Comments; Compare [deck]
- Home: Layout, Reset, Sections [deck]
- Design: Themes ~, variants, Slide Size, Format Background ✓ [slides]
- Transitions ~, Animations ~; Slide Show (new): From Beginning ✓, From Current
  ✓, Custom Show, Set Up, Hide Slide ✓, Rehearse Timings, Presenter View ✓
  [slides]
- View: Normal ✓, Outline, Slide Sorter ✓, Notes Page, Reading View; Slide
  Master, Handout Master, Notes Master; Ruler, Gridlines ✓, Guides ✓; Zoom, Fit
  [deck]

## 8. Known risks

- Scope: full Word parity is beyond a solo developer or small team in any
  language. Tiers 1-2 are realistic.
- Word layout engine: slow to build and hard to match Word's output.
- PDF renderer: heavy. Fonts are the main cost.
- Rust iteration speed: all UI is now Rust, so every chrome change needs a
  recompile. Keep `app` small and split it into crates that build fast.
- GPUI: pre-1.0, with breaking changes between releases; documentation is
  thinner than Tauri's; its direction follows Zed's needs. Pin the version.
- Drawing our own glyphs: GPUI's fast text path expects its own text system.
  If painting our glyphs is too slow, we need our own glyph cache (spike).
- Young dependencies: check that each crate is actively maintained before
  committing to it.

## 9. First spike (one week)

Build in GPUI: a window with a custom document element, Devanagari typed
through an input method, and shaped, wrapped text with a working cursor and
selection.

The spike answers one question: can GPUI, painting text shaped by our own
stack, give editing that feels native, including an input method? Throwaway
code is fine, but the `text` crate should survive.

- If it feels solid: GPUI is confirmed as the shell.
- Checkpoint at the end of day 4: if input-method typing cannot be made to
  work, stop and repeat days 1-4 in Tauri (canvas plus hidden text field).
  The `text` crate carries over unchanged.

Not in the spike: files, formatting, undo, AI, gpui-component.

### Setup (done 2026-12-16)

Rust 1.100.1 (MSVC), Windows SDK 10.0.26100, Nepali keyboard, workspace
skeleton, Carlito and Noto Sans Devanagari bundled in `assets/fonts`.

The Nepali keyboard sends finished characters, so it tests combining letters
but not composition with a candidate window. Testing that needs a composing
keyboard, such as Hindi Phonetic.

### Plan by day

1. Skeleton: GPUI window with one custom element that paints a display list
   from the engine (rectangles and lines first). Sharp at 100%, 125%, 150%
   and 200% display scaling.
2. Glyphs: load the bundled fonts with Skrifa, shape with HarfRust, paint
   glyphs both ways: as paths, and as images we rasterise and cache. Measure
   both. Check conjuncts and reph (क्ष, त्र, ज्ञ, श्र, र्म) against the same
   text in Word.
3. Wrapping: line breaks from ICU4X, wrapped to the element's width, rewrapped
   on resize. Cache shaped lines so only edited paragraphs are reshaped.
4. Input: implement `EntityInputHandler` on the document element, following
   GPUI's `input.rs` example. Show text being composed with an underline
   (`replace_and_mark_text_in_range`), and report caret bounds
   (`bounds_for_range`) so the candidate window appears beside the caret.
   Map GPUI's UTF-16 positions to the engine's. Checkpoint (see above).
5. Cursor and selection: grapheme clusters from ICU4X, arrow keys, Home/End,
   click to place (`character_index_for_point`), shift and drag to select,
   double-click for a word. Decide what Backspace removes in Devanagari (one
   code point or a whole cluster) by comparing with Word and Notepad.
6. Stress: a 10,000-paragraph text, plain-text copy and paste, typing speed.
7. Write up the findings and decide: keep GPUI or fall back to Tauri.

### Pass criteria

- A Devanagari sentence typed through the input method arrives with no lost,
  doubled or misplaced characters, and the candidate window sits at the caret.
- Conjuncts and reph look the same as in Word with the same font.
- The cursor never lands inside a cluster.
- A keystroke shows on screen within one frame (about 16 ms) in a long
  paragraph.
- Text stays sharp at every display scaling tested.

macOS and Linux are not tested this week. GPUI uses different graphics and
input code on each, so the same checks must be repeated there before GPUI is
final.

## 10. Open questions

- Team size and Rust experience?
- Commercial closed-source product, or learning/internal project?
- Target platforms (Windows, macOS, Linux, web)?
- Which OpenRouter model should be the default?
- Whose API key: each user's own (recommended), or one shared key? A shared
  key needs a server, because a key inside a desktop app can be extracted.
- How document glyphs get on screen in GPUI: outline paths (`paint_path`) or
  glyphs we rasterise and cache (`paint_image`)? The spike measures both.
- Use Parley for Tier 1 line layout, or write our own from the start?

## 11. Testing

- Corpus of real .docx, .xlsx and .pdf files from day one
- Round-trip tests: open, save, compare
- Fuzz every parser

## 12. Reference links

- HarfRust: https://github.com/harfbuzz/harfrust
- Parley: https://github.com/linebender/parley
- Rust GUI ecosystem tracker: https://areweguiyet.com/
- GPUI: https://github.com/zed-industries/gpui (docs: https://gpui.rs/docs/)
- GPUI examples, including text input: https://github.com/zed-industries/gpui/tree/main/crates/gpui/examples
- gpui-component: https://github.com/longbridge/gpui-kit
- OpenRouter tool calling: https://openrouter.ai/docs/guides/features/tool-calling
- OpenRouter provider routing: https://openrouter.ai/docs/guides/routing/provider-selection
- OpenRouter sign-in (OAuth): https://openrouter.ai/docs/guides/overview/auth/oauth