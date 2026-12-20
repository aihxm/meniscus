//! Controls shared by all components.

use super::{Id, Response, Ui, glyph, sub};
use crate::renderer::animation::{QUICK, SMOOTH, SNAP};
use crate::renderer::draw::{Color, Rect, fade, lerp, mix, rgba};
use crate::renderer::materials::Glass;
use crate::renderer::text::Style;

pub const BODY: Style = Style::text(13.0, 400);
pub const STRONG: Style = Style::text(13.0, 600);

impl Ui<'_> {
    /// Glass with its shadow. Everything that floats goes through here.
    pub fn slab(&mut self, r: Rect, radius: f32, material: Glass, tint: Color, opacity: f32) {
        let s = self.th.shadow * opacity;
        let (near, far) = match material {
            Glass::Dock => (0.55, 0.75),
            Glass::Panel => (0.60, 1.0),
            Glass::Tile | Glass::Lit | Glass::Lens => (0.45, 0.45),
            _ => (0.45, 0.6),
        };
        let wide = match material {
            Glass::Panel => 15.0,
            Glass::Dock => 12.0,
            _ => 8.0,
        };
        let drop = Rect { y: r.y + wide * 0.55, ..r };
        self.dl.shadow(drop, radius, wide, rgba(0x000000, s * far));
        self.dl.shadow(Rect { y: r.y + 1.0, ..r }, radius, 2.2, rgba(0x000000, s * near));
        self.dl.glass(r, radius, material, tint, opacity);
    }

    /// Glass button. `on` cross-fades it to the lit material.
    pub fn tile(&mut self, id: Id, r: Rect, radius: f32, on: bool) -> Response {
        let res = self.interact(id, r);
        let lit = self.smooth(sub(id, 0x11), on);
        let press = self.anim(sub(id, 0x12), res.held as u32 as f32, QUICK);
        let r = r.scaled(1.0 - 0.035 * press);
        let glow = fade(self.th.lit, res.glow * 0.07 + press * 0.05);
        self.slab(r, radius, Glass::Tile, glow, 1.0);
        if lit > 0.004 {
            self.dl.glass(r, radius, Glass::Lit, [0.0; 4], lit);
        }
        self.focus_ring(r, radius, res.focused);
        res
    }

    /// Round badge with a symbol, as used inside the wide Control Centre tiles.
    pub fn badge(&mut self, id: Id, cx: f32, cy: f32, size: f32, symbol: &str, on: bool) {
        let lit = self.smooth(id, on);
        let r = Rect::centred(cx, cy, size, size);
        let off = self.th.track;
        self.dl.rect(r, size * 0.5, mix(off, self.th.lit, lit));
        let c = mix(self.th.text, if self.th.light { self.th.on_lit } else { self.th.accent }, lit);
        self.symbol(symbol, cx, cy, size * 0.46, c);
    }

    /// Flat button inside a panel. `primary` uses the accent colour.
    pub fn button(&mut self, id: Id, r: Rect, text: &str, primary: bool) -> bool {
        let res = self.interact(id, r);
        let press = self.anim(sub(id, 1), res.held as u32 as f32, QUICK);
        let r = r.scaled(1.0 - 0.02 * press);
        let radius = r.h * 0.5;
        let lift = rgba(0x000000, self.th.shadow * 0.55 * (1.0 - 0.6 * press));
        self.dl.shadow(Rect { y: r.y + 1.0, ..r }, radius, 2.6, lift);
        let tint = if primary { fade(self.th.accent, 0.88) } else { fade(self.th.lit, 0.10 + 0.10 * res.glow) };
        self.dl.glass(r, radius, Glass::Lens, tint, 1.0);
        if primary {
            self.dl.rect(r, radius, rgba(0xFFFFFF, 0.10 * res.glow));
        }
        let c = if primary { self.th.on_accent } else { self.th.text };
        self.label_centre(text, r.cx(), r.cy(), r.w - 20.0, STRONG, c);
        self.focus_ring(r, radius, res.focused);
        res.clicked
    }

    /// A knob that is solid at rest and turns into a clear lens while it is held.
    fn knob(&mut self, r: Rect, under: Color, press: f32, opacity: f32) {
        let r = r.scaled(1.0 + 0.16 * press);
        let radius = r.h * 0.5;
        self.dl.shadow(Rect { y: r.y + 1.0 + press, ..r }, radius, 2.2 + 2.0 * press, rgba(0x000000, 0.34 * opacity));
        if press > 0.01 {
            self.dl.glass(r, radius, Glass::Lens, fade(under, 0.55), opacity);
        }
        let solid = opacity * (1.0 - 0.82 * press);
        self.dl.gradient(r, radius, rgba(0xFFFFFF, solid), rgba(0xF1F2F5, solid));
        self.dl.border(r, radius, 0.8, rgba(0xFFFFFF, 0.9 * opacity), rgba(0x000000, 0.05 * opacity));
    }

    pub fn switch(&mut self, id: Id, right: f32, cy: f32, on: bool) -> bool {
        let r = Rect::new(right - 46.0, cy - 12.0, 46.0, 24.0);
        let res = self.interact(id, r);
        let t = self.anim(sub(id, 1), on as u32 as f32, SNAP);
        let press = self.smooth(sub(id, 2), res.held);
        let track = mix(self.th.track, self.th.accent, t.clamp(0.0, 1.0));
        self.dl.rect(r, 12.0, track);
        self.dl.border(r, 12.0, 0.8, rgba(0x000000, 0.14), rgba(0xFFFFFF, 0.14));
        self.dl.rect(r, 12.0, fade(self.th.hover, res.glow));
        let w = 27.0;
        let knob = Rect::new(lerp(r.x + 2.0, r.right() - 2.0 - w, t), r.y + 2.0, w, 20.0);
        self.knob(knob, track, press, 1.0);
        self.focus_ring(r, 12.0, res.focused);
        res.clicked
    }

    /// Returns the new value while the user changes it.
    pub fn slider(&mut self, id: Id, r: Rect, value: f32, knob: bool) -> Option<f32> {
        let hit = Rect::new(r.x - 6.0, r.cy() - 13.0, r.w + 12.0, 26.0);
        let res = self.interact(id, hit);
        let mut out = None;
        if res.held {
            out = Some(((self.pointer().0 - r.x) / r.w).clamp(0.0, 1.0));
        } else if res.hovered && self.st.input.wheel != 0.0 {
            out = Some((value + self.st.input.wheel * 0.02).clamp(0.0, 1.0));
        } else if res.focused && self.arrow().0 != 0 {
            out = Some((value + self.arrow().0 as f32 * 0.05).clamp(0.0, 1.0));
        }
        let shown = out.unwrap_or(value).clamp(0.0, 1.0);
        let shown = if res.held { shown } else { self.anim(sub(id, 1), shown, QUICK) };
        let grow = self.anim(sub(id, 2), (res.hovered || res.held) as u32 as f32, SMOOTH);
        let press = self.smooth(sub(id, 3), res.held);
        let h = 5.0 + 1.5 * grow;
        let track = Rect::new(r.x, r.cy() - h * 0.5, r.w, h);
        self.dl.rect(track, h * 0.5, self.th.track);
        self.dl.border(track, h * 0.5, 0.8, rgba(0x000000, 0.14), rgba(0xFFFFFF, 0.10));
        let fill = if knob { self.th.accent } else { self.th.text };
        self.dl.rect(Rect { w: (r.w * shown).max(h), ..track }, h * 0.5, fill);
        let k = if knob { 1.0 } else { grow };
        if k > 0.01 {
            let d = 0.7 + 0.3 * k;
            let c = Rect::centred(r.x + r.w * shown, r.cy(), 24.0 * d, 16.0 * d);
            self.knob(c, fill, press, k);
        }
        self.focus_ring(hit, 13.0, res.focused);
        out
    }

    /// Segmented choice. Returns the index that was clicked.
    pub fn segments(&mut self, id: Id, r: Rect, options: &[&str], current: usize) -> Option<usize> {
        self.dl.rect(r, r.h * 0.5, self.th.track);
        let w = (r.w - 4.0) / options.len() as f32;
        let x = self.anim(sub(id, 99), current as f32, SNAP);
        let thumb = Rect::new(r.x + 2.0 + x * w, r.y + 2.0, w, r.h - 4.0);
        self.dl.border(r, r.h * 0.5, 0.8, rgba(0x000000, 0.12), rgba(0xFFFFFF, 0.10));
        self.dl.shadow(Rect { y: thumb.y + 1.0, ..thumb }, thumb.h * 0.5, 2.8, rgba(0x000000, 0.26));
        let top = if self.th.light { rgba(0xFFFFFF, 0.92) } else { rgba(0x8C8C95, 0.62) };
        self.dl.glass(thumb, thumb.h * 0.5, Glass::Lens, top, 1.0);
        let mut out = None;
        for (i, o) in options.iter().enumerate() {
            let cell = Rect::new(r.x + 2.0 + i as f32 * w, r.y + 2.0, w, r.h - 4.0);
            let res = self.interact(sub(id, i as u64), cell);
            let c = if i == current { self.th.text } else { mix(self.th.text2, self.th.text, res.glow) };
            self.label_centre(o, cell.cx(), cell.cy(), w - 8.0, if i == current { STRONG } else { BODY }, c);
            self.focus_ring(cell, cell.h * 0.5, res.focused);
            if res.clicked && i != current {
                out = Some(i);
            }
        }
        out
    }

    /// Full-width list row with a hover slab. Contents are drawn by the caller.
    pub fn row(&mut self, id: Id, r: Rect, radius: f32, selected: bool) -> Response {
        let res = self.interact(id, r);
        let sel = self.anim(sub(id, 1), selected as u32 as f32, QUICK);
        let a = (res.glow * 0.8).max(sel * 1.35);
        if a > 0.004 {
            self.dl.rect(r, radius, fade(self.th.press, a));
            self.dl.border(r, radius, 0.8, rgba(0xFFFFFF, 0.10 * a), rgba(0xFFFFFF, 0.02 * a));
        }
        self.focus_ring(r, radius, res.focused);
        res
    }

    pub fn tick(&mut self, cx: f32, cy: f32, c: Color) {
        self.symbol(glyph::CHECK, cx, cy, 13.0, c);
    }

    pub fn rule(&mut self, x: f32, y: f32, w: f32) {
        self.dl.rect(Rect::new(x, y, w, 1.0 / self.dl.scale), 0.0, self.th.line);
    }
}
