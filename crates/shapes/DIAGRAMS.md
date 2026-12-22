# How to use the diagrams of ed-shapes

Diagrams (Insert > Diagram) from ed-shapes, in the tree and tested:
1. `use ed_shapes::{Diagram, DiagramGroup, Entry, Paint, diagram};`
2. Gallery: `Diagram::all()` (20 of them), with `label()`, `purpose()` (tooltip), `group()`; `DiagramGroup::ALL` for the headings. Save the kind as `d.name()`, get it back with `Diagram::from_name`.
3. The input is a list as one types it: `Entry { text, level }`, level 0 is the outermost.
4. `diagram(kind, &entries, frame, &measure) -> Vec<DiagramShape>`, back to front. `measure(text, size, width) -> (width, height)` wraps the text in your theme font. Call it again whenever the list or the frame changes.
5. Each shape: `preset` + `adjusts` (as for every other shape), `frame`, `turn` (degrees clockwise), `flip_v`.
6. Text: `entries` are the numbers of the entries in it, one paragraph each; `size` in the unit of your frame; `is_list`: left, with bullets, from the top; otherwise in the middle.
7. Color: accent color number `tone % 6`, or always the first for one color. `paint`: Strong = filled, text in the light color; Light = 75 % tint, dark text; Clear = about half transparent, dark text; Framed = white with a line; Arrow = lighter accent; Line = line only; Bare = text only, dark; Over = text only, light.
8. Insert as one group of ordinary shapes: opens everywhere, one undo step. Keep `name()` and the list with the group if the text pane is to be opened again later.
9. Not there yet: reading the diagrams that Office stores as such (they stay as they are), and saving ours as one of those. Nobody has opened a file with one of these groups in Office yet: please do.
From the lead: the pictures look very good. White text on the yellow accent is hard to read (Office does it too; we do better): when the contrast of the light color on the fill is under 3 : 1, take the dark one.
