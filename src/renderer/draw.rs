//! The draw list. Components describe a surface in logical pixels, this turns it into one instance
//! buffer that the GPU draws with a single call.

use crate::renderer::icons::IconRef;
use crate::renderer::materials::Glass;
use crate::renderer::text::{TextEngine, TextLayout};
use bytemuck::{Pod, Zeroable};

pub type Color = [f32; 4];

pub const fn rgb(hex: u32) -> Color {
    rgba(hex, 1.0)
}

pub const fn rgba(hex: u32, a: f32) -> Color {
    [((hex >> 16) & 255) as f32 / 255.0, ((hex >> 8) & 255) as f32 / 255.0, (hex & 255) as f32 / 255.0, a]
}

pub fn fade(c: Color, a: f32) -> Color {
    [c[0], c[1], c[2], c[3] * a]
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    std::array::from_fn(|i| lerp(a[i], b[i], t))
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn centred(cx: f32, cy: f32, w: f32, h: f32) -> Self {
        Self::new(cx - w * 0.5, cy - h * 0.5, w, h)
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w * 0.5
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h * 0.5
    }
    pub fn inset(&self, d: f32) -> Self {
        Self::new(self.x + d, self.y + d, (self.w - d * 2.0).max(0.0), (self.h - d * 2.0).max(0.0))
    }
    pub fn scaled(&self, k: f32) -> Self {
        Self::centred(self.cx(), self.cy(), self.w * k, self.h * k)
    }
    pub fn contains(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.0 < self.right() && p.1 >= self.y && p.1 < self.bottom()
    }
    pub fn union(&self, o: &Rect) -> Rect {
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        Rect::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct Instance {
    pub rect: [f32; 4],
    pub color: [f32; 4],
    pub color2: [f32; 4],
    pub params: [f32; 4],
    pub uv: [f32; 4],
    pub clip: [f32; 4],
    pub info: [u32; 4],
}

const EVERYTHING: [f32; 4] = [-1.0e6, -1.0e6, 1.0e6, 1.0e6];

pub struct DrawList {
    pub items: Vec<Instance>,
    pub scale: f32,
    /// Some glass in the list has a surface that moves.
    pub liquid: bool,
    clip: Vec<[f32; 4]>,
    opacity: f32,
}

impl DrawList {
    pub fn new(scale: f32) -> Self {
        Self { items: Vec::new(), scale, liquid: false, clip: Vec::new(), opacity: 1.0 }
    }

    pub fn reset(&mut self, scale: f32) {
        self.items.clear();
        self.clip.clear();
        self.opacity = 1.0;
        self.liquid = false;
        self.scale = scale;
    }

    /// Sets the opacity of everything drawn next and returns the previous value.
    pub fn set_opacity(&mut self, a: f32) -> f32 {
        std::mem::replace(&mut self.opacity, a)
    }

    pub fn push_clip(&mut self, r: Rect) {
        let s = self.scale;
        let mut c = [r.x * s, r.y * s, r.right() * s, r.bottom() * s];
        if let Some(p) = self.clip.last() {
            c = [c[0].max(p[0]), c[1].max(p[1]), c[2].min(p[2]), c[3].min(p[3])];
        }
        self.clip.push(c);
    }

    pub fn pop_clip(&mut self) {
        self.clip.pop();
    }

    fn push(&mut self, kind: u32, r: Rect, color: Color, color2: Color, params: [f32; 4], uv: [f32; 4], arg: u32) {
        let s = self.scale;
        self.items.push(Instance {
            rect: [r.x * s, r.y * s, r.w * s, r.h * s],
            color: fade(color, self.opacity),
            color2: fade(color2, self.opacity),
            params,
            uv,
            clip: self.clip.last().copied().unwrap_or(EVERYTHING),
            info: [kind, arg, 0, 0],
        });
    }

    pub fn rect(&mut self, r: Rect, radius: f32, c: Color) {
        self.push(0, r, c, c, [radius * self.scale, 0.0, 0.0, 0.0], [0.0; 4], 0);
    }

    pub fn gradient(&mut self, r: Rect, radius: f32, top: Color, bottom: Color) {
        self.push(0, r, top, bottom, [radius * self.scale, 0.0, 0.0, 0.0], [0.0; 4], 0);
    }

    /// Rectangle with a soft edge of `feather` logical pixels.
    pub fn soft(&mut self, r: Rect, radius: f32, feather: f32, c: Color) {
        self.push(0, r, c, c, [radius * self.scale, feather * self.scale, 0.0, 0.0], [0.0; 4], 0);
    }

    pub fn border(&mut self, r: Rect, radius: f32, width: f32, top: Color, bottom: Color) {
        self.push(1, r, top, bottom, [radius * self.scale, (width * self.scale).max(1.0), 0.0, 0.0], [0.0; 4], 0);
    }

    pub fn shadow(&mut self, r: Rect, radius: f32, sigma: f32, c: Color) {
        self.push(2, r, c, c, [radius * self.scale, sigma * self.scale, 0.0, 0.0], [0.0; 4], 0);
    }

    /// `tint` adds to the body colour of the material by its alpha.
    pub fn glass(&mut self, r: Rect, radius: f32, material: Glass, tint: Color, opacity: f32) {
        let o = self.set_opacity(1.0);
        self.push(
            5,
            r,
            tint,
            [1.0, 1.0, 1.0, opacity * o],
            [radius * self.scale, 0.0, 0.0, 0.0],
            [0.0; 4],
            material as u32,
        );
        self.opacity = o;
    }

    /// Decorative glass whose two colours run into each other.
    pub fn liquid(&mut self, r: Rect, radius: f32, a: Color, b: Color, opacity: f32) {
        self.liquid = true;
        let o = self.set_opacity(1.0);
        let second = [b[0], b[1], b[2], opacity * o];
        self.push(5, r, a, second, [radius * self.scale, 0.0, 0.0, 0.0], [0.0; 4], Glass::Liquid as u32);
        self.opacity = o;
    }

    pub fn ring(&mut self, r: Rect, width: f32, progress: f32, c: Color, track: Color) {
        self.push(6, r, c, track, [width * self.scale, progress, 0.0, 0.0], [0.0; 4], 0);
    }

    /// Straight stroke with round ends.
    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), width: f32, c: Color) {
        let s = self.scale;
        let w = width * 0.5;
        let r = Rect::new(a.0.min(b.0) - w, a.1.min(b.1) - w, (a.0 - b.0).abs() + width, (a.1 - b.1).abs() + width);
        self.push(8, r, c, c, [w * s, 0.0, 0.0, 0.0], [a.0 * s, a.1 * s, b.0 * s, b.1 * s], 0);
    }

    pub fn icon(&mut self, icon: IconRef, r: Rect, radius: f32, tint: Color) {
        self.push(4, r, tint, tint, [radius * self.scale, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 1.0], icon.layer);
    }

    /// Draws a laid-out text with its top-left corner at (x, y).
    pub fn text(&mut self, engine: &mut TextEngine, layout: &TextLayout, x: f32, y: f32, c: Color) {
        let s = self.scale;
        let ox = x * s;
        // Baselines sit on whole pixels, otherwise small text turns soft.
        let oy = (y * s + layout.baseline).round() - layout.baseline;
        let clip = self.clip.last().copied().unwrap_or(EVERYTHING);
        let color = fade(c, self.opacity);
        for g in &layout.glyphs {
            let px = ox + g.x;
            let Some(slot) = engine.glyph(g, px - px.floor()) else {
                continue;
            };
            self.items.push(Instance {
                rect: [px.floor() + slot.left, (oy + g.y).round() + slot.top, slot.w, slot.h],
                color,
                color2: color,
                params: [0.0; 4],
                uv: slot.uv,
                clip,
                info: [3, 0, 0, 0],
            });
        }
    }
}
