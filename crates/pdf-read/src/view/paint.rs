//! Patterns, shadings, soft masks and layers.

use super::*;

/// Most pixels of a picture made here; larger areas get a coarser one.
const MAX_PIXELS: f64 = 4e6;
/// Colours of a shading that a function gives for each point.
const MAX_SMOOTH_PIXELS: f64 = 250_000.0;
/// Pixels of a pattern cell for each one on the page, across and down.
const CELL_DETAIL: f64 = 2.0;
/// As good as without an end, but still exact.
const FAR: f64 = 1e6;

pub(super) enum Pattern {
    Shading {
        shading: Box<Shading>,
        matrix: Matrix,
    },
    Tiling {
        cell: Form,
        bounds: Rect,
        step: [f64; 2],
    },
}

/// A pattern as the current colour.
pub(super) struct PatternPaint {
    pattern: Rc<Pattern>,
    /// From the units of the content that set it to pixels.
    base: Matrix,
    /// For patterns without colours of their own.
    color: [f64; 3],
}

/// Hides what is painted where a form has little light, or alpha.
pub(super) struct SoftMask {
    form: Rc<XObject>,
    matrix: Matrix,
    luminosity: bool,
    backdrop: [f64; 3],
    transfer: Option<Function>,
    /// What the form paints, once it was needed.
    items: OnceCell<Vec<Item>>,
}

/// A picture that covers `rect`, and the matrix from the page to its pixels.
struct Grid {
    rect: Rect,
    width: usize,
    height: usize,
    matrix: Matrix,
}

impl Grid {
    /// Pixels like those of the page, unless these are more than `most`.
    fn over(area: &Rect, most: f64) -> Self {
        let rect = Rect {
            x0: area.x0.floor(),
            y0: area.y0.floor(),
            x1: area.x1.ceil().max(area.x0.floor() + 1.0),
            y1: area.y1.ceil().max(area.y0.floor() + 1.0),
        };
        let scale = (most / (rect.width() * rect.height())).sqrt().min(1.0);
        let width = (rect.width() * scale).ceil().max(1.0);
        let height = (rect.height() * scale).ceil().max(1.0);
        let (sx, sy) = (width / rect.width(), height / rect.height());
        Self {
            matrix: [sx, 0.0, 0.0, sy, -rect.x0 * sx, -rect.y0 * sy],
            rect,
            width: width as usize,
            height: height as usize,
        }
    }
}

pub(super) fn from_ed(r: ed_render::Rect) -> Rect {
    let [x0, y0, x1, y1] = [r.x, r.y, r.x + r.w, r.y + r.h].map(f64::from);
    Rect { x0, y0, x1, y1 }
}

impl Drawer<'_> {
    pub(super) fn fill_path(&mut self, path: &[Seg], even_odd: bool) -> Result<(), Stop> {
        if self.is_off_now() {
            return Ok(());
        }
        self.blended(|this| {
            let state = &this.state;
            match &state.fill.paint {
                Paint::Color(rgb) => {
                    let color = color(*rgb, state.fill.alpha);
                    this.canvas.fill(path, even_odd, &state.clip, color)
                }
                Paint::Pattern(pattern) => {
                    let (pattern, alpha) = (pattern.clone(), state.fill.alpha);
                    if state.clip.is_outside(&bounds(path)) {
                        return Ok(());
                    }
                    let outline = this.canvas.outline(path, even_odd, &state.clip);
                    this.paint_pattern(&pattern, &outline, alpha)
                }
                Paint::Nothing => Ok(()),
            }
        })
    }

    pub(super) fn stroke_path(&mut self, path: &[Seg]) -> Result<(), Stop> {
        if self.is_off_now() {
            return Ok(());
        }
        self.blended(|this| {
            let state = &this.state;
            let stroke = Stroke {
                pen: state.pen,
                dash: &state.dash.0,
                phase: state.dash.1,
                matrix: state.matrix,
            };
            match &state.stroke.paint {
                Paint::Color(rgb) => {
                    let color = color(*rgb, state.stroke.alpha);
                    this.canvas.stroke(path, &stroke, &state.clip, color)
                }
                Paint::Pattern(pattern) => {
                    let (pattern, alpha) = (pattern.clone(), state.stroke.alpha);
                    let outline = this.canvas.stroke_outline(path, &stroke, &state.clip);
                    this.paint_pattern(&pattern, &outline, alpha)
                }
                Paint::Nothing => Ok(()),
            }
        })
    }

    /// Runs `paint` and then gives what it painted the blend mode and the
    /// soft mask of the state.
    pub(super) fn blended(
        &mut self,
        paint: impl FnOnce(&mut Self) -> Result<(), Stop>,
    ) -> Result<(), Stop> {
        let blend = std::mem::take(&mut self.state.blend);
        let mask = self.state.mask.take();
        if blend == Blend::Normal && mask.is_none() {
            return paint(self);
        }
        let from = self.canvas.items.len();
        self.last_text = None;
        paint(self)?;
        self.combine(from, 1.0, blend, mask.as_ref())?;
        (self.state.blend, self.state.mask) = (blend, mask);
        Ok(())
    }

    /// Makes one of the items since `from`.
    pub(super) fn combine(
        &mut self,
        from: usize,
        alpha: f64,
        blend: Blend,
        mask: Option<&Rc<SoftMask>>,
    ) -> Result<(), Stop> {
        self.last_text = None;
        if self.canvas.items.len() <= from {
            return Ok(());
        }
        if let Some(mask) = mask {
            self.apply_mask(from, mask)?;
        }
        let items = &mut self.canvas.items;
        if blend == Blend::Normal {
            if alpha >= 1.0 {
                return Ok(());
            }
            if let [
                Item::Rect { color, .. }
                | Item::Line { color, .. }
                | Item::Path { color, .. }
                | Item::Glyphs { color, .. },
            ] = &mut items[from..]
            {
                let faded = f64::from(color.0 & 255) * alpha;
                color.0 = color.0 & !255 | faded.round() as u32;
                return Ok(());
            }
        }
        if items.len() > from {
            let items = items.split_off(from);
            self.canvas.spend(1)?;
            self.canvas.items.push(Item::Layer(Layer {
                clip: None,
                alpha: alpha as f32,
                blend,
                items,
            }));
        }
        Ok(())
    }

    /// Paints items into pixels.
    fn rasterize(&mut self, items: &[Item], grid: &Grid, color: [f32; 4]) -> Surface {
        let pixels = grid.width * grid.height;
        self.canvas.work = self.canvas.work.saturating_sub(pixels);
        let mut surface = Surface::new(grid.width, grid.height, color);
        let renderer = &*self.renderer;
        let outlines = |font, glyph, size| renderer.outline(font, glyph, size);
        let mut painter = Painter::new(&self.pictures, &outlines);
        painter.paint(&mut surface, items, grid.matrix);
        surface
    }

    /// Adds a picture that lies over `rect`.
    fn push_pixels(&mut self, bitmap: Bitmap, rect: &Rect) -> Result<Option<Item>, Stop> {
        self.canvas.spend(1)?;
        let Some(left) = self.decoded.checked_sub(bitmap.pixels.len()) else {
            self.unsupported.insert("very large picture");
            return Ok(None);
        };
        self.decoded = left;
        let key = self.new_key();
        self.pictures.insert(key.clone(), pictures::picture(bitmap));
        Ok(Some(Item::Image {
            rect: canvas::ed_rect(rect),
            media: key,
        }))
    }

    fn apply_mask(&mut self, from: usize, mask: &Rc<SoftMask>) -> Result<(), Stop> {
        let items = self.canvas.items.split_off(from);
        let areas = items.iter().filter_map(Item::bounds).map(from_ed);
        let area = areas.reduce(|a, b| union(&a, &b));
        let area = area.and_then(|area| area.intersection(&self.state.clip.rect));
        let Some(area) = area else { return Ok(()) };
        if mask.items.get().is_none() {
            let from = self.canvas.items.len();
            let mut state = State::new(mask.matrix, 0.0, 0.0);
            state.clip.rect = self.page_rect;
            let state = std::mem::replace(&mut self.state, state);
            if let XObject::Form(form) = &*mask.form {
                self.draw_form(form, &Rc::new(PageResources::new(Dict::default())))?;
            }
            self.state = state;
            let _ = mask.items.set(self.canvas.items.split_off(from));
        }
        let mask_items = mask.items.get().map_or(&[][..], Vec::as_slice);
        let grid = Grid::over(&area, MAX_PIXELS);
        let backdrop = if mask.luminosity {
            let [r, g, b] = mask.backdrop.map(|v| v as f32);
            [r, g, b, 1.0]
        } else {
            [0.0; 4]
        };
        let light = self.rasterize(mask_items, &grid, backdrop);
        let table: Vec<f32> = (0..=255u8)
            .map(|v| {
                let v = f64::from(v) / 255.0;
                let transfer = mask.transfer.as_ref().map(|transfer| transfer.eval(&[v]));
                let v = transfer.and_then(|v| v.first().copied()).unwrap_or(v);
                v.clamp(0.0, 1.0) as f32
            })
            .collect();
        let light: Vec<f32> = light
            .pixels
            .iter()
            .map(|&[r, g, b, a]| {
                let v = if mask.luminosity {
                    0.3 * r + 0.59 * g + 0.11 * b
                } else {
                    a
                };
                table[(v * 255.0 + 0.5) as usize]
            })
            .collect();
        if light.iter().all(|v| *v > 0.996) {
            self.canvas.items.extend(items);
            return Ok(());
        }
        if light.iter().all(|v| *v < 0.004) {
            return Ok(());
        }
        let mut surface = self.rasterize(&items, &grid, [0.0; 4]);
        for (pixel, light) in surface.pixels.iter_mut().zip(light) {
            *pixel = pixel.map(|v| v * light);
        }
        let image = self.push_pixels(surface.bitmap(), &grid.rect)?;
        self.canvas.items.extend(image);
        Ok(())
    }

    /// The soft mask of a graphics state dictionary.
    pub(super) fn soft_mask(&mut self, value: &Object) -> Result<Option<Rc<SoftMask>>, Stop> {
        let Ok(Object::Dict(dict)) = self.document.resolve(value) else {
            return Ok(None);
        };
        let Some(group) = dict.get("G") else {
            return Ok(None);
        };
        let matrix = self.state.matrix;
        let number = group.as_reference().map(|group| group.number);
        let known = self.masks.iter().rev().take(8);
        for (_, mask) in known.filter(|(known, _)| number.is_some() && *known == number) {
            if mask.matrix == matrix && mask.source == dict {
                return Ok(Some(mask.mask.clone()));
            }
        }
        let Some(form) = self.load_object(group)? else {
            return Ok(None);
        };
        let XObject::Form(Form { space, .. }) = &*form else {
            return Ok(None);
        };
        let get = |key| self.document.lookup(&dict, key).unwrap_or(Object::Null);
        let backdrop = get("BC");
        let backdrop = backdrop
            .as_array()
            .and_then(|values| self.document.numbers_of(&backdrop, values.len()));
        let space = space.as_ref().unwrap_or(&ColorSpace::Gray);
        let mask = Rc::new(SoftMask {
            luminosity: !get("S").is_name("Alpha"),
            backdrop: space.rgb(&backdrop.unwrap_or_else(|| space.initial())),
            transfer: Function::load(self.document, &get("TR")),
            matrix,
            form: form.clone(),
            items: OnceCell::new(),
        });
        self.masks.push((
            number,
            KnownMask {
                matrix,
                source: dict,
                mask: mask.clone(),
            },
        ));
        Ok(Some(mask))
    }

    /// Paints a picture's ink, which is a pattern, through its stencil.
    pub(super) fn paint_through(&mut self, area: &[Seg], stencil: Item) -> Result<(), Stop> {
        let from = self.canvas.items.len();
        self.fill_path(area, false)?;
        let items = OnceCell::new();
        let _ = items.set(vec![stencil]);
        let mask = Rc::new(SoftMask {
            form: Rc::new(XObject::Nothing),
            matrix: IDENTITY,
            luminosity: false,
            backdrop: [0.0; 3],
            transfer: None,
            items,
        });
        self.combine(from, 1.0, Blend::Normal, Some(&mask))
    }

    pub(super) fn set_pattern(
        &mut self,
        stroke: bool,
        operands: &[Object],
        resources: &PageResources,
    ) -> Result<(), Stop> {
        let ColorSpace::Pattern(space) = &*self.ink(stroke).space.clone() else {
            return Ok(());
        };
        let Some(Object::Name(name)) = operands.last() else {
            return Ok(());
        };
        let pattern = cached(&resources.patterns, name, || {
            let found = resources.lookup.find(self.document, "Pattern", name);
            let Some(object) = found.and_then(|found| self.document.resolve(&found).ok()) else {
                return Ok(None);
            };
            let pattern = self.load_pattern(&object, resources)?;
            if pattern.is_none() {
                self.unsupported.insert("pattern");
            }
            Ok(pattern.map(Rc::new))
        })?;
        let values: Vec<f64> = operands.iter().filter_map(Object::as_number).collect();
        let color = space.as_ref().map(|space| space.rgb(&values));
        let base = self.base;
        self.ink(stroke).paint = match pattern {
            Some(pattern) => Paint::Pattern(Rc::new(PatternPaint {
                pattern,
                base,
                color: color.unwrap_or_default(),
            })),
            None => Paint::Nothing,
        };
        Ok(())
    }

    fn load_pattern(
        &mut self,
        object: &Object,
        resources: &PageResources,
    ) -> Result<Option<Pattern>, Stop> {
        let Some(dict) = object.as_dict() else {
            return Ok(None);
        };
        let get = |key| self.document.lookup(dict, key).unwrap_or(Object::Null);
        if get("PatternType").as_int() == Some(2) {
            let shading = dict.get("Shading");
            let shading = shading
                .and_then(|shading| Shading::load(self.document, &resources.lookup, shading));
            let matrix = self.document.numbers_of(&get("Matrix"), 6);
            let matrix = matrix.and_then(|matrix| matrix.try_into().ok());
            return Ok(shading.map(|shading| Pattern::Shading {
                shading: Box::new(shading),
                matrix: matrix.unwrap_or(IDENTITY),
            }));
        }
        let Object::Stream(stream) = object else {
            return Ok(None);
        };
        let number = |key| get(key).as_number().map_or(0.0, f64::abs);
        let step = [number("XStep"), number("YStep")];
        let uncolored = get("PaintType").as_int() == Some(2);
        let Some(content) = self.decode(stream)? else {
            return Ok(None);
        };
        let cell = Form {
            uncolored,
            group: false,
            ..self.form(dict, content)
        };
        let Some(bounds) = cell.bounds.filter(|b| b.width() > 0.0 && b.height() > 0.0) else {
            return Ok(None);
        };
        let or = |step: f64, size: f64| if step > 0.0 { step } else { size };
        Ok(Some(Pattern::Tiling {
            step: [or(step[0], bounds.width()), or(step[1], bounds.height())],
            bounds,
            cell,
        }))
    }

    fn paint_pattern(
        &mut self,
        paint: &PatternPaint,
        outline: &[Seg],
        alpha: f64,
    ) -> Result<(), Stop> {
        if outline.is_empty() {
            return Ok(());
        }
        self.canvas.spend(outline.len())?;
        match &*paint.pattern {
            Pattern::Shading { shading, matrix } => {
                if let Some(background) = shading.background {
                    let mut cmds = Vec::new();
                    canvas::append(&mut cmds, outline.iter().copied(), true);
                    self.canvas.items.push(Item::Path {
                        cmds,
                        color: color(background, alpha),
                        stroke: None,
                    });
                }
                self.paint_shading(shading, multiply(*matrix, paint.base), outline, alpha)
            }
            Pattern::Tiling { cell, bounds, step } => {
                let matrix = multiply(cell.matrix, paint.base);
                self.paint_tiles(cell, bounds, *step, matrix, paint.color, outline, alpha)
            }
        }
    }

    /// The `sh` operator: paints all of the visible area.
    pub(super) fn shade(&mut self, name: &[u8], resources: &PageResources) -> Result<(), Stop> {
        if self.is_off_now() {
            return Ok(());
        }
        let shading = cached(&resources.shadings, name, || {
            let found = resources.lookup.find(self.document, "Shading", name);
            let shading =
                found.and_then(|found| Shading::load(self.document, &resources.lookup, &found));
            Ok::<_, Stop>(shading.map(Rc::new))
        })?;
        let Some(shading) = shading else {
            self.unsupported.insert("shading");
            return Ok(());
        };
        self.blended(|this| {
            let clip = &this.state.clip;
            let area = rect_path(&clip.rect);
            let outline = this.canvas.outline(&area, false, clip);
            let (matrix, alpha) = (this.state.matrix, this.state.fill.alpha);
            this.canvas.spend(outline.len())?;
            this.paint_shading(&shading, matrix, &outline, alpha)
        })
    }

    fn paint_shading(
        &mut self,
        shading: &Shading,
        matrix: Matrix,
        outline: &[Seg],
        alpha: f64,
    ) -> Result<(), Stop> {
        let mut clip = Clip {
            rect: bounds(outline),
            shape: None,
        };
        let mut outline = Cow::Borrowed(outline);
        if let Some(bounds) = &shading.bounds {
            let work = &mut self.canvas.work;
            let box_path = rect_path(bounds).map(|seg| seg.map(matrix));
            clip.intersect(&box_path, false, TOLERANCE, work);
            if let Some(cut) = clip.apply(&outline, TOLERANCE, work) {
                outline = Cow::Owned(cut);
            }
        }
        if outline.is_empty() || clip.is_empty() {
            return Ok(());
        }
        let mut cmds = Vec::new();
        canvas::append(&mut cmds, outline.iter().copied(), true);
        if let Some(gradient) = shading.gradient(matrix, alpha) {
            self.canvas.items.push(Item::Gradient { cmds, gradient });
            return Ok(());
        }
        let most = if shading.is_smooth() {
            MAX_SMOOTH_PIXELS
        } else {
            MAX_PIXELS
        };
        let grid = Grid::over(&clip.rect, most);
        let bitmap = shading.pixels(
            multiply(matrix, grid.matrix),
            grid.width,
            grid.height,
            &mut self.canvas.work,
        );
        let image = self.push_pixels(bitmap, &grid.rect)?;
        self.push_layer(cmds, alpha, image);
        Ok(())
    }

    /// Adds items cut by an outline.
    fn push_layer(
        &mut self,
        clip: Vec<PathCmd>,
        alpha: f64,
        items: impl IntoIterator<Item = Item>,
    ) {
        let items: Vec<Item> = items.into_iter().collect();
        if !items.is_empty() {
            self.canvas.items.push(Item::Layer(Layer {
                clip: Some(clip),
                alpha: alpha as f32,
                blend: Blend::Normal,
                items,
            }));
        }
    }

    /// Draws one cell of a pattern and takes the items off the page again.
    fn run_cell(
        &mut self,
        cell: &Form,
        matrix: Matrix,
        color: [f64; 3],
    ) -> Result<Vec<Item>, Stop> {
        let mut state = State::new(matrix, 0.0, 0.0);
        state.clip.rect = Rect {
            x0: -FAR,
            y0: -FAR,
            x1: FAR,
            y1: FAR,
        };
        state.fill.paint = Paint::Color(color);
        state.stroke.paint = Paint::Color(color);
        let state = std::mem::replace(&mut self.state, state);
        let from = self.canvas.items.len();
        self.last_text = None;
        let resources = Rc::new(PageResources::new(Dict::default()));
        self.draw_content(cell, IDENTITY, &resources)?;
        self.state = state;
        self.last_text = None;
        Ok(self.canvas.items.split_off(from))
    }

    #[expect(clippy::too_many_arguments)]
    fn paint_tiles(
        &mut self,
        cell: &Form,
        area: &Rect,
        step: [f64; 2],
        matrix: Matrix,
        color: [f64; 3],
        outline: &[Seg],
        alpha: f64,
    ) -> Result<(), Stop> {
        let Some(back) = invert(matrix) else {
            return Ok(());
        };
        let mut visible = bounds(outline);
        let mut cmds = Vec::new();
        canvas::append(&mut cmds, outline.iter().copied(), true);
        // Tiles that only touch the outline do not count.
        let margin = |size: f64| (size / 4.0).min(0.01);
        let (x, y) = (margin(visible.width()), margin(visible.height()));
        visible.x0 += x;
        visible.x1 -= x;
        visible.y0 += y;
        visible.y1 -= y;
        let seen = bounds(&rect_path(&visible).map(|seg| seg.map(back)));
        let first = |low: f64, end: f64, step: f64| ((low - end) / step).ceil();
        let last = |high: f64, start: f64, step: f64| ((high - start) / step).floor();
        let (i0, i1) = (
            first(seen.x0, area.x1, step[0]),
            last(seen.x1, area.x0, step[0]),
        );
        let (j0, j1) = (
            first(seen.y0, area.y1, step[1]),
            last(seen.y1, area.y0, step[1]),
        );
        if !(i1 >= i0 && j1 >= j0) {
            return Ok(());
        }
        if i0 == i1 && j0 == j1 {
            let shift = [1.0, 0.0, 0.0, 1.0, i0 * step[0], j0 * step[1]];
            let items = self.run_cell(cell, multiply(shift, matrix), color)?;
            self.push_layer(cmds, alpha, items);
            return Ok(());
        }
        // One cell as pixels, then the area from these, so that no seams
        // show between the tiles.
        let size = [
            matrix[0].hypot(matrix[1]) * step[0],
            matrix[2].hypot(matrix[3]) * step[1],
        ];
        let detail = (MAX_PIXELS / (size[0] * size[1])).sqrt().min(CELL_DETAIL);
        let [width, height] = size.map(|size| (size * detail).round().clamp(1.0, MAX_PIXELS));
        let to_cell = [
            width / step[0],
            0.0,
            0.0,
            height / step[1],
            -area.x0 * width / step[0],
            -area.y0 * height / step[1],
        ];
        let items = self.run_cell(cell, to_cell, color)?;
        let mut surface = Surface::new(width as usize, height as usize, [0.0; 4]);
        self.canvas.work = self.canvas.work.saturating_sub(surface.pixels.len());
        let renderer = &*self.renderer;
        let outlines = |font, glyph, size| renderer.outline(font, glyph, size);
        let mut painter = Painter::new(&self.pictures, &outlines);
        // Tiles may be larger than the steps between them.
        let before = |size: f64, step: f64| ((size / step - 1e-6).ceil() as i32 - 1).clamp(0, 3);
        for j in (0..=before(area.height(), step[1])).rev() {
            for i in (0..=before(area.width(), step[0])).rev() {
                let (x, y) = (-f64::from(i) * width, -f64::from(j) * height);
                painter.paint(&mut surface, &items, [1.0, 0.0, 0.0, 1.0, x, y]);
            }
        }
        let grid = Grid::over(&bounds(outline), MAX_PIXELS);
        let Some(back) = invert(multiply(matrix, grid.matrix)) else {
            return Ok(());
        };
        self.canvas.work = self.canvas.work.saturating_sub(grid.width * grid.height);
        let mut out = Surface::new(grid.width, grid.height, [0.0; 4]);
        for (index, pixel) in out.pixels.iter_mut().enumerate() {
            let (x, y) = (index % grid.width, index / grid.width);
            let [x, y] = apply(back, x as f64 + 0.5, y as f64 + 0.5);
            let u = ((x - area.x0) / step[0]).rem_euclid(1.0) * width;
            let v = ((y - area.y0) / step[1]).rem_euclid(1.0) * height;
            *pixel = surface.wrapped(u, v);
        }
        let image = self.push_pixels(out.bitmap(), &grid.rect)?;
        self.push_layer(cmds, alpha, image);
        Ok(())
    }
}

pub(super) struct KnownMask {
    matrix: Matrix,
    source: Dict,
    mask: Rc<SoftMask>,
}
