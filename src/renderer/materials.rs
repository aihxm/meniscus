//! Glass materials. Components pick one by role; the shader is the same for all of them.

use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct Material {
    /// Body colour and opacity of the glass.
    pub tint: [f32; 4],
    /// Frost (pyramid level), bevel width, distance to the desktop behind, dispersion.
    pub optics: [f32; 4],
    /// Specular rim, Fresnel edge, gloss gradient, surface noise.
    pub light: [f32; 4],
    /// Saturation, gain, inner shade, light scattered inside the slab.
    pub tone: [f32; 4],
    /// Reflection of the light source, thickness, glow on the far side, liquid surface.
    pub body: [f32; 4],
}

/// Primary glass carries whole surfaces, secondary glass floats briefly or lies on top, interactive
/// glass answers to the pointer, liquid glass decorates.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glass {
    /// Primary: a thick polished slab, nearly clear.
    Dock = 0,
    /// Primary: thick and deep, quiet enough to read on.
    Panel = 1,
    /// Interactive: a small lens with a strong rim.
    Tile = 2,
    /// Secondary: light and delicate. Notifications, labels, menus, widgets.
    Thin = 3,
    /// Menu bar once a window sits behind it.
    Bar = 4,
    /// Interactive, switched on.
    Lit = 5,
    /// Decorative: coloured, with a moving surface.
    Liquid = 6,
    /// Interactive: knobs, thumbs and buttons that rest on other glass.
    Lens = 7,
}

pub const COUNT: usize = 8;

/// Opacity that text-carrying glass reaches over a clashing desktop. The same number is in glass.wgsl.
#[cfg(test)]
pub const ADAPT_TO: f32 = 0.84;

impl Material {
    /// Opacity of the body over something of this brightness, the way the shader adapts it.
    #[cfg(test)]
    pub fn opacity_over(&self, behind: f32) -> f32 {
        let step = |a: f32, b: f32, x: f32| {
            let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let body = 0.2126 * self.tint[0] + 0.7152 * self.tint[1] + 0.0722 * self.tint[2];
        let a = self.tint[3];
        a + (a.max(ADAPT_TO) - a) * step(0.30, 0.85, (behind - body).abs()) * step(0.36, 0.5, a)
    }

    /// Applies the user's transparency preference: 0 = solid, 0.5 = as designed, 1 = clear.
    /// `clearest` is the opacity at 1: glass that carries text keeps enough body to stay readable.
    pub fn with_clarity(mut self, clarity: f32, clearest: f32) -> Self {
        let a = self.tint[3];
        self.tint[3] = if clarity < 0.5 {
            a + (0.97 - a) * (1.0 - clarity * 2.0)
        } else {
            a + (clearest.min(a) - a) * (clarity * 2.0 - 1.0)
        };
        if clarity > 0.5 {
            self.optics[0] *= 1.0 - (clarity - 0.5) * 0.8;
        }
        self
    }
}
