//! Builds a PDF from render display lists.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use ed_render::{Color, DisplayList, FontId, Item};
use skrifa::raw::TableProvider;
use skrifa::raw::types::NameId;
use skrifa::{Font, GlyphId};

use crate::Error;
use crate::file::PdfFile;
use crate::object::{Object, Stream, format_real_places};
use crate::sfnt::FontProgram;

/// The longest text a ToUnicode `bfchar` entry may hold: 512 bytes of
/// UTF-16BE. Longer text goes into `/ActualText` instead.
const MAX_CMAP_UNITS: usize = 256;

/// Source text for a group of glyphs in a display list.
///
/// `glyphs` is a range into the glyphs of the page's display list, counted in
/// display-list order; only [`Item::Glyphs`] contributes glyphs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSpan {
    pub glyphs: Range<usize>,
    pub text: String,
}

impl TextSpan {
    pub fn new(glyphs: Range<usize>, text: impl Into<String>) -> Self {
        Self {
            glyphs,
            text: text.into(),
        }
    }
}

struct FontEntry {
    program: FontProgram,
    font: Font,
    glyph_count: u32,
    units_per_em: u16,
    postscript_name: String,
    bbox: [i64; 4],
    ascent: i64,
    descent: i64,
    cap_height: i64,
    italic_angle: f64,
    flags: i64,
    resource: String,
    used_glyphs: BTreeSet<u16>,
    to_unicode: BTreeMap<u16, String>,
    /// For text without a span: the character each glyph draws by the font's
    /// own cmap, the lowest one when several share a glyph.
    cmap_text: BTreeMap<u16, char>,
}

impl FontEntry {
    fn parse(id: FontId, data: &[u8], resource: String) -> Result<Self, Error> {
        let font = Font::new(data.to_vec(), 0)
            .ok_or_else(|| Error::InvalidFont("not a supported font file".to_string()))?;
        let program = FontProgram::parse(data)?;
        if font.tables().glyf().is_err() {
            return Err(Error::InvalidFont(
                "font has no TrueType outlines".to_string(),
            ));
        }
        let metrics = font.metrics();
        if metrics.raw_units_per_em == 0 || metrics.units_per_em == 0 || metrics.num_glyphs == 0 {
            return Err(Error::InvalidFont(
                "font is missing required tables".to_string(),
            ));
        }
        let upem = metrics.units_per_em;
        let glyph_count = metrics.num_glyphs;
        let scale = 1000.0 / f64::from(upem);
        let bounds = metrics.bounds;
        let bbox = [
            bounds.x_min.to_f64(),
            bounds.y_min.to_f64(),
            bounds.x_max.to_f64(),
            bounds.y_max.to_f64(),
        ]
        .map(|value| (value * scale).round() as i64);
        let h_line = metrics.h_line().map(|line| {
            (
                (line.ascender.to_f64() * scale).round() as i64,
                (line.descender.to_f64() * scale).round() as i64,
            )
        });
        let (ascent, descent) = h_line.unwrap_or((800, -200));
        let cap_height = metrics
            .cap_height
            .map(|value| (value.to_f64() * scale).round() as i64)
            .unwrap_or(ascent);
        let style = font.style_metrics();
        let italic_angle = style
            .italic_angle
            .map(|angle| angle.to_f64())
            .unwrap_or(0.0);
        // Symbolic: the glyphs are reached by glyph number, not through a
        // Latin encoding, and Devanagari is outside the standard Latin set.
        let mut flags = 4;
        if style.is_fixed_pitch == Some(true) {
            flags |= 1;
        }
        if italic_angle != 0.0 {
            flags |= 64;
        }
        let postscript_name = font
            .names()
            .get(NameId::POSTSCRIPT_NAME)
            .and_then(|name| name.english_or_first())
            .map(|localized| postscript_safe(localized.name().chars()))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("Font{}", id.0));
        let mut cmap_text = BTreeMap::new();
        for (codepoint, glyph) in font.charmap().unicodes() {
            let (Ok(gid), Some(ch)) = (u16::try_from(glyph.to_u32()), char::from_u32(codepoint))
            else {
                continue;
            };
            if ch.is_control() {
                continue;
            }
            cmap_text
                .entry(gid)
                .and_modify(|seen: &mut char| *seen = (*seen).min(ch))
                .or_insert(ch);
        }
        Ok(Self {
            program,
            font,
            glyph_count,
            units_per_em: upem,
            postscript_name,
            bbox,
            ascent,
            descent,
            cap_height,
            italic_angle,
            flags,
            resource,
            used_glyphs: BTreeSet::new(),
            to_unicode: BTreeMap::new(),
            cmap_text,
        })
    }
}

struct Page {
    width: f64,
    height: f64,
    content: Vec<u8>,
    fonts: BTreeSet<FontId>,
    alphas: BTreeSet<u8>,
}

/// PDF exporter collecting registered fonts, pages and a document title.
#[derive(Default)]
pub struct PdfExport {
    fonts: BTreeMap<FontId, FontEntry>,
    pages: Vec<Page>,
    title: Option<String>,
    next_font_number: u32,
    used_alphas: BTreeSet<u8>,
}

impl PdfExport {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a TrueType font for use by pages.
    pub fn add_font(&mut self, id: FontId, data: &[u8]) -> Result<(), Error> {
        if self.fonts.contains_key(&id) {
            return Err(Error::DuplicateFont(id));
        }
        let number = self.next_font_number + 1;
        let entry = FontEntry::parse(id, data, format!("F{number}"))?;
        self.next_font_number = number;
        self.fonts.insert(id, entry);
        Ok(())
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = Some(title.into());
    }

    /// Adds one page from a display list. `scale` converts display-list
    /// logical pixels to PDF points. Y grows downwards in the display list
    /// and upwards in PDF.
    pub fn add_page(
        &mut self,
        width_pt: f32,
        height_pt: f32,
        scale: f32,
        display_list: &DisplayList,
        text_spans: &[TextSpan],
    ) -> Result<(), Error> {
        let width = finite(width_pt, "page width")?;
        let height = finite(height_pt, "page height")?;
        if width <= 0.0 || height <= 0.0 {
            return Err(Error::InvalidPageSize);
        }
        let scale = finite(scale, "scale")?;
        if scale <= 0.0 {
            return Err(Error::InvalidScale);
        }

        let glyph_total: usize = display_list
            .items
            .iter()
            .map(|item| match item {
                Item::Glyphs { glyphs, .. } => glyphs.len(),
                _ => 0,
            })
            .sum();
        for span in text_spans {
            if span.glyphs.start > span.glyphs.end || span.glyphs.end > glyph_total {
                return Err(Error::InvalidTextSpan(
                    "glyph range is outside the display list",
                ));
            }
        }
        let mut active: Vec<&TextSpan> = text_spans
            .iter()
            .filter(|span| !span.glyphs.is_empty())
            .collect();
        active.sort_by_key(|span| (span.glyphs.start, span.glyphs.end));
        let mut previous_end = 0usize;
        for span in &active {
            if span.glyphs.start < previous_end {
                return Err(Error::InvalidTextSpan("text spans overlap"));
            }
            previous_end = span.glyphs.end;
        }

        let mut multi_starts: BTreeMap<usize, &TextSpan> = BTreeMap::new();
        let mut multi_ends: BTreeMap<usize, &TextSpan> = BTreeMap::new();
        let mut single_text: BTreeMap<usize, &str> = BTreeMap::new();
        // Glyphs the caller said carry no text at all.
        let mut silent: BTreeSet<usize> = BTreeSet::new();
        for span in &active {
            if span.text.is_empty() {
                silent.extend(span.glyphs.clone());
                continue;
            }
            if span.glyphs.len() == 1 {
                single_text.insert(span.glyphs.start, span.text.as_str());
            } else {
                multi_starts.insert(span.glyphs.start, *span);
                multi_ends.insert(span.glyphs.end, *span);
            }
        }

        let mut content = Vec::new();
        let mut used_fonts = BTreeSet::new();
        let mut used_alphas = BTreeSet::new();
        let mut local_glyphs: BTreeMap<FontId, BTreeSet<u16>> = BTreeMap::new();
        let mut local_unicode: BTreeMap<FontId, BTreeMap<u16, String>> = BTreeMap::new();

        let mut flat = 0usize;
        for item in &display_list.items {
            match item {
                // Pictures, outlines and turned items are not exported yet;
                // the Word page makes none of the last two.
                Item::Image { .. }
                | Item::ClippedImage { .. }
                | Item::Path { .. }
                | Item::Rotated { .. } => {}
                Item::Rect { rect, color } => {
                    let x = finite(rect.x, "rectangle x")?;
                    let y = finite(rect.y, "rectangle y")?;
                    let w = finite(rect.w, "rectangle width")?;
                    let h = finite(rect.h, "rectangle height")?;
                    if w < 0.0 || h < 0.0 {
                        return Err(Error::InvalidGeometry("rectangle size is negative"));
                    }
                    content.extend_from_slice(b"q\n");
                    write_color(&mut content, *color, "rg", &mut used_alphas)?;
                    content.extend_from_slice(
                        format!(
                            "{} {} {} {} re\nf\nQ\n",
                            num(x * scale)?,
                            num(height - (y + h) * scale)?,
                            num(w * scale)?,
                            num(h * scale)?
                        )
                        .as_bytes(),
                    );
                }
                Item::Line {
                    from,
                    to,
                    width,
                    color,
                } => {
                    let x1 = finite(from.x, "line start x")?;
                    let y1 = finite(from.y, "line start y")?;
                    let x2 = finite(to.x, "line end x")?;
                    let y2 = finite(to.y, "line end y")?;
                    let line_width = finite(*width, "line width")?;
                    if line_width < 0.0 {
                        return Err(Error::InvalidGeometry("line width is negative"));
                    }
                    content.extend_from_slice(b"q\n");
                    write_color(&mut content, *color, "RG", &mut used_alphas)?;
                    content.extend_from_slice(
                        format!(
                            "{} w\n{} {} m\n{} {} l\nS\nQ\n",
                            num(line_width * scale)?,
                            num(x1 * scale)?,
                            num(height - y1 * scale)?,
                            num(x2 * scale)?,
                            num(height - y2 * scale)?
                        )
                        .as_bytes(),
                    );
                }
                Item::Glyphs {
                    origin,
                    size,
                    color,
                    glyphs,
                } => {
                    let origin_x = finite(origin.x, "glyph origin x")?;
                    let origin_y = finite(origin.y, "glyph origin y")?;
                    let font_size = finite(*size, "glyph size")?;
                    if font_size <= 0.0 {
                        return Err(Error::InvalidGeometry("glyph size must be positive"));
                    }
                    let style = TextStyle {
                        color: *color,
                        size_pt: font_size * scale,
                    };
                    let mut run_font: Option<FontId> = None;
                    let mut run: Vec<RunGlyph> = Vec::new();

                    for glyph in glyphs {
                        if let Some(span) = multi_starts.get(&flat) {
                            flush_run(
                                &mut content,
                                &self.fonts,
                                &mut run_font,
                                &mut run,
                                style,
                                &mut used_alphas,
                            )?;
                            content.extend_from_slice(b"/Span << /ActualText ");
                            content.extend_from_slice(actual_text_hex(&span.text).as_bytes());
                            content.extend_from_slice(b" >> BDC\n");
                        }

                        let glyph_x = finite(glyph.x, "glyph x")?;
                        let glyph_y = finite(glyph.y, "glyph y")?;
                        let Some(entry) = self.fonts.get(&glyph.font) else {
                            return Err(Error::UnknownFont(glyph.font));
                        };
                        if glyph.id > 0xFFFF || glyph.id >= entry.glyph_count {
                            return Err(Error::GlyphOutOfRange {
                                gid: glyph.id,
                                count: entry.glyph_count.min(0x1_0000),
                            });
                        }
                        let gid = glyph.id as u16;
                        used_fonts.insert(glyph.font);
                        local_glyphs.entry(glyph.font).or_default().insert(gid);

                        // ToUnicode holds one text per glyph for the whole
                        // file. The first text a glyph is seen with goes
                        // there; a different or overlong one later is kept
                        // with /ActualText around that glyph alone.
                        let page_map = local_unicode.entry(glyph.font).or_default();
                        let mapped = page_map
                            .get(&gid)
                            .or_else(|| entry.to_unicode.get(&gid))
                            .cloned();
                        let mut own_text = None;
                        if let Some(&text) = single_text.get(&flat) {
                            let fits = text.encode_utf16().count() <= MAX_CMAP_UNITS;
                            match mapped {
                                None if fits => {
                                    page_map.insert(gid, text.to_string());
                                }
                                Some(known) if known == text => {}
                                _ => own_text = Some(text),
                            }
                        } else if mapped.is_none()
                            && !silent.contains(&flat)
                            && let Some(&ch) = entry.cmap_text.get(&gid)
                        {
                            page_map.insert(gid, ch.to_string());
                        }

                        if let Some(text) = own_text {
                            flush_run(
                                &mut content,
                                &self.fonts,
                                &mut run_font,
                                &mut run,
                                style,
                                &mut used_alphas,
                            )?;
                            content.extend_from_slice(b"/Span << /ActualText ");
                            content.extend_from_slice(actual_text_hex(text).as_bytes());
                            content.extend_from_slice(b" >> BDC\n");
                        }

                        if run_font != Some(glyph.font) {
                            flush_run(
                                &mut content,
                                &self.fonts,
                                &mut run_font,
                                &mut run,
                                style,
                                &mut used_alphas,
                            )?;
                            run_font = Some(glyph.font);
                        }
                        run.push(RunGlyph {
                            gid,
                            x: (origin_x + glyph_x) * scale,
                            y: height - (origin_y + glyph_y) * scale,
                        });
                        if own_text.is_some() {
                            flush_run(
                                &mut content,
                                &self.fonts,
                                &mut run_font,
                                &mut run,
                                style,
                                &mut used_alphas,
                            )?;
                            content.extend_from_slice(b"EMC\n");
                        }
                        flat += 1;
                        if multi_ends.contains_key(&flat) {
                            flush_run(
                                &mut content,
                                &self.fonts,
                                &mut run_font,
                                &mut run,
                                style,
                                &mut used_alphas,
                            )?;
                            content.extend_from_slice(b"EMC\n");
                        }
                    }
                    flush_run(
                        &mut content,
                        &self.fonts,
                        &mut run_font,
                        &mut run,
                        style,
                        &mut used_alphas,
                    )?;
                }
            }
        }

        for (font_id, glyphs) in local_glyphs {
            if let Some(entry) = self.fonts.get_mut(&font_id) {
                entry.used_glyphs.extend(glyphs);
            }
        }
        for (font_id, mappings) in local_unicode {
            if let Some(entry) = self.fonts.get_mut(&font_id) {
                for (gid, text) in mappings {
                    entry.to_unicode.entry(gid).or_insert(text);
                }
            }
        }
        self.used_alphas.extend(used_alphas.iter().copied());
        self.pages.push(Page {
            width,
            height,
            content,
            fonts: used_fonts,
            alphas: used_alphas,
        });
        Ok(())
    }

    /// Serializes the PDF file.
    pub fn finish(&self) -> Result<Vec<u8>, Error> {
        let mut file = PdfFile::new();

        let mut font_refs: BTreeMap<FontId, u32> = BTreeMap::new();
        for (id, entry) in &self.fonts {
            if entry.used_glyphs.is_empty() {
                continue;
            }
            let refs = embed_font(&mut file, entry)?;
            font_refs.insert(*id, refs.type0);
        }

        let mut gs_refs: BTreeMap<u8, u32> = BTreeMap::new();
        for &alpha in &self.used_alphas {
            let value = f64::from(alpha) / 255.0;
            let dict = Object::Dict(vec![
                ("Type".to_string(), Object::Name("ExtGState".to_string())),
                ("ca".to_string(), Object::Real(value)),
                ("CA".to_string(), Object::Real(value)),
            ]);
            gs_refs.insert(alpha, file.add_object(dict));
        }

        let pages_ref = file.add_object(Object::Null);
        let mut page_refs = Vec::new();
        for page in &self.pages {
            let content_ref = file.add_object(Object::Stream(Stream::new(page.content.clone())));
            let mut resources = Vec::new();
            if !page.fonts.is_empty() {
                let mut font_dict = Vec::new();
                for font_id in &page.fonts {
                    let Some(entry) = self.fonts.get(font_id) else {
                        return Err(Error::UnknownFont(*font_id));
                    };
                    let Some(&font_ref) = font_refs.get(font_id) else {
                        return Err(Error::UnknownFont(*font_id));
                    };
                    font_dict.push((entry.resource.clone(), Object::Reference(font_ref)));
                }
                resources.push(("Font".to_string(), Object::Dict(font_dict)));
            }
            if !page.alphas.is_empty() {
                let mut gs_dict = Vec::new();
                for &alpha in &page.alphas {
                    if alpha == 255 {
                        continue;
                    }
                    let Some(&gs_ref) = gs_refs.get(&alpha) else {
                        return Err(Error::InvalidGeometry("missing graphics state"));
                    };
                    gs_dict.push((format!("GS{alpha}"), Object::Reference(gs_ref)));
                }
                resources.push(("ExtGState".to_string(), Object::Dict(gs_dict)));
            }
            let page_dict = Object::Dict(vec![
                ("Type".to_string(), Object::Name("Page".to_string())),
                ("Parent".to_string(), Object::Reference(pages_ref)),
                (
                    "MediaBox".to_string(),
                    Object::Array(vec![
                        Object::Int(0),
                        Object::Int(0),
                        Object::Real(tidy(page.width)),
                        Object::Real(tidy(page.height)),
                    ]),
                ),
                ("Resources".to_string(), Object::Dict(resources)),
                ("Contents".to_string(), Object::Reference(content_ref)),
            ]);
            page_refs.push(file.add_object(page_dict));
        }

        let pages_dict = Object::Dict(vec![
            ("Type".to_string(), Object::Name("Pages".to_string())),
            (
                "Kids".to_string(),
                Object::Array(page_refs.iter().map(|&r| Object::Reference(r)).collect()),
            ),
            ("Count".to_string(), Object::Int(page_refs.len() as i64)),
        ]);
        file.set_object(pages_ref, pages_dict)?;

        let catalog_ref = file.add_object(Object::Dict(vec![
            ("Type".to_string(), Object::Name("Catalog".to_string())),
            ("Pages".to_string(), Object::Reference(pages_ref)),
        ]));

        let mut info = vec![("Producer".to_string(), Object::String(b"Nexis".to_vec()))];
        if let Some(title) = &self.title {
            info.push(("Title".to_string(), text_string(title)));
        }
        let info_ref = file.add_object(Object::Dict(info));
        file.set_info(info_ref);

        file.write(catalog_ref)
    }
}

struct RunGlyph {
    gid: u16,
    x: f64,
    y: f64,
}

#[derive(Clone, Copy)]
struct TextStyle {
    color: Color,
    size_pt: f64,
}

fn flush_run(
    content: &mut Vec<u8>,
    fonts: &BTreeMap<FontId, FontEntry>,
    run_font: &mut Option<FontId>,
    run: &mut Vec<RunGlyph>,
    style: TextStyle,
    alphas: &mut BTreeSet<u8>,
) -> Result<(), Error> {
    let Some(font_id) = run_font.take() else {
        return Ok(());
    };
    if run.is_empty() {
        return Ok(());
    }
    let Some(entry) = fonts.get(&font_id) else {
        return Err(Error::UnknownFont(font_id));
    };
    content.extend_from_slice(b"q\n");
    write_color(content, style.color, "rg", alphas)?;
    content.extend_from_slice(b"BT\n");
    content
        .extend_from_slice(format!("/{} {} Tf\n", entry.resource, num(style.size_pt)?).as_bytes());
    for glyph in run.drain(..) {
        content.extend_from_slice(
            format!(
                "1 0 0 1 {} {} Tm\n<{:04X}> Tj\n",
                num(glyph.x)?,
                num(glyph.y)?,
                glyph.gid
            )
            .as_bytes(),
        );
    }
    content.extend_from_slice(b"ET\nQ\n");
    Ok(())
}

fn write_color(
    content: &mut Vec<u8>,
    color: Color,
    operator: &str,
    alphas: &mut BTreeSet<u8>,
) -> Result<(), Error> {
    let value = color.0;
    let r = f64::from(((value >> 24) & 0xFF) as u8) / 255.0;
    let g = f64::from(((value >> 16) & 0xFF) as u8) / 255.0;
    let b = f64::from(((value >> 8) & 0xFF) as u8) / 255.0;
    let a = (value & 0xFF) as u8;
    content
        .extend_from_slice(format!("{} {} {} {operator}\n", num(r)?, num(g)?, num(b)?).as_bytes());
    if a != 255 {
        alphas.insert(a);
        content.extend_from_slice(format!("/GS{a} gs\n").as_bytes());
    }
    Ok(())
}

fn finite(value: f32, what: &'static str) -> Result<f64, Error> {
    if value.is_finite() {
        Ok(f64::from(value))
    } else {
        Err(Error::NonFiniteCoordinate(what))
    }
}

fn num(value: f64) -> Result<String, Error> {
    format_real_places(value, 4)
}

fn tidy(value: f64) -> f64 {
    let rounded = (value * 10_000.0).round() / 10_000.0;
    if rounded > 0.0 { rounded } else { value }
}

fn actual_text_hex(text: &str) -> String {
    let mut out = String::from("<FEFF");
    for unit in text.encode_utf16() {
        out.push_str(&format!("{unit:04X}"));
    }
    out.push('>');
    out
}

fn text_string(text: &str) -> Object {
    if text.chars().all(|c| (' '..='~').contains(&c)) {
        Object::String(text.as_bytes().to_vec())
    } else {
        let mut bytes = vec![0xFE, 0xFF];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        Object::HexString(bytes)
    }
}

struct EmbeddedFontRefs {
    type0: u32,
}

/// Embeds the font program, a subset when the licence allows it, and builds
/// the Type0/CIDFontType2 objects.
fn embed_font(file: &mut PdfFile, entry: &FontEntry) -> Result<EmbeddedFontRefs, Error> {
    let program = entry.program.build(&entry.used_glyphs);
    // PDF 32000-1 9.6.4: a subset font's name starts with a six-letter tag.
    let base_font = if entry.program.may_subset() {
        format!(
            "{}+{}",
            subset_tag(&entry.postscript_name, &entry.used_glyphs),
            entry.postscript_name
        )
    } else {
        entry.postscript_name.clone()
    };
    let font_file = Object::Stream(Stream::with_dict(
        vec![("Length1".to_string(), Object::Int(program.len() as i64))],
        program,
    ));
    let font_file_ref = file.add_object(font_file);

    let descriptor = Object::Dict(vec![
        (
            "Type".to_string(),
            Object::Name("FontDescriptor".to_string()),
        ),
        ("FontName".to_string(), Object::Name(base_font.clone())),
        ("Flags".to_string(), Object::Int(entry.flags)),
        (
            "FontBBox".to_string(),
            Object::Array(entry.bbox.iter().map(|&v| Object::Int(v)).collect()),
        ),
        ("ItalicAngle".to_string(), Object::Real(entry.italic_angle)),
        ("Ascent".to_string(), Object::Int(entry.ascent)),
        ("Descent".to_string(), Object::Int(entry.descent)),
        ("CapHeight".to_string(), Object::Int(entry.cap_height)),
        ("StemV".to_string(), Object::Int(80)),
        ("FontFile2".to_string(), Object::Reference(font_file_ref)),
    ]);
    let descriptor_ref = file.add_object(descriptor);

    let mut widths = Vec::new();
    let mut iter = entry.used_glyphs.iter().copied().peekable();
    while let Some(start) = iter.next() {
        let mut group = vec![Object::Int(glyph_width(
            &entry.font,
            entry.units_per_em,
            start,
        ))];
        let mut next_expected = u32::from(start) + 1;
        while let Some(&gid) = iter.peek() {
            if u32::from(gid) != next_expected {
                break;
            }
            iter.next();
            group.push(Object::Int(glyph_width(
                &entry.font,
                entry.units_per_em,
                gid,
            )));
            next_expected += 1;
        }
        widths.push(Object::Int(i64::from(start)));
        widths.push(Object::Array(group));
    }

    let cid_font = Object::Dict(vec![
        ("Type".to_string(), Object::Name("Font".to_string())),
        (
            "Subtype".to_string(),
            Object::Name("CIDFontType2".to_string()),
        ),
        ("BaseFont".to_string(), Object::Name(base_font.clone())),
        (
            "CIDSystemInfo".to_string(),
            Object::Dict(vec![
                ("Registry".to_string(), Object::String(b"Adobe".to_vec())),
                ("Ordering".to_string(), Object::String(b"Identity".to_vec())),
                ("Supplement".to_string(), Object::Int(0)),
            ]),
        ),
        (
            "FontDescriptor".to_string(),
            Object::Reference(descriptor_ref),
        ),
        ("DW".to_string(), Object::Int(1000)),
        ("W".to_string(), Object::Array(widths)),
        (
            "CIDToGIDMap".to_string(),
            Object::Name("Identity".to_string()),
        ),
    ]);
    let cid_ref = file.add_object(cid_font);

    let to_unicode = Object::Stream(Stream::new(
        build_to_unicode(&entry.to_unicode).into_bytes(),
    ));
    let to_unicode_ref = file.add_object(to_unicode);

    let type0 = Object::Dict(vec![
        ("Type".to_string(), Object::Name("Font".to_string())),
        ("Subtype".to_string(), Object::Name("Type0".to_string())),
        ("BaseFont".to_string(), Object::Name(base_font)),
        (
            "Encoding".to_string(),
            Object::Name("Identity-H".to_string()),
        ),
        (
            "DescendantFonts".to_string(),
            Object::Array(vec![Object::Reference(cid_ref)]),
        ),
        ("ToUnicode".to_string(), Object::Reference(to_unicode_ref)),
    ]);
    let type0_ref = file.add_object(type0);
    Ok(EmbeddedFontRefs { type0: type0_ref })
}

/// Six capital letters that differ between subsets of different glyphs.
fn subset_tag(name: &str, glyphs: &BTreeSet<u16>) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let bytes = name
        .bytes()
        .chain(glyphs.iter().flat_map(|gid| gid.to_be_bytes()));
    for byte in bytes {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    (0..6)
        .map(|_| {
            let letter = b'A' + (hash % 26) as u8;
            hash /= 26;
            char::from(letter)
        })
        .collect()
}

/// A PostScript font name may hold only printable ASCII without PDF
/// delimiters, and a PDF name cannot hold a NUL byte at all.
fn postscript_safe(chars: impl Iterator<Item = char>) -> String {
    chars
        .filter(|c| c.is_ascii_graphic() && !"()<>[]{}/%".contains(*c))
        .take(63)
        .collect()
}

fn glyph_width(font: &Font, units_per_em: u16, gid: u16) -> i64 {
    let advance = font
        .glyph_metrics()
        .h_advance_exact(GlyphId::new(u32::from(gid)))
        .to_f64();
    (advance * 1000.0 / f64::from(units_per_em))
        .round()
        .max(0.0) as i64
}

fn build_to_unicode(map: &BTreeMap<u16, String>) -> String {
    let mut out = String::new();
    out.push_str("/CIDInit /ProcSet findresource begin\n");
    out.push_str("12 dict begin\nbegincmap\n");
    out.push_str("/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n");
    out.push_str("/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n");
    out.push_str("1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
    let entries: Vec<(&u16, &String)> = map.iter().collect();
    for chunk in entries.chunks(100) {
        out.push_str(&format!("{} beginbfchar\n", chunk.len()));
        for (gid, text) in chunk {
            let mut dst = String::new();
            for unit in text.encode_utf16() {
                dst.push_str(&format!("{unit:04X}"));
            }
            out.push_str(&format!("<{gid:04X}> <{dst}>\n"));
        }
        out.push_str("endbfchar\n");
    }
    out.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn postscript_names_lose_characters_a_name_cannot_hold() {
        assert_eq!(
            postscript_safe("Noto Sans\0(Dev)/a%b".chars()),
            "NotoSansDevab"
        );
        assert_eq!(postscript_safe("नमस्ते".chars()), "");
        assert_eq!(postscript_safe("A".repeat(100).chars()).len(), 63);
    }

    #[test]
    fn subset_tags_are_six_capitals_and_follow_the_glyphs() {
        let one: BTreeSet<u16> = [1, 2, 3].into();
        let other: BTreeSet<u16> = [1, 2, 4].into();
        let tag = subset_tag("Font", &one);
        assert_eq!(tag.len(), 6);
        assert!(tag.chars().all(|c| c.is_ascii_uppercase()));
        assert_eq!(tag, subset_tag("Font", &one));
        assert_ne!(tag, subset_tag("Font", &other));
    }
}
