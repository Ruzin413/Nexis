//! Pictures.

use super::*;

/// The largest total size of the pictures kept between pages.
const MAX_KEPT_PICTURES: usize = 96 << 20;

/// Pictures.
impl Drawer<'_> {
    /// Reads `entries ID data EI`, where entries have short names.
    pub(super) fn inline_image(&self, parser: &mut Parser, content: &[u8]) -> Option<Image> {
        let mut dict = Dict::default();
        loop {
            let key = match parser.token() {
                Token::Keyword(b"ID") => break,
                Token::Keyword(b"EI") | Token::End => return None,
                Token::Name(key) => key,
                _ => continue,
            };
            let key = match key.as_slice() {
                b"BPC" => b"BitsPerComponent".to_vec(),
                b"CS" => b"ColorSpace".to_vec(),
                b"D" => b"Decode".to_vec(),
                b"DP" => b"DecodeParms".to_vec(),
                b"F" => b"Filter".to_vec(),
                b"H" => b"Height".to_vec(),
                b"IM" => b"ImageMask".to_vec(),
                b"W" => b"Width".to_vec(),
                _ => key,
            };
            let value = parser.token();
            if matches!(value, Token::End) {
                return None;
            }
            dict.entries.push((key, parser.object_from(value, 0).ok()?));
        }
        let data = inline_data(parser, content).to_vec();
        Some(Image {
            number: None,
            dict,
            data: ImageData::Inline(data),
            loaded: OnceCell::new(),
        })
    }

    pub(super) fn load_image(
        &mut self,
        image: &Image,
        resources: &PageResources,
        pixels: bool,
    ) -> Option<Loaded> {
        let document = self.document;
        let mut loader = Loader {
            document,
            resources: &resources.lookup,
            max_pixels: document.limits().picture_pixels,
            budget: &mut self.decoded,
        };
        let decode = |limit| match &image.data {
            ImageData::Stream(stream) => document.decode_at(stream, limit, 0),
            ImageData::Inline(data) => {
                let filters = xref::filters(&image.dict, "Filter", "DecodeParms", |object| {
                    document.resolve(object)
                })?;
                filter::decode(data, filters, limit)
            }
        };
        match loader.load(&image.dict, &decode, pixels) {
            Ok(loaded) => Some(loaded),
            Err(Unsupported(what)) => {
                self.unsupported.insert(what);
                None
            }
        }
    }

    /// Paints a picture on the unit square of user space.
    pub(super) fn draw_image(
        &mut self,
        image: &Image,
        resources: &Rc<PageResources>,
    ) -> Result<(), Stop> {
        if self.is_off_now() {
            return Ok(());
        }
        // From the picture, with its first row at the top, to pixels.
        let matrix = multiply([1.0, 0.0, 0.0, -1.0, 0.0, 1.0], self.state.matrix);
        let unit = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 1.0,
            y1: 1.0,
        };
        let corners = rect_path(&unit).map(|seg| seg.map(matrix));
        let area = bounds(&corners);
        let Some(visible) = self.state.clip.rect.intersection(&area) else {
            return Ok(());
        };
        if !corners.iter().all(Seg::is_finite) {
            return Ok(());
        }
        self.canvas.spend(1)?;
        let stencil = self.document.lookup(&image.dict, "ImageMask") == Ok(Object::Bool(true));
        let tint = match (&self.state.fill.paint, stencil) {
            (_, false) => None,
            (Paint::Color(rgb), _) => Some(rgb.map(|v| (v * 255.0 + 0.5) as u8)),
            (Paint::Pattern(_), _) => Some([0; 3]),
            (Paint::Nothing, _) => return Ok(()),
        };
        let mut key = match image.number {
            Some(number) => format!("pdf-{number}"),
            None => self.new_key(),
        };
        if let Some([r, g, b]) = tint {
            key.push_str(&format!("-{r:02x}{g:02x}{b:02x}"));
        }
        if !self.reuse(&key) {
            let picture = match tint {
                None => match self.load_image(image, resources, false) {
                    Some(Loaded::Jpeg(data)) => Picture::Jpeg(data),
                    Some(Loaded::Bitmap(bitmap)) => picture(bitmap),
                    _ => return Ok(()),
                },
                Some(ink) => {
                    let loaded = image
                        .loaded
                        .get_or_init(|| self.load_image(image, resources, true));
                    let Some(Loaded::Stencil(stencil)) = loaded else {
                        return Ok(());
                    };
                    let Some(left) = self.decoded.checked_sub(stencil.pixels.len()) else {
                        self.unsupported.insert("very large picture");
                        return Ok(());
                    };
                    self.decoded = left;
                    picture(stencil.painted(ink))
                }
            };
            self.keep(&key, picture, image.number.is_some());
        }
        let [a, b, c, d, ..] = matrix;
        let small = 1e-3 * (a.abs() + b.abs() + c.abs() + d.abs());
        let upright = a > 0.0 && d > 0.0 && b.abs() + c.abs() < small;
        let inside = contains(&self.state.clip.rect, &area);
        let item = if !upright {
            Item::Picture {
                media: key,
                map: ed_render::Affine(matrix.map(|v| v as f32)),
            }
        } else if inside {
            Item::Image {
                rect: canvas::ed_rect(&area),
                media: key,
            }
        } else {
            Item::ClippedImage {
                clip: canvas::ed_rect(&visible),
                image: canvas::ed_rect(&area),
                media: key,
            }
        };
        if stencil && matches!(self.state.fill.paint, Paint::Pattern(_)) {
            return self.paint_through(&corners, item);
        }
        let shaped = self.state.clip.shape.is_some() || !upright && !inside;
        let clip = shaped.then(|| {
            let clip = &self.state.clip;
            let mut cmds = Vec::new();
            let outline = self.canvas.outline(&corners, false, clip);
            canvas::append(&mut cmds, outline.iter().copied(), true);
            cmds
        });
        if clip.as_ref().is_some_and(Vec::is_empty) {
            return Ok(());
        }
        let alpha = self.state.fill.alpha;
        self.blended(|this| {
            this.canvas.items.push(if clip.is_some() || alpha < 1.0 {
                Item::Layer(Layer {
                    clip,
                    alpha: alpha as f32,
                    blend: Blend::Normal,
                    items: vec![item],
                })
            } else {
                item
            });
            Ok(())
        })
    }

    /// A key for a picture that only this page has.
    pub(super) fn new_key(&mut self) -> String {
        self.made_pictures += 1;
        format!("pdf-page{}-{}", self.page, self.made_pictures)
    }

    /// Leaves out pictures that became part of others.
    pub(super) fn drop_unused_pictures(&mut self) {
        fn note<'a>(items: &'a [Item], used: &mut HashSet<&'a str>) {
            for item in items {
                match item {
                    Item::Image { media, .. }
                    | Item::ClippedImage { media, .. }
                    | Item::Picture { media, .. } => {
                        used.insert(media);
                    }
                    Item::Layer(layer) => note(&layer.items, used),
                    _ => {}
                }
            }
        }
        if !self.pictures.is_empty() {
            let mut used = HashSet::new();
            note(&self.canvas.items, &mut used);
            self.pictures.retain(|key, _| used.contains(key.as_str()));
        }
    }

    /// Whether the page or a page before has made this picture.
    fn reuse(&mut self, key: &str) -> bool {
        if self.pictures.contains_key(key) {
            return true;
        }
        let known = self.renderer.pictures.get(key).cloned();
        let found = known.map(|picture| self.pictures.insert(key.to_owned(), picture));
        found.is_some()
    }

    fn keep(&mut self, key: &str, picture: Picture, between_pages: bool) {
        if between_pages && picture.size() <= MAX_KEPT_PICTURES {
            let renderer = &mut *self.renderer;
            if renderer.picture_bytes + picture.size() > MAX_KEPT_PICTURES {
                renderer.pictures.clear();
                renderer.picture_bytes = 0;
            }
            renderer.picture_bytes += picture.size();
            renderer.pictures.insert(key.to_owned(), picture.clone());
        }
        self.pictures.insert(key.to_owned(), picture);
    }
}

pub(super) fn picture(bitmap: Bitmap) -> Picture {
    Picture::Rgba {
        width: bitmap.width as u32,
        height: bitmap.height as u32,
        pixels: bitmap.pixels.into(),
    }
}
