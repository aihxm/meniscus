//! Design tokens. Both themes fill in the same structure, so every component works in both without
//! knowing which one is active.

mod blue;
mod dark;

use crate::config::settings::{Appearance, Config, ThemeId};
use crate::renderer::draw::{Color, rgba};
use crate::renderer::materials::{COUNT, Glass, Material};

#[derive(Clone, Debug)]
pub struct Theme {
    pub light: bool,
    pub text: Color,
    /// Secondary and tertiary text.
    pub text2: Color,
    pub text3: Color,
    pub accent: Color,
    pub on_accent: Color,
    /// Overlays for hovered and pressed elements.
    pub hover: Color,
    pub press: Color,
    /// Track of sliders and switches, and resting buttons.
    pub track: Color,
    pub line: Color,
    /// Switched-on tiles and their contents.
    pub lit: Color,
    pub on_lit: Color,
    /// Plates behind icons that are not square.
    pub plate: [Color; 2],
    pub shadow: f32,
    pub positive: Color,
    pub warning: Color,
    /// The two colours of liquid glass.
    pub liquid: [Color; 2],
    /// Menu-bar text sits on the bare wallpaper.
    pub bar_text: Color,
    pub materials: [Material; COUNT],
    /// Exponent on glyph coverage: below 1 thickens light text on dark glass.
    pub text_contrast: f32,
}

/// Direction towards the light, shared by every surface: top left, mostly top.
pub const LIGHT: [f32; 2] = [-0.342, -0.940];

pub(super) const fn material(
    tint: Color,
    optics: [f32; 4],
    light: [f32; 4],
    tone: [f32; 4],
    body: [f32; 4],
) -> Material {
    Material { tint, optics, light, tone, body }
}

pub(super) const NONE: Material = material([0.0; 4], [0.0; 4], [0.0; 4], [1.0, 1.0, 0.0, 0.0], [0.0; 4]);

impl Theme {
    pub fn resolve(cfg: &Config, windows_light: bool) -> Self {
        let light = match cfg.appearance {
            Appearance::Dark => false,
            Appearance::Light => true,
            Appearance::Auto => windows_light,
        };
        let mut t = match cfg.theme {
            ThemeId::Obsidian => dark::theme(light),
            ThemeId::Tide => blue::theme(light),
        };
        for (i, m) in t.materials.iter_mut().enumerate() {
            // Only glass without text of its own may become almost invisible.
            let clearest = match i {
                i if i == Glass::Lit as usize => continue,
                i if i == Glass::Dock as usize || i == Glass::Liquid as usize || i == Glass::Lens as usize => 0.08,
                _ => 0.5,
            };
            *m = m.with_clarity(cfg.clarity, clearest);
        }
        t
    }
}

/// Parts that only depend on light or dark.
pub(super) fn base(light: bool) -> Theme {
    if light {
        Theme {
            light,
            text: rgba(0x0B0D12, 0.94),
            text2: rgba(0x0B0D12, 0.62),
            text3: rgba(0x0B0D12, 0.40),
            accent: rgba(0x0A74F0, 1.0),
            on_accent: rgba(0xFFFFFF, 1.0),
            hover: rgba(0x000000, 0.055),
            press: rgba(0x000000, 0.11),
            track: rgba(0x000000, 0.14),
            line: rgba(0x000000, 0.10),
            lit: rgba(0xFFFFFF, 0.98),
            on_lit: rgba(0x0A74F0, 1.0),
            plate: [rgba(0xFFFFFF, 1.0), rgba(0xE4E8ED, 1.0)],
            shadow: 0.24,
            positive: rgba(0x22A84A, 1.0),
            warning: rgba(0xE08600, 1.0),
            liquid: [rgba(0xC9DBF2, 0.0), rgba(0xF6E9F0, 0.0)],
            bar_text: rgba(0xFFFFFF, 0.97),
            materials: [NONE; COUNT],
            text_contrast: 1.0,
        }
    } else {
        Theme {
            light,
            text: rgba(0xFFFFFF, 0.96),
            text2: rgba(0xFFFFFF, 0.62),
            text3: rgba(0xFFFFFF, 0.38),
            accent: rgba(0x0A7CFF, 1.0),
            on_accent: rgba(0xFFFFFF, 1.0),
            hover: rgba(0xFFFFFF, 0.07),
            press: rgba(0xFFFFFF, 0.13),
            track: rgba(0xFFFFFF, 0.18),
            line: rgba(0xFFFFFF, 0.10),
            lit: rgba(0xFFFFFF, 0.98),
            on_lit: rgba(0x111114, 1.0),
            plate: [rgba(0x3A3A3F, 1.0), rgba(0x17171A, 1.0)],
            shadow: 0.46,
            positive: rgba(0x30D158, 1.0),
            warning: rgba(0xFFB340, 1.0),
            liquid: [rgba(0x39414F, 0.0), rgba(0x8A93A6, 0.0)],
            bar_text: rgba(0xFFFFFF, 0.97),
            materials: [NONE; COUNT],
            text_contrast: 0.84,
        }
    }
}

/// Contrast ratio of two colours, as WCAG defines it.
#[cfg(test)]
pub fn contrast(a: Color, b: Color) -> f32 {
    let l = |c: Color| {
        let f = |v: f32| {
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
    };
    let (x, y) = (l(a) + 0.05, l(b) + 0.05);
    x.max(y) / x.min(y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::draw::mix;

    /// Body text has to stay readable on panels whatever the wallpaper does behind them.
    #[test]
    fn panel_text_is_readable_over_black_and_white() {
        for theme in [ThemeId::Obsidian, ThemeId::Tide] {
            for appearance in [Appearance::Dark, Appearance::Light] {
                for (clarity, behind) in [(0.5, 0.02), (0.5, 0.75), (1.0, 0.02), (1.0, 0.75), (0.0, 0.02), (0.0, 0.75)]
                {
                    let t = Theme::resolve(&Config { theme, appearance, clarity, ..Default::default() }, false);
                    for glass in [Glass::Panel, Glass::Thin, Glass::Tile] {
                        let m = t.materials[glass as usize];
                        let under = [behind * m.tone[1], behind * m.tone[1], behind * m.tone[1], 1.0];
                        let surface = mix(under, [m.tint[0], m.tint[1], m.tint[2], 1.0], m.opacity_over(behind));
                        let text = mix(surface, t.text, t.text[3]);
                        let c = contrast(text, surface);
                        assert!(
                            c >= 4.5,
                            "{glass:?} {theme:?} {appearance:?} clarity {clarity} behind {behind}: {c:.1}"
                        );
                    }
                }
            }
        }
    }
}
