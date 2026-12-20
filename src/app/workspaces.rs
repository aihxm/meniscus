//! Named arrangements of windows: keeping, switching, and putting late windows into their places.
//!
//! Windows are moved with the documented calls every program can use, only when the user switches, and
//! asynchronously, so a program that hangs holds nothing up. Programs that run as administrator do not
//! take orders from us, they stay where they are.

use super::*;
use crate::config::workspaces::{self, Place as Spot, Stance, Workspace};
use crate::platform::desks;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_LEFT, VK_LWIN, VK_RIGHT};

/// How long a program may take to show its window.
const PATIENCE: Duration = Duration::from_secs(30);
/// Programs a workspace starts at once at most.
const STARTS: usize = 10;

/// A window that is still missing.
pub(super) struct Awaited {
    spot: Spot,
    until: Instant,
}

impl App {
    fn spots(&self) -> Vec<(isize, Spot)> {
        self.sys
            .tasks
            .windows
            .iter()
            .map(|w| {
                let app = self.sys.app_of(w).id;
                let (rect, stance) = tasks::placement(w.hwnd);
                (w.hwnd, Spot { launch: app.clone(), app: app.to_lowercase(), title: w.title.clone(), rect, stance })
            })
            .collect()
    }

    /// Saves the windows that are open now, as a new workspace or over an old one.
    pub(super) fn keep_workspace(&mut self, at: Option<usize>) {
        self.sys.tasks.refresh();
        let windows: Vec<Spot> = self.spots().into_iter().map(|s| s.1).collect();
        if windows.is_empty() {
            self.toast(glyph::GROUPS, "Nothing to keep", "No windows are open on this desktop.", None);
            return;
        }
        let list = &mut self.sys.workspaces;
        match at.filter(|i| *i < list.len()) {
            Some(i) => list[i].windows = windows,
            None if list.len() >= workspaces::MOST => {
                self.toast(
                    glyph::GROUPS,
                    "There is no room for more",
                    format!("Meniscus keeps {} workspaces.", workspaces::MOST),
                    None,
                );
                return;
            }
            None => {
                let name = workspaces::free_name(list);
                list.push(Workspace { name, windows });
            }
        }
        self.sys.workspace = Some(at.unwrap_or(self.sys.workspaces.len() - 1));
        self.workspaces_changed();
    }

    pub(super) fn rename_workspace(&mut self, i: usize, name: String) {
        let name = name.trim().to_owned();
        if let Some(w) = self.sys.workspaces.get_mut(i).filter(|_| !name.is_empty()) {
            w.name = name;
            self.workspaces_changed();
        }
    }

    pub(super) fn drop_workspace(&mut self, i: usize) {
        if i < self.sys.workspaces.len() {
            self.sys.workspaces.remove(i);
            self.sys.workspace = self.sys.workspace.filter(|w| *w != i).map(|w| if w > i { w - 1 } else { w });
            self.workspaces_changed();
        }
    }

    fn workspaces_changed(&mut self) {
        if let Err(e) = workspaces::save(&self.sys.workspaces) {
            self.toast(glyph::WARNING, "The workspaces were not saved", e, None);
        }
        self.resize(Kind::Groups);
    }

    /// Brings back an arrangement: open windows move, missing programs start, the others make way.
    pub(super) fn switch_workspace(&mut self, i: usize) {
        let Some(w) = self.sys.workspaces.get(i).cloned() else { return };
        self.previous = HWND::default();
        self.close_panels(false);
        self.sys.tasks.refresh();
        let open = self.spots();
        let known: Vec<(String, String)> = open.iter().map(|(_, s)| (s.app.clone(), s.title.clone())).collect();
        let found = workspaces::assign(&w.windows, &known);
        let screens = self.screen_rects();
        self.awaited.clear();
        let mut mine = Vec::new();
        for (spot, at) in w.windows.iter().zip(&found) {
            match at {
                Some(n) => {
                    tasks::put(open[*n].0, workspaces::rescue(spot.rect, &screens), spot.stance);
                    if spot.stance != Stance::Minimised {
                        mine.push(open[*n].0);
                    }
                }
                None => self.awaited.push(Awaited { spot: spot.clone(), until: Instant::now() + PATIENCE }),
            }
        }
        for (n, (h, spot)) in open.iter().enumerate() {
            if !found.contains(&Some(n)) && spot.stance != Stance::Minimised {
                tasks::minimise(*h);
            }
        }
        actions::allow_foreground();
        // The list is in the order the windows were opened. The last one ends up in front.
        mine.reverse();
        tasks::raise(&mine);
        let starts: Vec<String> = self.awaited.iter().take(STARTS).map(|a| a.spot.launch.clone()).collect();
        let (moved, missing) = (found.iter().flatten().count(), starts.len());
        for id in starts {
            self.worker.shell(move || {
                if let Err(e) = apps::launch(&id) {
                    worker::post(Message::Failed("An app of this workspace did not start".into(), e));
                }
            });
        }
        self.sys.workspace = Some(i);
        log::info(format!("workspace {i}: {moved} windows in place, {missing} to start"));
        let body = match missing {
            0 => "All windows are in place.".to_owned(),
            1 => "One app is starting.".to_owned(),
            n => format!("{n} apps are starting."),
        };
        self.toast(glyph::GROUPS, w.name, body, None);
    }

    pub(super) fn next_workspace(&mut self) {
        let n = self.sys.workspaces.len();
        if n == 0 {
            self.toast(
                glyph::GROUPS,
                "No workspaces yet",
                "Open the window groups and keep this desktop.",
                Some(Action::Toggle(Kind::Groups)),
            );
            return;
        }
        self.switch_workspace(self.sys.workspace.map_or(0, |w| (w + 1) % n));
    }

    fn screen_rects(&self) -> Vec<[i32; 4]> {
        self.screens.iter().map(|s| s.mon.work).map(|r| [r.left, r.top, r.right, r.bottom]).collect()
    }

    /// Windows have opened. Those a workspace waits for go where they belong.
    pub(super) fn settle(&mut self, before: &[isize]) {
        self.awaited.retain(|a| a.until > Instant::now());
        if self.awaited.is_empty() {
            return;
        }
        let screens = self.screen_rects();
        for (h, now) in self.spots().into_iter().filter(|(h, _)| !before.contains(h)) {
            let places: Vec<Spot> = self.awaited.iter().map(|a| a.spot.clone()).collect();
            // One window, so the first pair is the only one.
            if let Some(p) = workspaces::assign(&places, &[(now.app, now.title)]).iter().position(Option::is_some) {
                let spot = self.awaited.remove(p).spot;
                tasks::put(h, workspaces::rescue(spot.rect, &screens), spot.stance);
            }
        }
    }

    // ------------------------------------------------------------------------ virtual desktops

    pub(super) fn query_desks(&self) {
        self.worker.call(|| worker::post(Message::Desks(desks::list())));
    }

    /// Goes to another virtual desktop the way the keyboard does.
    pub(super) fn go_to_desk(&mut self, to: windows::core::GUID) {
        let at = |f: &dyn Fn(&desks::Desk) -> bool| self.sys.desks.iter().position(f);
        let (Some(from), Some(to)) = (at(&|d| d.current), at(&|d| d.id == to)) else { return };
        self.previous = HWND::default();
        self.close_panels(false);
        let key = if to > from { VK_RIGHT } else { VK_LEFT };
        for _ in 0..to.abs_diff(from) {
            window::send_chord(&[VK_LWIN, VK_CONTROL, key]);
        }
    }

    pub(super) fn send_to_desk(&mut self, windows: Vec<isize>, to: windows::core::GUID) {
        self.worker.shell(move || {
            if let Err(e) = desks::send(&windows, to) {
                worker::post(Message::Failed("The windows stay on this desktop".into(), e));
            }
        });
    }

    // ------------------------------------------------------------------------------- pictures

    /// Keeps a small picture of every open window, for the time when it is minimised.
    pub(super) fn picture_windows(&self) {
        let open: Vec<isize> =
            self.sys.tasks.windows.iter().filter(|w| !w.minimised).map(|w| w.hwnd).take(groups::PICTURES).collect();
        if open.is_empty() {
            return;
        }
        self.worker.scan(move || {
            let r = capture::stills(&open, |h, px| worker::post(Message::Icon(groups::still_key(h), Some(px))));
            if let Err(e) = r {
                log::debug(format!("pictures of windows: {}", e.message()));
            }
        });
    }
}
