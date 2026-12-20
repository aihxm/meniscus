//! One component on screen: its window pair, its swap chain, its place, and its open state.

use super::desktop::Screen;
use crate::components::*;
use crate::config::settings::{Config, Motion as MotionSetting, Scene, Tone};
use crate::platform::thumbs::Thumbs;
use crate::platform::window::{Role, WindowPair};
use crate::platform::{apps, shell};
use crate::renderer::animation::{CLOSE, OPEN, SMOOTH, Spring};
use crate::renderer::draw::{DrawList, Rect};
use crate::renderer::gpu::{Gpu, SURFACE_FORMAT};
use crate::renderer::icons::{IconPixels, IconStore, SIZE};
use crate::renderer::surface::{Atlases, Globals, GpuSurface, Painter, Source};
use crate::renderer::text::TextEngine;
use crate::renderer::wallpaper::Wallpaper;
use crate::themes::{LIGHT, Theme};
use crate::ui::{Ui, UiState};
use crate::utils::image::{shrink, squeeze};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::RECT;

/// Everything drawing needs, shared by all surfaces.
pub struct Kit {
    pub gpu: Gpu,
    pub text: TextEngine,
    pub icons: IconStore,
    pub theme: Theme,
    pub missing: Vec<(u64, String)>,
    pub start: Instant,
}

pub enum Component {
    MenuBar(menu_bar::State),
    Dock(dock::State),
    ControlCentre(pages::State),
    Launcher(launcher::State),
    Device(device_panel::State),
    Menu(menu::State),
    Toast(notifications::State),
    Settings(settings::State),
    PullDown(pull_down::State),
    Centre(centre::State),
    Board,
    Groups(groups::State),
}

impl Component {
    pub fn kind(&self) -> Kind {
        match self {
            Component::MenuBar(_) => Kind::MenuBar,
            Component::Dock(_) => Kind::Dock,
            Component::ControlCentre(_) => Kind::ControlCentre,
            Component::Launcher(_) => Kind::Launcher,
            Component::Device(_) => Kind::Device,
            Component::Menu(_) => Kind::Menu,
            Component::Toast(_) => Kind::Toast,
            Component::Settings(_) => Kind::Settings,
            Component::PullDown(_) => Kind::PullDown,
            Component::Centre(_) => Kind::Centre,
            Component::Board => Kind::Board,
            Component::Groups(_) => Kind::Groups,
        }
    }

    pub fn draw(&mut self, ui: &mut Ui, cx: &Context, size: (f32, f32), covered: bool, out: &mut Vec<Action>) {
        match self {
            Component::MenuBar(st) => menu_bar::draw(ui, cx, st, size.0, covered, out),
            Component::Dock(st) => dock::draw(ui, cx, st, size, out),
            Component::ControlCentre(st) => control_centre::draw(ui, cx, st, size, out),
            Component::Launcher(st) => launcher::draw(ui, cx, st, out),
            Component::Device(st) => device_panel::draw(ui, cx, st, out),
            Component::Menu(st) => menu::draw(ui, st, size, out),
            Component::Toast(st) => notifications::draw(ui, st, out),
            Component::Settings(st) => settings::draw(ui, cx, st, out),
            Component::PullDown(st) => pull_down::draw(ui, cx, st, size, out),
            Component::Centre(st) => centre::draw(ui, cx, st, size, out),
            Component::Board => centre::draw_board(ui, cx, out),
            Component::Groups(st) => groups::draw(ui, cx, st, size, out),
        }
    }

    /// Place on a monitor with `size` physical pixels. `near` is a rectangle on the same monitor in
    /// logical pixels, and whether to open above it.
    pub fn place(
        &self,
        text: &mut TextEngine,
        cx: &Context,
        size: (u32, u32),
        scale: f32,
        near: Option<(Rect, bool)>,
    ) -> Place {
        let (w, h) = (size.0 as f32 / scale, size.1 as f32 / scale);
        let top = if cx.cfg.menu_bar { menu_bar::HEIGHT } else { 0.0 };
        let m = MARGIN;
        let at = |x: f32, y: f32, sw: f32, sh: f32, ax: f32, ay: f32| Place {
            rect: Rect::new(x, y, sw, sh),
            anchor: (ax, ay),
        };
        match self {
            Component::MenuBar(_) => at(0.0, 0.0, w, menu_bar::HEIGHT + 14.0, 0.5, 0.0),
            Component::Dock(_) => {
                let (dw, dh) = dock::size(cx, w);
                at((w - dw) * 0.5, h - dh, dw, dh, 0.5, 1.0)
            }
            Component::ControlCentre(_) => {
                let sw = control_centre::WIDTH + m * 2.0;
                let sh = (control_centre::height(cx) + m * 2.0).min(h - top);
                at(w - sw + m - 12.0, top + 10.0 - m, sw, sh, 1.0 - m / sw, m / sh)
            }
            Component::Launcher(_) => {
                let (sw, sh) = (launcher::WIDTH + m * 2.0, launcher::HEIGHT + m * 2.0);
                at((w - sw) * 0.5, (h * 0.22 - m).max(top), sw, sh, 0.5, (m + 29.0) / sh)
            }
            Component::Device(st) => {
                let sw = device_panel::width(cx, st) + m * 2.0;
                let content = device_panel::height(cx, st);
                let sh = content + m * 2.0;
                let x = near.map_or(w - sw + m - 12.0, |(r, _)| (r.cx() - sw * 0.5).clamp(12.0 - m, w - sw + m - 12.0));
                let above = near.is_some_and(|n| n.1);
                let y = if above { near.unwrap().0.y - content - 14.0 - m } else { top + 10.0 - m };
                let ax = near.map_or(1.0 - m / sw, |(r, _)| ((r.cx() - x) / sw).clamp(0.0, 1.0));
                at(x, y, sw, sh, ax, if above { 1.0 - m / sh } else { m / sh })
            }
            Component::Menu(st) => {
                text.scale = scale;
                let (mw, mh) = st.size(text);
                let (r, above) = near.unwrap_or((Rect::new(w * 0.5, h * 0.5, 0.0, 0.0), false));
                let left = if above { r.cx() - mw * 0.5 } else { r.x };
                let left = left.clamp(8.0, (w - mw - 8.0).max(8.0));
                let y = if above { (r.y - mh - 18.0).max(top + 4.0) } else { (r.bottom() + 6.0).min(h - mh - 8.0) };
                let (sw, sh) = (mw + m * 2.0, mh + m * 2.0);
                let ax = ((r.cx() - (left - m)) / sw).clamp(0.0, 1.0);
                at(left - m, y - m, sw, sh, ax, if above { 1.0 - m / sh } else { m / sh })
            }
            Component::Toast(_) => {
                let (sw, sh) = notifications::size();
                at(w - sw + m - 12.0, top + 10.0 - m, sw, sh, 1.0, 0.0)
            }
            Component::PullDown(_) => {
                let (sw, sh) = pull_down::size(w);
                at((w - sw) * 0.5, top + pull_down::GAP - m, sw, sh.min(h + m), 0.5, m / sh)
            }
            Component::Centre(_) => {
                let (sw, sh) = (centre::WIDTH + m * 2.0, h - top - 24.0 + m * 2.0);
                at(w - sw + m - 14.0, top + 12.0 - m, sw, sh, 1.0, 0.1)
            }
            Component::Board => {
                let (bw, bh) = centre::board_size(cx);
                let (sw, sh) = (bw + m * 2.0, (bh + m * 2.0).min(h - top));
                at(w - sw + m - 24.0, top + 24.0 - m, sw, sh, 1.0, 0.0)
            }
            Component::Groups(_) => {
                let (gw, gh) = groups::size(cx, w);
                let (sw, sh) = (gw + m * 2.0, (gh + m * 2.0).min(h));
                at(((w - sw) * 0.5).round(), ((h - sh) * 0.42).round().max(0.0), sw, sh, 0.5, 0.5)
            }
            Component::Settings(_) => {
                let (sw, sh) = (settings::WIDTH + m * 2.0, settings::HEIGHT + m * 2.0);
                at(((w - sw) * 0.5).round(), ((h - sh) * 0.44).round(), sw, sh, 0.5, 0.5)
            }
        }
    }
}

/// Position and size in logical pixels relative to the monitor, and the point it grows from.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub rect: Rect,
    /// Fraction of the surface size.
    pub anchor: (f32, f32),
}

pub struct Surface {
    pub screen: usize,
    pub pair: WindowPair,
    pub comp: Component,
    pub ui: UiState,
    gpu: GpuSurface,
    dl: DrawList,
    pub origin: (i32, i32),
    pub scale: f32,
    anchor: (f32, f32),
    open: Spring,
    pub closing: bool,
    pointer: Spring,
    /// Movement of liquid glass: how far it has flowed, and how much it is stirred right now.
    flow: f32,
    stir: f32,
    stirred_at: (f32, f32),
    /// Needs another frame.
    pub dirty: bool,
    /// Only what lies behind the glass changed, the last draw list is still right.
    pub backdrop_dirty: bool,
    moving: bool,
    /// A foreign window lies behind the interactive area.
    pub overlapped: bool,
    /// Switched off by a full-screen application.
    pub hidden: bool,
    last: Instant,
    input_rect: Option<RECT>,
    /// The interactive area has changed, so other windows may lie behind it now.
    pub shifted: bool,
    /// The component wants to be drawn again at this time.
    again: Option<Instant>,
    thumbs: Thumbs,
}

/// Draws a list into a texture and reads it back as premultiplied BGRA.
pub fn paint_picture(
    kit: &Kit,
    dl: &DrawList,
    (w, h): (u32, u32),
    globals: &mut Globals,
    source: &Source,
) -> Result<Vec<u8>, String> {
    let gpu = &kit.gpu;
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
    let target = gpu.texture(w, h, 1, SURFACE_FORMAT, usage);
    let atlases = Atlases { glyphs: &kit.text.view, icons: &kit.icons.view };
    let mut painter = Painter::new(gpu);
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    painter.prepare(gpu, &mut enc, (w, h), dl, globals, source, true, &atlases);
    painter.draw(gpu, &mut enc, &target.create_view(&Default::default()), dl);
    gpu.queue.submit([enc.finish()]);
    gpu.read_texture(&target)
}

/// What the compositor of Windows does: premultiplied BGRA over an RGBA canvas.
pub fn composite(canvas: &mut [u8], size: (u32, u32), px: &[u8], (w, h): (u32, u32), origin: (i32, i32)) {
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let (dx, dy) = (x + origin.0, y + origin.1);
            if dx < 0 || dy < 0 || dx >= size.0 as i32 || dy >= size.1 as i32 {
                continue;
            }
            let s = ((y as u32 * w + x as u32) * 4) as usize;
            let d = ((dy as u32 * size.0 + dx as u32) * 4) as usize;
            let keep = 255 - px[s + 3] as u32;
            for c in 0..3 {
                let v = px[s + 2 - c] as u32 + (canvas[d + c] as u32 * keep + 127) / 255;
                canvas[d + c] = v.min(255) as u8;
            }
        }
    }
}

/// Reads an icon by the path a component asked for. Slow, belongs on a worker thread.
pub fn icon_pixels(path: &str) -> Option<IconPixels> {
    match path {
        dock::BIN_EMPTY => apps::load_resource_icon("%windir%\\system32\\imageres.dll,-55"),
        dock::BIN_FULL => apps::load_resource_icon("%windir%\\system32\\imageres.dll,-54"),
        _ => {
            if let Some(r) = path.strip_prefix("res:") {
                return apps::load_resource_icon(r);
            }
            if let Some(s) = path.strip_prefix("scene:") {
                let w = (SIZE as f32 * aspect(s)) as u32;
                let px = shell::wallpaper_pixels(0, w, SIZE).ok()?;
                return Some(IconPixels::new(squeeze(&px, w as usize, SIZE as usize, SIZE as usize)));
            }
            apps::load_icon(&apps::shell_path(path))
        }
    }
}

/// `scene:tone:aspect`, the aspect in twentieths.
fn aspect(spec: &str) -> f32 {
    spec.rsplit(':').next().and_then(|a| a.parse::<f32>().ok()).unwrap_or(20.0) / 20.0
}

/// Preview of a generated wallpaper for the settings. None for the user's own picture.
pub fn scene_pixels(gpu: &Gpu, spec: &str) -> Option<IconPixels> {
    let mut parts = spec.split(':');
    let (scene, tone) = (parts.next()?, parts.next()?);
    let scene = Scene::GENERATED.into_iter().find(|s| format!("{s:?}") == scene)?;
    let tone = Tone::ALL.into_iter().find(|t| format!("{t:?}") == tone).unwrap_or_default();
    // Rendered as if it were large, so that lips and highlights keep their fineness, then averaged.
    const FINE: u32 = 6;
    let t = Wallpaper::new(gpu, SIZE * FINE, SIZE * FINE);
    t.render_as(gpu, scene, tone, 0.0, 0.0, [720.0 * aspect(spec), 720.0]);
    let px = gpu.read_texture(&t.texture).ok()?;
    Some(IconPixels::new(shrink(&px, SIZE as usize, FINE as usize)))
}

pub fn role(kind: Kind) -> Role {
    match kind {
        Kind::MenuBar | Kind::Dock | Kind::Toast => Role::Bar,
        Kind::Settings => Role::Window,
        Kind::Board => Role::Desktop,
        _ => Role::Panel,
    }
}

impl Surface {
    pub fn new(
        kit: &Kit,
        screen: usize,
        s: &Screen,
        comp: Component,
        place: Place,
        motion: MotionSetting,
    ) -> Result<Self, String> {
        let kind = comp.kind();
        let title = if kind == Kind::Settings { "Meniscus settings" } else { "Meniscus" };
        let pair = WindowPair::new(role(kind), title).map_err(|e| format!("window: {}", e.message()))?;
        let scale = s.mon.scale;
        let (w, h) = ((place.rect.w * scale).ceil() as u32, (place.rect.h * scale).ceil() as u32);
        let gpu = GpuSurface::new(&kit.gpu, pair.visual, w, h, false)?;
        let mut open = Spring::new(0.0, OPEN);
        open.target = 1.0;
        if motion == MotionSetting::Off {
            open.snap(1.0);
        } else if motion == MotionSetting::Reduced {
            open.set_motion(SMOOTH);
        }
        let mut out = Self {
            screen,
            pair,
            comp,
            ui: UiState::default(),
            gpu,
            dl: DrawList::new(scale),
            origin: (0, 0),
            scale,
            anchor: place.anchor,
            open,
            closing: false,
            pointer: Spring::new(0.0, SMOOTH),
            flow: 0.0,
            stir: 1.0,
            stirred_at: (0.0, 0.0),
            dirty: true,
            backdrop_dirty: true,
            moving: false,
            overlapped: false,
            hidden: false,
            last: Instant::now(),
            input_rect: None,
            shifted: false,
            again: None,
            thumbs: Thumbs::default(),
        };
        out.ui.own_tab = kind == Kind::Launcher;
        out.place(kit, s, place);
        Ok(out)
    }

    pub fn kind(&self) -> Kind {
        self.comp.kind()
    }

    pub fn place(&mut self, kit: &Kit, s: &Screen, place: Place) {
        let m = s.mon.bounds;
        self.anchor = place.anchor;
        self.origin =
            (m.left + (place.rect.x * self.scale).round() as i32, m.top + (place.rect.y * self.scale).round() as i32);
        let (w, h) = ((place.rect.w * self.scale).ceil() as u32, (place.rect.h * self.scale).ceil() as u32);
        self.gpu.resize(&kit.gpu, w, h);
        self.sync_place();
    }

    fn sync_place(&mut self) {
        let (w, h) = self.gpu.size();
        self.pair.place_visual(RECT {
            left: self.origin.0,
            top: self.origin.1,
            right: self.origin.0 + w as i32,
            bottom: self.origin.1 + h as i32,
        });
        self.input_rect = None;
        self.dirty = true;
        self.backdrop_dirty = true;
        self.sync_input();
    }

    pub fn move_by(&mut self, dx: f32, dy: f32) {
        let d = ((dx * self.scale).round() as i32, (dy * self.scale).round() as i32);
        if d != (0, 0) {
            self.origin = (self.origin.0 + d.0, self.origin.1 + d.1);
            self.sync_place();
        }
    }

    pub fn size(&self) -> (u32, u32) {
        self.gpu.size()
    }

    pub fn logical(&self) -> (f32, f32) {
        let (w, h) = self.gpu.size();
        (w as f32 / self.scale, h as f32 / self.scale)
    }

    /// Visual rectangle in screen pixels.
    pub fn bounds(&self) -> RECT {
        let (w, h) = self.gpu.size();
        RECT {
            left: self.origin.0,
            top: self.origin.1,
            right: self.origin.0 + w as i32,
            bottom: self.origin.1 + h as i32,
        }
    }

    /// Interactive area in screen pixels.
    pub fn region(&self) -> Option<RECT> {
        let r = self.ui.region?;
        let s = self.scale;
        Some(RECT {
            left: self.origin.0 + (r.x * s).floor() as i32,
            top: self.origin.1 + (r.y * s).floor() as i32,
            right: self.origin.0 + (r.right() * s).ceil() as i32,
            bottom: self.origin.1 + (r.bottom() * s).ceil() as i32,
        })
    }

    fn sync_input(&mut self) {
        let r = if self.closing || self.hidden { None } else { self.region() };
        // Without an interactive area the input window waits outside of every monitor.
        let r = r.unwrap_or(RECT { left: -32000, top: -32000, right: -31999, bottom: -31999 });
        if self.input_rect != Some(r) {
            self.input_rect = Some(r);
            self.shifted = true;
            self.pair.place_input(r);
        }
    }

    /// Screen pixels to logical pixels of this surface.
    pub fn local(&self, x: i32, y: i32) -> (f32, f32) {
        ((x - self.origin.0) as f32 / self.scale, (y - self.origin.1) as f32 / self.scale)
    }

    pub fn close(&mut self, motion: MotionSetting) {
        if self.closing {
            return;
        }
        self.closing = true;
        self.open.set_motion(CLOSE);
        self.open.target = 0.0;
        if motion == MotionSetting::Off {
            self.open.snap(0.0);
        }
        self.dirty = true;
        self.sync_input();
    }

    /// Finished closing, can be dropped.
    pub fn gone(&self) -> bool {
        self.closing && self.open.value < 0.012
    }

    /// Lets the component describe itself. Returns true while something moves.
    pub fn pass(&mut self, kit: &mut Kit, cfg: &Config, sys: &Sys, dt: f32, out: &mut Vec<Action>) -> bool {
        self.dl.reset(self.scale);
        kit.text.scale = self.scale;
        let size = self.logical();
        let cx = Context { cfg, sys };
        let mut ui = Ui::new(
            &mut self.dl,
            &mut kit.text,
            &mut kit.icons,
            &mut self.ui,
            &kit.theme,
            dt,
            cfg.motion,
            &mut kit.missing,
        );
        self.comp.draw(&mut ui, &cx, size, self.overlapped, out);
        let moving = ui.finish();
        self.again = self.ui.again.map(|s| Instant::now() + Duration::from_secs_f32(s.max(0.015)));
        self.sync_input();
        self.dirty = true;
        moving
    }

    /// When the component wants its next frame. Nothing while it cannot be seen.
    pub fn next_tick(&self) -> Option<Instant> {
        self.again.filter(|_| !self.hidden && !self.closing)
    }

    /// The time from `next_tick` has come.
    pub fn tick(&mut self) {
        self.again = None;
        self.dirty = true;
    }

    /// Puts the miniatures of other windows where the last frame left room for them.
    fn sync_thumbs(&mut self, zoom: f32, opacity: f32) {
        if self.ui.thumbs.is_empty() && self.thumbs.is_empty() || crate::platform::window::unseen() {
            return;
        }
        let (w, h) = self.gpu.size();
        let (ax, ay) = (self.anchor.0 * w as f32, self.anchor.1 * h as f32);
        let x = |v: f32| (ax + (v * self.scale - ax) * zoom).round() as i32;
        let y = |v: f32| (ay + (v * self.scale - ay) * zoom).round() as i32;
        let a = (opacity.clamp(0.0, 1.0) * 255.0) as u8;
        let want: Vec<_> = self
            .ui
            .thumbs
            .iter()
            .map(|(id, r)| (*id, RECT { left: x(r.x), top: y(r.y), right: x(r.right()), bottom: y(r.bottom()) }, a))
            .collect();
        self.thumbs.sync(self.pair.visual, &want);
    }

    /// Advances and presents one frame.
    pub fn frame(
        &mut self,
        kit: &mut Kit,
        cfg: &Config,
        sys: &Sys,
        screen: &Screen,
        period: f32,
        out: &mut Vec<Action>,
    ) {
        let now = Instant::now();
        let since = (now - self.last).as_secs_f32();
        self.last = now;
        // After a pause the first step must not cover the whole pause.
        let dt = if self.moving { since.min(0.05) } else { period };

        let mut moving = self.dirty && self.pass(kit, cfg, sys, dt, out);
        moving |= self.open.step(dt);
        let glow = self.ui.input.inside && !self.closing;
        self.pointer.target = glow as u32 as f32;
        if cfg.motion != MotionSetting::Full {
            self.pointer.snap(self.pointer.target);
        }
        moving |= self.pointer.step(dt);
        if self.dl.liquid && cfg.motion == MotionSetting::Full && sys.lively {
            moving |= self.stir(dt);
        }

        let mut globals = self.globals(kit, cfg);
        self.sync_thumbs(globals.xform[2], globals.xform[3]);
        let source = screen.source(self.origin, self.overlapped);
        let atlases = Atlases { glyphs: &kit.text.view, icons: &kit.icons.view };
        let shown = self.gpu.render(&kit.gpu, &self.dl, &mut globals, &source, self.backdrop_dirty, &atlases);
        if shown {
            self.backdrop_dirty = false;
        }
        self.moving = moving;
        self.dirty = moving || !shown;
    }

    /// Liquid glass is set in motion by the pointer and comes to rest by itself, so nothing has to be
    /// drawn while nobody touches it.
    fn stir(&mut self, dt: f32) -> bool {
        let p = self.ui.input.pos;
        if self.ui.input.inside {
            let way = (p.0 - self.stirred_at.0).hypot(p.1 - self.stirred_at.1);
            self.stir = (self.stir + way.min(40.0) * 0.012).min(1.0);
        }
        self.stirred_at = p;
        self.flow = (self.flow + dt * self.stir * 1.1) % 4096.0;
        self.stir *= (-dt / 1.1).exp();
        if self.stir < 0.015 {
            self.stir = 0.0;
        }
        self.stir > 0.0
    }

    fn globals(&self, kit: &Kit, cfg: &Config) -> Globals {
        let v = self.open.value;
        let zoom = if cfg.motion == MotionSetting::Full { 0.94 + 0.06 * v } else { 1.0 };
        let (w, h) = self.gpu.size();
        Globals {
            size: [0.0; 2],
            scale: self.scale,
            time: kit.start.elapsed().as_secs_f32() % 4096.0,
            xform: [self.anchor.0 * w as f32, self.anchor.1 * h as f32, zoom, (v * 1.35).clamp(0.0, 1.0)],
            backdrop: [0.0; 4],
            light: [LIGHT[0], LIGHT[1], self.ui.input.pos.0 * self.scale, self.ui.input.pos.1 * self.scale],
            misc: [self.pointer.value, v.clamp(0.0, 1.0), self.flow, kit.theme.text_contrast],
            materials: kit.theme.materials,
        }
    }

    /// The last frame once more, as premultiplied BGRA. Live glass is invisible to screenshots.
    pub fn picture(&self, kit: &Kit, cfg: &Config, screen: &Screen) -> Result<Vec<u8>, String> {
        let source = screen.source(self.origin, self.overlapped);
        let mut globals = self.globals(kit, cfg);
        paint_picture(kit, &self.dl, self.gpu.size(), &mut globals, &source)
    }

    pub fn wants_frame(&self) -> bool {
        (self.dirty || self.backdrop_dirty) && !self.hidden
    }

    pub fn set_hidden(&mut self, on: bool) {
        if self.hidden != on {
            self.hidden = on;
            if on {
                self.pair.hide();
            } else {
                self.pair.show(false);
                self.dirty = true;
                self.backdrop_dirty = true;
            }
            self.sync_input();
        }
    }
}
