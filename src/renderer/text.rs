//! Text through DirectWrite: shaping, font fallback and glyph coverage come from the system, the
//! coverage lands in a small GPU atlas. `typeface` decides which fonts are used.

use crate::config::settings::Typeface;
use crate::renderer::gpu::Gpu;
use crate::renderer::typeface::Typefaces;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::rc::Rc;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{BOOL, IUnknown, Interface, Ref, Result, implement};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Text,
    /// Headings and large numbers.
    Display,
    /// Friendly small pieces: badges, percentages, clock faces.
    Rounded,
    /// Segoe Fluent Icons, the Windows 11 system symbol font.
    Symbols,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub family: Family,
    pub size: f32,
    pub weight: i32,
    /// Figures of equal width, for numbers that change in place.
    pub tabular: bool,
}

/// Every size of the interface. Few steps, far enough apart to mean something: fine print, caption,
/// label, body, headline, title, search field and the large figures of clocks and widgets.
const SCALE: [f32; 10] = [8.5, 10.5, 11.5, 12.0, 13.0, 15.0, 19.0, 21.0, 34.0, 38.0];

const fn on_scale(size: f32) -> bool {
    let mut i = 0;
    while i < SCALE.len() {
        if SCALE[i] == size {
            return true;
        }
        i += 1;
    }
    false
}

/// Distance between two lines, close to what Apple sets for its text styles: generous for small text,
/// tight for headings.
fn leading(size: f32) -> f32 {
    (size * if size >= 19.0 { 1.2 } else { 1.31 }).round()
}

impl Style {
    pub const fn text(size: f32, weight: i32) -> Self {
        debug_assert!(on_scale(size), "this size is not part of the type scale");
        Self { family: if size >= 19.0 { Family::Display } else { Family::Text }, size, weight, tabular: false }
    }
    pub const fn rounded(size: f32, weight: i32) -> Self {
        Self { family: Family::Rounded, size, weight, tabular: false }
    }
    pub const fn symbol(size: f32) -> Self {
        Self { family: Family::Symbols, size, weight: 400, tabular: false }
    }
    pub const fn tabular(mut self) -> Self {
        self.tabular = true;
        self
    }
}

#[derive(Clone, Copy)]
pub struct Glyph {
    face: u32,
    index: u16,
    size_bits: u32,
    soft: bool,
    /// Physical pixels relative to the layout origin. `y` is the baseline.
    pub x: f32,
    pub y: f32,
}

pub struct TextLayout {
    pub glyphs: Vec<Glyph>,
    /// Logical size of the block.
    pub width: f32,
    pub height: f32,
    /// First baseline in physical pixels.
    pub baseline: f32,
    /// Height of the optical centre of the first line: half-way up the capitals. Logical pixels.
    pub middle: f32,
}

#[derive(Clone, Copy)]
pub struct Slot {
    pub left: f32,
    pub top: f32,
    pub w: f32,
    pub h: f32,
    pub uv: [f32; 4],
}

#[derive(PartialEq, Eq, Hash)]
struct LayoutKey {
    text: String,
    family: Family,
    size: u32,
    weight: i32,
    tabular: bool,
    width: u32,
    lines: u32,
    centred: bool,
}

const ATLAS: u32 = 1024;

pub struct TextEngine {
    factory: IDWriteFactory6,
    fonts: Typefaces,
    wish: Typeface,
    figures: IDWriteTypography,
    formats: HashMap<(Family, u32, i32), IDWriteTextFormat>,
    layouts: HashMap<LayoutKey, (Rc<TextLayout>, u32)>,
    faces: Vec<IDWriteFontFace>,
    glyphs: HashMap<(u32, u16, u32, u8, bool), Option<Slot>>,
    texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    queue: wgpu::Queue,
    pen: (u32, u32, u32),
    frame: u32,
    overflowed: bool,
    pub scale: f32,
}

/// One glyph as DirectWrite reports it: face, em size, index, x, baseline y.
type RawGlyph = (IDWriteFontFace, f32, u16, f32, f32);

#[implement(IDWriteTextRenderer)]
struct Collector {
    out: RefCell<Vec<RawGlyph>>,
}

impl IDWritePixelSnapping_Impl for Collector_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> {
        Ok(true.into())
    }
    fn GetCurrentTransform(&self, _: *const c_void, m: *mut DWRITE_MATRIX) -> Result<()> {
        unsafe { *m = DWRITE_MATRIX { m11: 1.0, m22: 1.0, ..Default::default() } };
        Ok(())
    }
    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for Collector_Impl {
    fn DrawGlyphRun(
        &self,
        _: *const c_void,
        x: f32,
        y: f32,
        _: DWRITE_MEASURING_MODE,
        run: *const DWRITE_GLYPH_RUN,
        _: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        unsafe {
            let run = &*run;
            let Some(face) = run.fontFace.as_ref() else { return Ok(()) };
            let n = run.glyphCount as usize;
            // SAFETY: DirectWrite promises `glyphCount` entries in both arrays for the time of this call.
            let ids = std::slice::from_raw_parts(run.glyphIndices, n);
            let adv = std::slice::from_raw_parts(run.glyphAdvances, n);
            let mut out = self.out.borrow_mut();
            let rtl = run.bidiLevel & 1 == 1;
            let mut pen = x;
            for i in 0..n {
                let off = if run.glyphOffsets.is_null() { Default::default() } else { *run.glyphOffsets.add(i) };
                // Right-to-left runs grow to the left of the origin.
                if rtl {
                    pen -= adv[i];
                }
                out.push((face.clone(), run.fontEmSize, ids[i], pen + off.advanceOffset, y - off.ascenderOffset));
                if !rtl {
                    pen += adv[i];
                }
            }
        }
        Ok(())
    }
    fn DrawUnderline(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: *const DWRITE_UNDERLINE,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Ok(())
    }
    fn DrawStrikethrough(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: *const DWRITE_STRIKETHROUGH,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Ok(())
    }
    fn DrawInlineObject(
        &self,
        _: *const c_void,
        x: f32,
        y: f32,
        object: Ref<IDWriteInlineObject>,
        sideways: BOOL,
        rtl: BOOL,
        effect: Ref<IUnknown>,
    ) -> Result<()> {
        // The ellipsis of a cut line. It draws itself as glyphs through this same renderer.
        let me: IDWriteTextRenderer = windows::core::IUnknownImpl::to_interface(self);
        match object.as_ref() {
            Some(o) => unsafe { o.Draw(None, &me, x, y, sideways.as_bool(), rtl.as_bool(), effect.as_ref()) },
            None => Ok(()),
        }
    }
}

impl TextEngine {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        let factory: IDWriteFactory6 = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)? };
        let fonts = Typefaces::new(&factory, Typeface::Auto);
        let figures = unsafe {
            let t = factory.CreateTypography()?;
            t.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 })?;
            t
        };
        let texture = gpu.texture(
            ATLAS,
            ATLAS,
            1,
            wgpu::TextureFormat::R8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        let view = texture.create_view(&Default::default());
        Ok(Self {
            factory,
            fonts,
            wish: Typeface::Auto,
            figures,
            formats: HashMap::new(),
            layouts: HashMap::new(),
            faces: Vec::new(),
            glyphs: HashMap::new(),
            texture,
            view,
            queue: gpu.queue.clone(),
            pen: (1, 1, 0),
            frame: 0,
            overflowed: false,
            scale: 1.0,
        })
    }

    /// Switches to another typeface. Returns true when everything has to be drawn again.
    pub fn set_typeface(&mut self, wish: Typeface) -> bool {
        if self.wish == wish {
            return false;
        }
        self.wish = wish;
        self.fonts = Typefaces::new(&self.factory, wish);
        self.formats.clear();
        self.layouts.clear();
        self.faces.clear();
        self.glyphs.clear();
        self.pen = (1, 1, 0);
        true
    }

    /// Name of the typeface in use.
    pub fn typeface(&self) -> &'static str {
        self.fonts.describe()
    }

    /// Call once per rendered frame. Drops layouts that have not been used for a while. Returns true
    /// when the atlas was restarted and every surface has to be drawn again.
    pub fn end_frame(&mut self) -> bool {
        self.frame = self.frame.wrapping_add(1);
        if self.layouts.len() > 400 {
            let now = self.frame;
            self.layouts.retain(|_, (_, used)| now.wrapping_sub(*used) < 120);
        }
        if std::mem::take(&mut self.overflowed) {
            self.glyphs.clear();
            self.pen = (1, 1, 0);
            return true;
        }
        false
    }

    fn format(&mut self, style: Style, px: f32) -> Result<IDWriteTextFormat> {
        let key = (style.family, px.to_bits(), style.weight);
        if let Some(f) = self.formats.get(&key) {
            return Ok(f.clone());
        }
        let f = self.fonts.format(&self.factory, style.family, self.fonts.weight(style.weight), style.size, px)?;
        unsafe {
            let sign = self.factory.CreateEllipsisTrimmingSign(&f)?;
            f.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                },
                &sign,
            )?;
        }
        self.formats.insert(key, f.clone());
        Ok(f)
    }

    /// Single line, cut with an ellipsis at `max_width` logical pixels.
    pub fn line(&mut self, text: &str, style: Style, max_width: f32) -> Rc<TextLayout> {
        self.layout(text, style, max_width, 1, false)
    }

    pub fn layout(&mut self, text: &str, style: Style, max_width: f32, lines: u32, centred: bool) -> Rc<TextLayout> {
        let px = style.size * self.scale;
        let key = LayoutKey {
            text: text.to_owned(),
            family: style.family,
            size: px.to_bits(),
            weight: style.weight,
            tabular: style.tabular,
            width: max_width.to_bits(),
            lines,
            centred,
        };
        let frame = self.frame;
        if let Some((l, used)) = self.layouts.get_mut(&key) {
            *used = frame;
            return l.clone();
        }
        let l = Rc::new(self.build(text, style, px, max_width, lines, centred).unwrap_or_else(|_| TextLayout {
            glyphs: Vec::new(),
            width: 0.0,
            height: style.size * 1.33,
            baseline: 0.0,
            middle: style.size * 0.66,
        }));
        self.layouts.insert(key, (l.clone(), frame));
        l
    }

    fn build(
        &mut self,
        text: &str,
        style: Style,
        px: f32,
        max_width: f32,
        lines: u32,
        centred: bool,
    ) -> Result<TextLayout> {
        let format = self.format(style, px)?;
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let max = (max_width * self.scale).clamp(1.0, 1.0e5);
            let l = self.factory.CreateTextLayout(&wide, &format, max, 1.0e5)?;
            let all = DWRITE_TEXT_RANGE { startPosition: 0, length: wide.len() as u32 };
            let tracking = self.fonts.tracking(style.family, style.size) * self.scale;
            if tracking != 0.0 {
                l.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(0.0, tracking, 0.0, all)?;
            }
            if style.tabular {
                l.SetTypography(&self.figures, all)?;
            }
            if lines == 1 {
                l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            } else {
                // The same distance for every script, also where another font has to help out.
                let line = leading(style.size) * self.scale;
                l.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, (line - px) * 0.5 + px * 0.86)?;
                // Trimming only applies to the last visible line, so the height has to be limited.
                let mut m = [DWRITE_LINE_METRICS::default(); 32];
                let mut n = 0;
                if l.GetLineMetrics(Some(&mut m), &mut n).is_ok() && n > lines {
                    l.SetMaxHeight(m[0].height * lines as f32 + 1.0)?;
                }
            }
            if centred {
                l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            }
            let collector = windows::core::ComObject::new(Collector { out: RefCell::new(Vec::new()) });
            let renderer: IDWriteTextRenderer = collector.to_interface();
            l.Draw(None, &renderer, 0.0, 0.0)?;
            let mut tm = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut tm)?;
            let raw = collector.out.take();
            let soft = self.fonts.softens(style.family);
            let baseline = raw.first().map_or(px, |g| g.4);
            let cap = raw.first().map_or(0.0, |g| {
                let mut m = DWRITE_FONT_METRICS::default();
                g.0.GetMetrics(&mut m);
                m.capHeight as f32 / m.designUnitsPerEm.max(1) as f32 * g.1
            });
            let limit = if lines == 1 { f32::MAX } else { tm.layoutHeight };
            let glyphs = raw
                .into_iter()
                .filter(|g| g.4 < limit)
                .map(|(face, size, index, x, y)| Glyph {
                    face: self.face_id(face),
                    index,
                    size_bits: size.to_bits(),
                    soft,
                    x,
                    y,
                })
                .collect();
            let s = self.scale;
            let height = tm.height.min(limit) / s;
            Ok(TextLayout {
                glyphs,
                width: tm.widthIncludingTrailingWhitespace / s,
                height,
                baseline,
                middle: if style.family == Family::Symbols || cap <= 0.0 {
                    height * 0.5
                } else {
                    (baseline - cap * 0.5) / s
                },
            })
        }
    }

    fn face_id(&mut self, face: IDWriteFontFace) -> u32 {
        if let Some(i) = self.faces.iter().position(|f| f.as_raw() == face.as_raw()) {
            return i as u32;
        }
        // Instances of a variable font can come back as another object for the same design.
        if let Ok(new) = face.cast::<IDWriteFontFace5>()
            && let Some(i) = self.faces.iter().position(|f| unsafe { new.Equals(f).as_bool() })
        {
            return i as u32;
        }
        self.faces.push(face);
        self.faces.len() as u32 - 1
    }

    /// Atlas slot of a glyph at a quarter-pixel horizontal phase.
    pub fn glyph(&mut self, g: &Glyph, phase: f32) -> Option<Slot> {
        let sub = ((phase * 4.0) as u8).min(3);
        let key = (g.face, g.index, g.size_bits, sub, g.soft);
        if let Some(s) = self.glyphs.get(&key) {
            return *s;
        }
        let slot = self.rasterise(g, sub as f32 * 0.25).unwrap_or(None);
        if !self.overflowed {
            self.glyphs.insert(key, slot);
        }
        slot
    }

    fn rasterise(&mut self, g: &Glyph, phase: f32) -> Result<Option<Slot>> {
        unsafe {
            let advance = 0.0f32;
            let offset = DWRITE_GLYPH_OFFSET::default();
            // Round letters are drawn larger, softened, and averaged down again.
            let fine = if g.soft { SOFT } else { 1 };
            let run = DWRITE_GLYPH_RUN {
                fontFace: std::mem::ManuallyDrop::new(Some(self.faces[g.face as usize].clone())),
                fontEmSize: f32::from_bits(g.size_bits) * fine as f32,
                glyphCount: 1,
                glyphIndices: &g.index,
                glyphAdvances: &advance,
                glyphOffsets: &offset,
                isSideways: false.into(),
                bidiLevel: 0,
            };
            let analysis = self.factory.CreateGlyphRunAnalysis(
                &run,
                None,
                DWRITE_RENDERING_MODE1_NATURAL_SYMMETRIC,
                DWRITE_MEASURING_MODE_NATURAL,
                DWRITE_GRID_FIT_MODE_DISABLED,
                DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
                phase * fine as f32,
                0.0,
            );
            drop(std::mem::ManuallyDrop::into_inner(run.fontFace));
            let analysis = analysis?;
            let b: RECT = analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1)?;
            if b.right <= b.left || b.bottom <= b.top {
                return Ok(None);
            }
            let (mut b, mut w, mut h) = (b, (b.right - b.left) as u32, (b.bottom - b.top) as u32);
            let mut px = vec![0u8; (w * h) as usize];
            analysis.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &b, &mut px)?;
            if g.soft {
                let em = f32::from_bits(g.size_bits) * fine as f32;
                (px, b) = soften(&px, b, em);
                (w, h) = ((b.right - b.left) as u32, (b.bottom - b.top) as u32);
            }

            let (mut x, mut y, mut row) = self.pen;
            if x + w + 1 > ATLAS {
                x = 1;
                y += row + 1;
                row = 0;
            }
            if y + h + 1 > ATLAS || w + 2 > ATLAS {
                self.overflowed = true;
                return Ok(None);
            }
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x, y, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                &px,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w), rows_per_image: None },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            self.pen = (x + w + 1, y, row.max(h));
            let a = ATLAS as f32;
            Ok(Some(Slot {
                left: b.left as f32,
                top: b.top as f32,
                w: w as f32,
                h: h as f32,
                uv: [x as f32 / a, y as f32 / a, (x + w) as f32 / a, (y + h) as f32 / a],
            }))
        }
    }
}

const SOFT: usize = 6;

/// Rounds the corners of a glyph that was drawn `SOFT` times too large, then scales it down. A blur
/// followed by a hard edge leaves straight strokes where they are and cuts every corner.
fn soften(px: &[u8], b: RECT, em: f32) -> (Vec<u8>, RECT) {
    let n = SOFT as i32;
    let reach = (em * 0.032).round().max(1.0) as i32;
    let pad = reach * 3;
    // The result has to start on a whole target pixel.
    let left = (b.left - pad).div_euclid(n) * n;
    let top = (b.top - pad).div_euclid(n) * n;
    let w = ((b.right + pad - left) as usize).div_ceil(SOFT) * SOFT;
    let h = ((b.bottom + pad - top) as usize).div_ceil(SOFT) * SOFT;
    let (sw, sh) = ((b.right - b.left) as usize, (b.bottom - b.top) as usize);
    let mut a = vec![0f32; w * h];
    let (ox, oy) = ((b.left - left) as usize, (b.top - top) as usize);
    for y in 0..sh {
        for x in 0..sw {
            a[(y + oy) * w + x + ox] = px[y * sw + x] as f32 / 255.0;
        }
    }
    let mut t = vec![0f32; w * h];
    for _ in 0..2 {
        blur(&a, &mut t, w, h, reach as usize, true);
        blur(&t, &mut a, w, h, reach as usize, false);
    }
    let (tw, th) = (w / SOFT, h / SOFT);
    let mut out = vec![0u8; tw * th];
    for y in 0..th {
        for x in 0..tw {
            let mut sum = 0.0;
            for j in 0..SOFT {
                for i in 0..SOFT {
                    // A little below one half, because the blur also thins the strokes.
                    sum += ((a[(y * SOFT + j) * w + x * SOFT + i] - 0.44) * 8.0 + 0.5).clamp(0.0, 1.0);
                }
            }
            out[y * tw + x] = (sum * 255.0 / (SOFT * SOFT) as f32).round() as u8;
        }
    }
    let (l, u) = (left / n, top / n);
    (out, RECT { left: l, top: u, right: l + tw as i32, bottom: u + th as i32 })
}

/// Box blur along one axis.
fn blur(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize, across: bool) {
    let (lines, len, step, next) = if across { (h, w, 1, w) } else { (w, h, w, 1) };
    let k = 1.0 / (r * 2 + 1) as f32;
    for l in 0..lines {
        let o = l * next;
        let at = |i: isize| if i < 0 || i >= len as isize { 0.0 } else { src[o + i as usize * step] };
        let mut sum: f32 = (0..=r as isize).map(&at).sum();
        for i in 0..len {
            dst[o + i * step] = sum * k;
            sum += at((i + r + 1) as isize) - at(i as isize - r as isize);
        }
    }
}
