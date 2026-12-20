//! Springs. Every moving value in the interface is one of these, so interrupted motion keeps its
//! velocity and the frame loop can stop as soon as all of them have settled.

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    stiffness: f32,
    damping: f32,
    /// Length of the way, and the target it was measured for.
    way: f32,
    aim: f32,
}

/// Response time in seconds and damping ratio (1 = no overshoot).
#[derive(Clone, Copy)]
pub struct Motion(pub f32, pub f32);

/// Hover, press, caret: follows at once.
pub const QUICK: Motion = Motion(0.16, 1.0);
/// Colours and fades.
pub const SMOOTH: Motion = Motion(0.28, 1.0);
/// Things the user moved from one place to another: switches, thumbs, selections.
pub const SNAP: Motion = Motion(0.30, 0.86);
/// Surfaces that appear. A trace of overshoot makes them feel like material.
pub const OPEN: Motion = Motion(0.40, 0.80);
/// Surfaces that change their size while they are open.
pub const MORPH: Motion = Motion(0.44, 0.84);
pub const CLOSE: Motion = Motion(0.22, 1.0);
pub const MAGNIFY: Motion = Motion(0.22, 0.88);

impl Spring {
    pub fn new(value: f32, motion: Motion) -> Self {
        let mut s = Self { value, velocity: 0.0, target: value, stiffness: 0.0, damping: 0.0, way: 0.0, aim: value };
        s.set_motion(motion);
        s
    }

    pub fn set_motion(&mut self, m: Motion) {
        let omega = 2.0 * std::f32::consts::PI / m.0;
        self.stiffness = omega * omega;
        self.damping = 2.0 * m.1 * omega;
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
        self.aim = value;
    }

    /// Advances the spring. Returns true while it is still moving.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.aim != self.target {
            self.aim = self.target;
            self.way = (self.target - self.value).abs();
        }
        if self.settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        // Semi-implicit Euler in sub-steps of at most 4 ms stays stable for every preset.
        let steps = (dt / 0.004).ceil().clamp(1.0, 16.0);
        let h = (dt / steps).min(0.004);
        for _ in 0..steps as u32 {
            let a = (self.target - self.value) * self.stiffness - self.velocity * self.damping;
            self.velocity += a * h;
            self.value += self.velocity * h;
        }
        true
    }

    /// At rest for the eye. Some springs count from 0 to 1, others move things across the screen: what
    /// counts as rest is a small part of the way, and never more than a quarter of a pixel.
    pub fn settled(&self) -> bool {
        let near = (self.way * 0.0012).clamp(0.0012, 0.25);
        (self.target - self.value).abs() < near && self.velocity.abs() < near * 16.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Greatest overshoot, time until it stays within one per cent, and time until it stops, for a way.
    fn measure(m: Motion, way: f32) -> (f32, f32, f32) {
        const DT: f32 = 1.0 / 240.0;
        let mut s = Spring::new(0.0, m);
        s.target = way;
        let (mut over, mut near, mut t) = (0.0f32, 0.0, 0.0);
        while s.step(DT) {
            t += DT;
            over = over.max(s.value / way - 1.0);
            if (s.value / way - 1.0).abs() > 0.01 {
                near = t;
            }
            assert!(t < 2.0, "spring must settle");
        }
        (over, near, t)
    }

    #[test]
    fn motion_is_quick_and_hardly_bounces() {
        for (name, m) in [
            ("quick", QUICK),
            ("smooth", SMOOTH),
            ("snap", SNAP),
            ("open", OPEN),
            ("morph", MORPH),
            ("close", CLOSE),
            ("magnify", MAGNIFY),
        ] {
            let (over, near, stop) = measure(m, 1.0);
            println!(
                "{name}: overshoot {:.1} %, there after {:.0} ms, stops after {:.0} ms",
                over * 100.0,
                near * 1000.0,
                stop * 1000.0
            );
            assert!(over < 0.02, "{name} overshoots by {over}");
            assert!(near < 0.45, "{name} takes {near} s");
            assert!(stop < 0.60, "{name} draws for {stop} s");
        }
    }

    #[test]
    fn long_ways_do_not_draw_longer() {
        for m in [SNAP, OPEN, MORPH] {
            let (short, long) = (measure(m, 1.0).2, measure(m, 900.0).2);
            assert!(long < short + 0.15, "{short} s against {long} s");
        }
    }

    #[test]
    fn spring_reaches_target_and_stops() {
        for m in [QUICK, SMOOTH, SNAP, OPEN, MORPH, CLOSE, MAGNIFY] {
            let mut s = Spring::new(0.0, m);
            s.target = 1.0;
            let mut frames = 0;
            while s.step(1.0 / 60.0) {
                frames += 1;
                assert!(frames < 120, "spring must settle within two seconds");
                assert!(s.value < 1.25, "overshoot stays restrained");
            }
            assert_eq!(s.value, 1.0);
        }
    }

    #[test]
    fn long_frame_does_not_explode() {
        let mut s = Spring::new(0.0, QUICK);
        s.target = 1.0;
        s.step(5.0);
        assert!(s.value.is_finite() && s.value.abs() < 3.0);
    }
}
