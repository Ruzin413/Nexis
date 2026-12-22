//! Text.

use super::*;

impl Drawer<'_> {
    pub(super) fn set_line(&mut self, matrix: Matrix) {
        self.line_matrix = matrix;
        self.text_matrix = matrix;
    }

    pub(super) fn move_line(&mut self, x: f64, y: f64) {
        let shift = [1.0, 0.0, 0.0, 1.0, x, y];
        self.set_line(multiply(shift, self.line_matrix));
    }

    pub(super) fn end_text(&mut self) {
        if !self.text_clip.is_empty() {
            let path = std::mem::take(&mut self.text_clip);
            let work = &mut self.canvas.work;
            self.state.clip.intersect(&path, false, TOLERANCE, work);
        }
    }

    pub(super) fn font_by_name(&mut self, name: &[u8], resources: &PageResources) -> Option<usize> {
        let font = cached(&resources.fonts, name, || {
            let font = resources.lookup.find(self.document, "Font", name);
            Ok::<_, Stop>(font.and_then(|font| self.font(&font)))
        });
        font.ok().flatten()
    }

    pub(super) fn font(&mut self, object: &Object) -> Option<usize> {
        let number = object.as_reference().map(|reference| reference.number);
        if let Some(index) = number.and_then(|number| self.renderer.font_numbers.get(&number)) {
            return Some(*index);
        }
        let Ok(Object::Dict(dict)) = self.document.resolve(object) else {
            return None;
        };
        let source = self.renderer.source.as_ref();
        let font = DrawFont::load(self.document, &dict, &mut self.decoded, source);
        let index = self.renderer.fonts.len();
        self.renderer.fonts.push(Arc::new(font));
        if let Some(number) = number {
            self.renderer.font_numbers.insert(number, index);
        }
        Some(index)
    }

    pub(super) fn show_operator(
        &mut self,
        word: &[u8],
        operands: &[Object],
        resources: &Rc<PageResources>,
    ) -> Result<(), Stop> {
        let mut operand = operands.first();
        if word == b"\"" {
            [self.state.word_space, self.state.char_space] = numbers(operands).unwrap_or_default();
            operand = operands.get(2);
        }
        if word == b"\"" || word == b"'" {
            self.move_line(0.0, -self.state.leading);
        }
        let Some(operand) = operand else {
            return Ok(());
        };
        let items = match operand {
            Object::Array(items) => items.as_slice(),
            other => std::slice::from_ref(other),
        };
        self.start_part();
        let shown = self.blended(|this| {
            for item in items {
                match item {
                    Object::String(bytes) => this.show(bytes, resources)?,
                    other => {
                        let shift = other.as_number().unwrap_or(0.0) / -1000.0 * this.state.size;
                        this.advance(shift);
                    }
                }
            }
            if this.pattern_text.is_empty() {
                return Ok(());
            }
            let text = std::mem::take(&mut this.pattern_text);
            this.fill_path(&text, false)
        });
        self.end_part();
        shown
    }

    pub(super) fn advance(&mut self, shift: f64) {
        let font = self.state.font.map(|font| &self.renderer.fonts[font]);
        let shift = if font.is_some_and(|font| font.codes.vertical) {
            [1.0, 0.0, 0.0, 1.0, 0.0, shift]
        } else {
            [1.0, 0.0, 0.0, 1.0, shift * self.state.stretch, 0.0]
        };
        self.text_matrix = multiply(shift, self.text_matrix);
    }

    pub(super) fn show(
        &mut self,
        mut bytes: &[u8],
        resources: &Rc<PageResources>,
    ) -> Result<(), Stop> {
        let Some(index) = self.state.font else {
            return Ok(());
        };
        let font = self.renderer.fonts[index].clone();
        self.used_fonts.insert(index);
        let (size, stretch) = (self.state.size, self.state.stretch);
        let across = [size * stretch, 0.0, 0.0, size, 0.0, self.state.rise];
        let visible = !self.is_off_now();
        while !bytes.is_empty() {
            let shown = font.codes.next(&mut bytes);
            self.glyphs += 1;
            if self.glyphs > self.document.limits().glyphs {
                return Err(Stop);
            }
            let mut matrix = multiply(multiply(across, self.text_matrix), self.state.matrix);
            if font.codes.vertical {
                // The origin is at the top centre of the character cell.
                matrix = multiply([1.0, 0.0, 0.0, 1.0, -0.5, -0.88], matrix);
            }
            if !visible || !matrix.iter().all(|v| v.is_finite()) {
                // Only moves on.
            } else if self.texts.is_some() {
                self.add_to_part(&font, &shown, matrix)?;
            } else if let Some(type3) = &font.type3 {
                self.draw_procedure(index, type3, shown.code, matrix, resources)?;
            } else if let Some(outline) = font.outline(&shown) {
                self.draw_glyph(index, shown.code, &outline, matrix)?;
            }
            let mut shift = shown.advance * size + self.state.char_space;
            if shown.is_space {
                shift += self.state.word_space;
            }
            self.advance(shift);
        }
        Ok(())
    }

    pub(super) fn draw_glyph(
        &mut self,
        font: usize,
        code: u32,
        outline: &Outline,
        matrix: Matrix,
    ) -> Result<(), Stop> {
        let state = &self.state;
        let mode = state.mode;
        let [a, b, c, d, x, y] = matrix;
        // Text on the page is mostly upright and not clipped.
        let area = bounds(&rect_path(&outline.bounds).map(|seg| seg.map(matrix)));
        if mode < 4 && state.clip.is_outside(&area) {
            return Ok(());
        }
        if let (0, Paint::Color(rgb)) = (mode, &state.fill.paint)
            && state.clip.shape.is_none()
            && contains(&state.clip.rect, &area)
        {
            let color = color(*rgb, state.fill.alpha);
            let upright = b.abs() + c.abs() + (a + d).abs() < 1e-4 * a.abs() && a > 0.0;
            self.canvas.spend(outline.path.len())?;
            let last = self
                .last_text
                .filter(|last| last + 1 == self.canvas.items.len());
            let last = last.map(|last| &mut self.canvas.items[last]);
            if let (Some(first), true) = (self.renderer.first_font, upright) {
                let glyph = Glyph {
                    font: FontId(first.saturating_add(font as u32)),
                    id: code,
                    x: 0.0,
                    y: 0.0,
                };
                if let Some(Item::Glyphs {
                    origin,
                    size,
                    color: same,
                    glyphs,
                }) = last
                    && *same == color
                    && (*size - a as f32).abs() < 1e-3
                    && origin.y == y as f32
                    && glyphs.len() < MAX_RUN
                {
                    let x = x as f32 - origin.x;
                    glyphs.push(Glyph { x, ..glyph });
                    return Ok(());
                }
                self.last_text = Some(self.canvas.items.len());
                self.canvas.items.push(Item::Glyphs {
                    origin: ed_render::Point::new(x as f32, y as f32),
                    size: a as f32,
                    color,
                    glyphs: vec![glyph],
                });
                return Ok(());
            }
            let path = outline.path.iter().map(|seg| seg.map(matrix));
            if let Some(Item::Path {
                cmds, color: same, ..
            }) = last
                && *same == color
                && cmds.len() < MAX_TEXT_PATH
            {
                canvas::append(cmds, path, true);
                return Ok(());
            }
            let mut cmds = Vec::new();
            canvas::append(&mut cmds, path, true);
            self.last_text = Some(self.canvas.items.len());
            self.canvas.items.push(Item::Path {
                cmds,
                color,
                stroke: None,
            });
            return Ok(());
        }
        let path: Vec<Seg> = outline.path.iter().map(|seg| seg.map(matrix)).collect();
        if matches!(mode, 0 | 4) && matches!(state.fill.paint, Paint::Pattern(_)) {
            self.canvas.spend(path.len())?;
            self.pattern_text.extend(&path);
        } else if matches!(mode, 0 | 2 | 4 | 6) {
            self.fill_path(&path, false)?;
        }
        if matches!(mode, 1 | 2 | 5 | 6) {
            self.stroke_path(&path)?;
        }
        if (4..=7).contains(&mode) {
            self.canvas.spend(path.len())?;
            self.text_clip.extend(path);
        }
        Ok(())
    }

    pub(super) fn draw_procedure(
        &mut self,
        font: usize,
        type3: &Type3,
        code: u32,
        matrix: Matrix,
        resources: &Rc<PageResources>,
    ) -> Result<(), Stop> {
        if self.state.mode == 3 {
            return Ok(());
        }
        let form = match self.procedures.get(&(font, code)) {
            Some(form) => form.clone(),
            None => {
                let form = self.load_procedure(type3, code)?.map(Rc::new);
                self.procedures.insert((font, code), form.clone());
                form
            }
        };
        let Some(form) = form else { return Ok(()) };
        let user = std::mem::replace(&mut self.state.matrix, matrix);
        self.draw_form(&form, resources)?;
        self.state.matrix = user;
        Ok(())
    }

    pub(super) fn load_procedure(
        &mut self,
        type3: &Type3,
        code: u32,
    ) -> Result<Option<Form>, Stop> {
        let Some(Object::Stream(stream)) = type3
            .procedures
            .get(&code)
            .and_then(|procedure| self.document.resolve(procedure).ok())
        else {
            return Ok(None);
        };
        let Some(content) = self.decode(&stream)? else {
            return Ok(None);
        };
        let resources = type3.resources.clone();
        Ok(Some(Form {
            content,
            matrix: type3.matrix,
            bounds: None,
            resources: resources.map(|dict| Rc::new(PageResources::new(dict))),
            group: false,
            isolated: false,
            space: None,
            uncolored: false,
        }))
    }
}
