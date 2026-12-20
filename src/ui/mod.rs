//! A small immediate-mode toolkit. A component describes itself from its state on every pass; this
//! module keeps what has to live between passes: springs, hover, press and keyboard focus.

pub mod glyph;
mod widgets;

use crate::config::settings::Motion as MotionSetting;
use crate::platform::window::Button;
use crate::renderer::animation::{Motion, QUICK, SMOOTH, Spring};
use crate::renderer::draw::{Color, DrawList, Rect};
use crate::renderer::icons::IconStore;
use crate::renderer::text::{Style, TextEngine};
use crate::themes::Theme;
use std::collections::HashMap;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP};

pub type Id = u64;

pub use crate::utils::{hash as id, hash as hash_of};

/// Combines an id with an index or another id.
pub fn sub(a: Id, b: u64) -> Id {
    (a ^ b.wrapping_mul(0x9E37_79B9_7F4A_7C15)).wrapping_mul(0x0100_0000_01b3)
}

#[derive(Default)]
pub struct Input {
    /// Pointer in logical pixels of the surface.
    pub pos: (f32, f32),
    pub inside: bool,
    pub pressed: Option<Button>,
    pub released: Option<Button>,
    pub wheel: f32,
    pub keys: Vec<u16>,
    pub text: String,
}

impl Input {
    pub fn key(&self, vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
        self.keys.contains(&vk.0)
    }
}

#[derive(Default)]
pub struct UiState {
    pub input: Input,
    springs: HashMap<Id, (Spring, u32)>,
    pass: u32,
    hot: Option<Id>,
    next_hot: Option<Id>,
    active: Option<(Id, Button)>,
    focus: Option<Id>,
    focus_visible: bool,
    order: Vec<Id>,
    moving: bool,
    /// Where the pointer is allowed to act, in logical pixels.
    pub region: Option<Rect>,
    /// The component uses the Tab key itself.
    pub own_tab: bool,
    /// Seconds until the component wants to be drawn again, for clocks and progress bars.
    pub again: Option<f32>,
    /// It shows how busy the computer is.
    pub wants_load: bool,
    /// Windows whose miniatures belong into these places.
    pub thumbs: Vec<(isize, Rect)>,
}

#[derive(Clone, Copy, Default)]
pub struct Response {
    pub hovered: bool,
    pub held: bool,
    pub clicked: bool,
    pub right_clicked: bool,
    pub middle_clicked: bool,
    pub focused: bool,
    /// Animated hover amount, 0 to 1.
    pub glow: f32,
}

pub struct Ui<'a> {
    pub dl: &'a mut DrawList,
    pub text: &'a mut TextEngine,
    pub icons: &'a mut IconStore,
    pub st: &'a mut UiState,
    pub th: &'a Theme,
    pub dt: f32,
    pub motion: MotionSetting,
    /// Icons that were not in the store, to be requested by the application.
    pub missing: &'a mut Vec<(u64, String)>,
    clips: Vec<Rect>,
}

impl<'a> Ui<'a> {
    pub fn new(
        dl: &'a mut DrawList,
        text: &'a mut TextEngine,
        icons: &'a mut IconStore,
        st: &'a mut UiState,
        th: &'a Theme,
        dt: f32,
        motion: MotionSetting,
        missing: &'a mut Vec<(u64, String)>,
    ) -> Self {
        st.pass = st.pass.wrapping_add(1);
        st.next_hot = None;
        st.moving = false;
        st.region = None;
        st.again = None;
        st.wants_load = false;
        st.thumbs.clear();
        // Tab moves through whatever could take focus on the previous pass.
        if st.input.key(VK_TAB) && !st.own_tab && !st.order.is_empty() {
            let n = st.order.len();
            let back = crate::platform::window::key_down(windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT);
            let at = st.focus.and_then(|f| st.order.iter().position(|i| *i == f));
            let next = match at {
                Some(i) if back => (i + n - 1) % n,
                Some(i) => (i + 1) % n,
                None if back => n - 1,
                None => 0,
            };
            st.focus = Some(st.order[next]);
            st.focus_visible = true;
        }
        st.order.clear();
        Self { dl, text, icons, st, th, dt, motion, missing, clips: Vec::new() }
    }

    /// Returns true while something is still moving.
    pub fn finish(self) -> bool {
        let pass = self.st.pass;
        self.st.springs.retain(|_, (_, p)| *p == pass);
        self.st.hot = self.st.next_hot;
        if self.st.input.released.is_some() {
            self.st.active = None;
        }
        self.st.input.pressed = None;
        self.st.input.released = None;
        self.st.input.wheel = 0.0;
        self.st.input.keys.clear();
        self.st.input.text.clear();
        self.st.moving
    }

    // ---------------------------------------------------------------------------- animation

    pub fn keep_moving(&mut self) {
        self.st.moving = true;
    }

    /// Draws the surface again after this many seconds, as long as it is on screen.
    pub fn again(&mut self, seconds: f32) {
        self.st.again = Some(self.st.again.map_or(seconds, |a| a.min(seconds)));
    }

    pub fn anim(&mut self, id: Id, target: f32, m: Motion) -> f32 {
        self.anim_from(id, target, target, m)
    }

    /// Like `anim`, but a value seen for the first time starts at `from`.
    pub fn anim_from(&mut self, id: Id, from: f32, target: f32, m: Motion) -> f32 {
        let pass = self.st.pass;
        let (s, p) = self.st.springs.entry(id).or_insert_with(|| (Spring::new(from, m), pass));
        let first = *p != pass;
        *p = pass;
        s.target = target;
        if self.motion != MotionSetting::Full {
            s.snap(target);
        } else {
            // Once per pass, however often the value is asked for.
            self.st.moving |= first && s.step(self.dt) || !s.settled();
        }
        s.value
    }

    // -------------------------------------------------------------------------- interaction

    pub fn pointer(&self) -> (f32, f32) {
        self.st.input.pos
    }

    pub fn over(&self, r: Rect) -> bool {
        self.st.input.inside
            && r.contains(self.st.input.pos)
            && self.clips.iter().all(|c| c.contains(self.st.input.pos))
    }

    pub fn interact(&mut self, id: Id, r: Rect) -> Response {
        self.respond(id, r, true)
    }

    /// `focusable` elements take part in Tab navigation and react to Enter and Space.
    pub fn respond(&mut self, id: Id, r: Rect, focusable: bool) -> Response {
        if focusable {
            self.st.order.push(id);
        }
        let over = self.over(r);
        if over {
            self.st.next_hot = Some(id);
        }
        let hovered = over && self.st.hot == Some(id) && self.st.active.is_none_or(|(a, _)| a == id);
        if hovered && let Some(b) = self.st.input.pressed {
            self.st.active = Some((id, b));
            self.st.focus_visible = false;
            if focusable {
                self.st.focus = Some(id);
            }
        }
        let active = self.st.active.filter(|(a, _)| *a == id).map(|(_, b)| b);
        let done = active.filter(|b| hovered && self.st.input.released == Some(*b));
        let focused = focusable && self.st.focus == Some(id);
        let by_key = focused && self.st.focus_visible && (self.st.input.key(VK_RETURN) || self.st.input.key(VK_SPACE));
        let glow = self.anim(sub(id, 0xF0), hovered as u32 as f32, QUICK);
        Response {
            hovered,
            held: active == Some(Button::Left),
            clicked: done == Some(Button::Left) || by_key,
            right_clicked: done == Some(Button::Right),
            middle_clicked: done == Some(Button::Middle),
            focused: focused && self.st.focus_visible,
            glow,
        }
    }

    pub fn arrow(&self) -> (i32, i32) {
        let i = &self.st.input;
        (i.key(VK_RIGHT) as i32 - i.key(VK_LEFT) as i32, i.key(VK_DOWN) as i32 - i.key(VK_UP) as i32)
    }

    /// Forgets every focusable element seen so far, so that Tab stays inside a dialog.
    pub fn trap_focus(&mut self) {
        self.st.order.clear();
    }

    /// Adds to the area in which the surface receives the pointer.
    pub fn claim(&mut self, r: Rect) {
        self.st.region = Some(self.st.region.map_or(r, |o| o.union(&r)));
    }

    pub fn clip(&mut self, r: Rect) {
        self.dl.push_clip(r);
        self.clips.push(r);
    }

    pub fn unclip(&mut self) {
        self.dl.pop_clip();
        self.clips.pop();
    }

    // ------------------------------------------------------------------------------- drawing

    pub fn label(&mut self, s: &str, x: f32, y: f32, max: f32, style: Style, c: Color) -> f32 {
        if s.is_empty() || max <= 0.0 {
            return 0.0;
        }
        let l = self.text.line(s, style, max);
        self.dl.text(self.text, &l, x, y, c);
        l.width.min(max)
    }

    /// Vertically centred on `cy`.
    pub fn label_mid(&mut self, s: &str, x: f32, cy: f32, max: f32, style: Style, c: Color) -> f32 {
        if s.is_empty() || max <= 0.0 {
            return 0.0;
        }
        let l = self.text.line(s, style, max);
        self.dl.text(self.text, &l, x, cy - l.middle, c);
        l.width.min(max)
    }

    pub fn label_centre(&mut self, s: &str, cx: f32, cy: f32, max: f32, style: Style, c: Color) {
        let l = self.text.line(s, style, max);
        self.dl.text(self.text, &l, cx - l.width.min(max) * 0.5, cy - l.middle, c);
    }

    pub fn label_right(&mut self, s: &str, right: f32, cy: f32, max: f32, style: Style, c: Color) -> f32 {
        let l = self.text.line(s, style, max);
        let w = l.width.min(max);
        self.dl.text(self.text, &l, right - w, cy - l.middle, c);
        w
    }

    pub fn paragraph(&mut self, s: &str, x: f32, y: f32, width: f32, lines: u32, style: Style, c: Color) -> f32 {
        let l = self.text.layout(s, style, width, lines, false);
        self.dl.text(self.text, &l, x, y, c);
        l.height
    }

    pub fn width(&mut self, s: &str, style: Style) -> f32 {
        self.text.line(s, style, 4000.0).width
    }

    /// Symbol from the Windows icon font, centred.
    pub fn symbol(&mut self, g: &str, cx: f32, cy: f32, size: f32, c: Color) {
        let l = self.text.line(g, Style::symbol(size), 200.0);
        self.dl.text(self.text, &l, cx - l.width * 0.5, cy - l.middle, c);
    }

    /// Application icon, on a plate when its shape needs one. `path` is loaded when it is missing.
    pub fn app_icon(&mut self, key: u64, path: &str, r: Rect, plates: bool, dim: f32) {
        let radius = r.w * 0.235;
        let tint = [dim, dim, dim, 1.0];
        match self.icons.get(key) {
            Some(i) if i.plate && plates => {
                self.plate(r, dim);
                self.dl.icon(i, r.scaled(0.74), 0.0, tint);
            }
            Some(i) if i.plate => self.dl.icon(i, r.scaled(0.96), 0.0, tint),
            Some(i) => {
                self.dl.icon(i, r, radius, tint);
                self.dl.border(r, radius, 0.8, [1.0, 1.0, 1.0, 0.20], [1.0, 1.0, 1.0, 0.05]);
            }
            None => {
                self.missing.push((key, path.to_owned()));
                self.plate(r, dim);
            }
        }
    }

    pub fn plate(&mut self, r: Rect, dim: f32) {
        let radius = r.w * 0.235;
        let d = |c: Color| [c[0] * dim, c[1] * dim, c[2] * dim, c[3]];
        let (top, rim) = if self.th.light { (0.9, 0.10) } else { (0.30, 0.04) };
        self.dl.gradient(r, radius, d(self.th.plate[0]), d(self.th.plate[1]));
        self.dl.border(r, radius, 0.8, [1.0, 1.0, 1.0, top], [1.0, 1.0, 1.0, rim]);
    }

    pub fn focus_ring(&mut self, r: Rect, radius: f32, on: bool) {
        if on {
            let c = self.th.accent;
            self.dl.border(r.inset(-2.5), radius + 2.5, 2.0, c, c);
        }
    }

    /// A value that follows its target without overshoot.
    pub fn smooth_to(&mut self, id: Id, target: f32) -> f32 {
        self.anim(id, target, SMOOTH)
    }

    pub fn smooth(&mut self, id: Id, on: bool) -> f32 {
        self.anim(id, on as u32 as f32, SMOOTH)
    }
}
