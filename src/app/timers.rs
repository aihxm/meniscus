//! Deadlines of the main loop, waited for with one high-resolution timer. Nothing here ticks: when no
//! deadline is set, the process sleeps until Windows has something to say.

use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::{MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, QS_ALLINPUT};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    Clock,
    Stable,
    Tasks,
    Overlap,
    Language,
    CaptureIdle(usize),
    Displays,
    Bars,
    HideTaskbar,
    Save,
    Chord,
    DockHide(usize),
    /// The pointer rests at the top (true) or bottom edge of a monitor.
    Edge(usize, bool),
    PullDownHide,
    /// A second look at the windows after the focus moved.
    Settle,
    DeviceClose,
    /// Windows showed a banner, so its list of notifications has changed.
    Notices,
    Weather,
    /// Bluetooth devices changed. They come in bursts.
    Devices,
    /// The query of the launcher stood still for a moment.
    Files,
    Toasts,
    Memory,
    Trim,
    BarGlass,
    /// See `renderer::warm`.
    Warm,
}

#[derive(Default)]
pub struct Timers {
    list: Vec<(Instant, Due)>,
    /// Put aside while the program sleeps.
    aside: Vec<(Instant, Due)>,
    handle: Option<HANDLE>,
}

impl Timers {
    /// Sets or moves a deadline.
    pub fn set(&mut self, d: Due, ms: u64) {
        self.cancel(d);
        self.list.push((Instant::now() + Duration::from_millis(ms), d));
    }

    /// Sets a deadline unless one is pending already, so a stream of events cannot push it away.
    pub fn ensure(&mut self, d: Due, ms: u64) {
        if !self.list.iter().any(|(_, x)| *x == d) {
            self.set(d, ms);
        }
    }

    pub fn cancel(&mut self, d: Due) {
        self.list.retain(|(_, x)| *x != d);
        self.aside.retain(|(_, x)| *x != d);
    }

    /// Puts aside what nobody would see. Whatever has become due in the meantime fires on return.
    pub fn rest(&mut self, on: bool) {
        if on {
            let needed = |d: &Due| {
                use Due::*;
                matches!(d, Stable | Save | Overlap | Settle | Warm | HideTaskbar)
            };
            self.aside.extend(self.list.extract_if(.., |(_, d)| !needed(d)));
        } else {
            for (t, d) in std::mem::take(&mut self.aside) {
                if !self.list.iter().any(|(_, x)| *x == d) {
                    self.list.push((t, d));
                }
            }
        }
    }

    pub fn next(&self) -> Option<Instant> {
        self.list.iter().map(|(t, _)| *t).min()
    }

    pub fn take_due(&mut self) -> Vec<Due> {
        let now = Instant::now();
        let mut due: Vec<_> = self.list.iter().copied().filter(|(t, _)| *t <= now).collect();
        if due.is_empty() {
            return Vec::new();
        }
        self.list.retain(|(t, _)| *t > now);
        due.sort_by_key(|(t, _)| *t);
        due.into_iter().map(|(_, d)| d).collect()
    }

    /// Blocks until a window message, a WinEvent, or `until`.
    pub fn wait(&mut self, until: Option<Instant>) {
        unsafe {
            let Some(until) = until else {
                MsgWaitForMultipleObjectsEx(None, INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                return;
            };
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            let timer = *self.handle.get_or_insert_with(|| {
                CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)
                    .unwrap_or_default()
            });
            // Negative = relative, in units of 100 ns.
            let due = -(left.as_nanos() as i64 / 100).max(1);
            if timer.is_invalid() || SetWaitableTimer(timer, &due, 0, None, None, false).is_err() {
                MsgWaitForMultipleObjectsEx(None, left.as_millis() as u32 + 1, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                return;
            }
            MsgWaitForMultipleObjectsEx(Some(&[timer]), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}

impl Drop for Timers {
    fn drop(&mut self) {
        if let Some(h) = self.handle.take() {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadlines_fire_in_order_and_once() {
        let mut t = Timers::default();
        t.set(Due::Save, 0);
        t.set(Due::Clock, 60_000);
        t.ensure(Due::Clock, 0);
        t.set(Due::Tasks, 0);
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!(t.take_due(), vec![Due::Save, Due::Tasks]);
        assert!(t.take_due().is_empty());
        assert!(t.next().is_some());
        t.cancel(Due::Clock);
        assert!(t.next().is_none());
    }

    #[test]
    fn at_rest_only_what_is_needed_stays() {
        let mut t = Timers::default();
        t.set(Due::Clock, 0);
        t.set(Due::Save, 0);
        t.rest(true);
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!(t.take_due(), vec![Due::Save]);
        assert!(t.next().is_none());
        t.rest(false);
        assert_eq!(t.take_due(), vec![Due::Clock]);
    }
}
