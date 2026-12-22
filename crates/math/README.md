# How to use ed-math

Equations (Insert > Equation) from the crate ed-math, in the tree and tested; real Word opens all 142 of its equations clean:
1. **File:** `ed_math::read(xml)` takes one `m:oMath` and returns a `Row`; `write(&row, look)` writes it back. `look` is the `w:rPr` or `a:rPr` markup that names Cambria Math. For `m:oMathPara` use `read_display` and `write_display`.
2. **Font:** `MathFont::new(bytes, 1)` for `cambria.ttc`; load it once and keep it. There is no free fallback font yet.
3. **Layout:** `layout(&row, &Settings { font, id, words, size, display, width })`. `display` means on its own line, and `width` breaks long equations. `words` is your text shaper, used for plain words and Devanagari.
4. **Drawing:** draw `runs`, `rules` and `strokes` from the left end of the baseline, with y going down. Show `empty` as boxes on screen only. `format` 0 is the paragraph's look; n is `formats[n-1]`.
5. **Editing:** `Editor::new(row)`, then `type_char`, `paste` (also takes LaTeX), `delete(forward)`, `go_to(Move, extend)`, `insert(row)` and `table(..)`. Call `finish()` on leaving. `Change::Built` is an undo step of its own.
6. **Mouse and caret:** `layout.place_at(point)`, `layout.caret(&place)`, `layout.selected(&path, range)`; for up and down, `editor.go_vertically(&layout, up, extend)`.
7. **Ribbon:** `EQUATIONS` is the gallery and `STRUCTURES` holds the menus (`label`, `sample`, `items`). Insert with `editor.insert(item.row())`. `symbols()` lists the signs.
8. **Text forms:** `from_linear` and `to_linear`, `from_latex` and `to_latex`.
