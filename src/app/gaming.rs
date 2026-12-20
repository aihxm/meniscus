//! Gaming Mode, and the one state that says how much Meniscus may do.
//!
//! Everything that draws, captures, listens or asks looks at `App::pace`. A game in front puts the whole
//! program to sleep: no frame, no capture, no timer, no window event apart from the change of the
//! foreground window, and no keyboard hook between the player and the game.

use super::*;
use crate::config::gaming::{Game, Restore, Rules};
use crate::platform::process::{self, Exit};
use std::rc::Rc;

/// The end of full screen, or of a game, has to last this long before anything returns. Games recreate
/// their window, and Alt+Tab takes the keyboard away for a moment.
pub(super) const CONFIRM: Duration = Duration::from_millis(260);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pace {
    /// Nothing is drawn, captured or asked for. The session is locked, the display is off, or a game is
    /// in front.
    Asleep,
    /// Surfaces answer, but nothing moves by itself and no window is captured.
    Still,
    #[default]
    Lively,
}

/// A game that runs.
pub struct Playing {
    pid: u32,
    name: String,
    rules: Rules,
    restore: Restore,
    /// It is in the list of the user, so the shortcuts belong to it as well.
    listed: bool,
    /// It has the keyboard.
    front: bool,
    /// Since when it has not.
    left: Option<Instant>,
    _exit: Option<Exit>,
}

impl App {
    /// The program `pid` in front as a game, if it is one.
    fn recognise(&self, pid: u32) -> Option<Playing> {
        let g = &self.cfg.gaming;
        let by_hand = self.cfg.attention.focus == Focus::Gaming;
        if pid == 0 || self.excused == Some(pid) || !(g.automatic || by_hand) {
            return None;
        }
        let path = tasks::program_path(pid);
        let game = g.find(&path);
        // A program that fills the display counts as well. It may be a film, so its end is the end of full screen.
        let (name, rules, restore) = match game {
            Some(game) if !game.enabled => return None,
            Some(game) => (game.name.clone(), game.rules, game.restore),
            None if self.absorbed() => {
                (path.rsplit('\\').next().unwrap_or_default().to_owned(), g.rules, Restore::Left)
            }
            None => return None,
        };
        let listed = game.is_some();
        Some(Playing { pid, name, rules, restore, listed, front: true, left: None, _exit: None })
    }

    /// Finds out whether a game has the keyboard. Follows every check of the windows.
    pub(super) fn follow_game(&mut self) {
        let pid = tasks::process_of(tasks::foreground());
        let known = self.playing.as_ref().is_some_and(|p| p.pid == pid);
        if pid == std::process::id() {
            // One of our panels lies above the game. It goes on when the panel is closed.
        } else if let Some(mut new) = self.recognise(pid) {
            if known {
                new._exit = self.playing.take().and_then(|p| p._exit);
            } else {
                log::info(format!("{} is in front", new.name));
                new._exit = Exit::of(pid);
            }
            self.playing = Some(new);
        } else if let Some(p) = &mut self.playing {
            if p.front && p.left.get_or_insert_with(Instant::now).elapsed() < CONFIRM {
                self.timers.ensure(Due::Overlap, 280);
                return;
            }
            p.front = false;
            if p.restore == Restore::Left || known {
                self.playing = None;
            }
        }
        self.sys.game = self.playing.as_ref().map(|p| p.name.clone());
        self.follow_focus();
        self.set_pace();
        for i in 0..self.screens.len() {
            self.sync_veil(i);
        }
    }

    /// A program has ended that was a game.
    pub(super) fn game_ended(&mut self, pid: u32) {
        if self.playing.as_ref().is_some_and(|p| p.pid == pid) {
            self.playing = None;
            self.overlap_dirty = true;
        }
    }

    /// During a game this switches the mode off for as long as the game runs, and on again.
    pub(super) fn toggle_gaming(&mut self) {
        self.overlap_dirty = true;
        if let Some(p) = self.playing.take() {
            self.excused = Some(p.pid);
            return;
        }
        if self.excused.take().is_some_and(|p| p == tasks::process_of(tasks::foreground())) {
            return;
        }
        let on = self.cfg.attention.focus != Focus::Gaming;
        self.edit(Rc::new(move |c| c.attention.focus = if on { Focus::Gaming } else { Focus::Off }));
        let (title, body) = if on {
            ("Gaming Mode is on", "Glass and wallpaper rest until you switch it off.")
        } else {
            ("Gaming Mode is off", "Glass and wallpaper are live again.")
        };
        self.toast(glyph::GAME, title, body, None);
    }

    /// The user picked a program for the list.
    pub(super) fn add_game(&mut self, path: String) {
        let file = path.rsplit('\\').next().unwrap_or(&path);
        let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
        let name = self.sys.name_of(&path.to_lowercase()).unwrap_or_else(|| stem.to_owned());
        self.edit(Rc::new(move |c| {
            if c.gaming.find(&path.to_lowercase()).is_none() {
                c.gaming.games.push(Game::new(&name, &path));
            }
        }));
    }

    /// Games ask for silence, otherwise the choice of the user is in force.
    pub(super) fn follow_focus(&mut self) {
        let silent = self.playing.as_ref().is_some_and(|p| p.rules.silent);
        let now = if silent { Focus::Gaming } else { self.cfg.attention.focus };
        if now != self.sys.focus {
            log::debug(format!("focus: {:?} to {now:?}", self.sys.focus));
            self.sys.focus = now;
            self.redraw_bars();
        }
        self.keep_quiet();
    }

    /// No surface of ours may stand on this display by itself.
    pub(super) fn veiled(&self, i: usize) -> bool {
        let game = self.playing.as_ref().is_some_and(|p| p.front && p.rules.hide_everywhere);
        game || self.screens[i].presence == Presence::Fullscreen
    }

    pub(super) fn game_in_front(&self) -> bool {
        self.playing.as_ref().is_some_and(|p| p.front)
    }

    /// The shortcuts belong to the game.
    pub(super) fn gives_way(&self) -> bool {
        self.playing.as_ref().is_some_and(|p| p.front && p.listed && p.rules.hide_everywhere)
    }

    fn pace_wanted(&self) -> Pace {
        if !self.unlocked || !self.screen_on {
            return Pace::Asleep;
        }
        // The user has called something of ours on top of the game.
        let called = || {
            self.screens.iter().any(|s| s.summoned)
                || self.surfaces.iter().any(|s| role(s.kind()) == Role::Panel)
                || self.owns(tasks::foreground())
        };
        match &self.playing {
            Some(p) if p.front && (0..self.screens.len()).all(|i| self.veiled(i)) && !called() => Pace::Asleep,
            Some(p) if p.rules.rest_glass => Pace::Still,
            _ if self.cfg.attention.focus == Focus::Gaming => Pace::Still,
            _ => Pace::Lively,
        }
    }

    pub(super) fn set_pace(&mut self) {
        let now = self.pace_wanted();
        let before = std::mem::replace(&mut self.pace, now);
        if now != before {
            log::info(format!("pace: {before:?} to {now:?}"));
            self.sys.lively = now == Pace::Lively;
            if now < Pace::Lively {
                for i in 0..self.screens.len() {
                    self.stop_capture(i);
                }
            }
            if now == Pace::Asleep {
                self.fall_asleep();
            } else if before == Pace::Asleep {
                self.wake_up();
            }
        }
        let gives_way = self.gives_way();
        if std::mem::replace(&mut self.gave_way, gives_way) != gives_way {
            self.register_shortcuts();
        }
        self.keep_key();
    }

    fn fall_asleep(&mut self) {
        self.timers.rest(true);
        self.hooks.rest(true);
        self.worker.scan(devices::shutdown);
        // Textures of closed panels go back to the driver now, there will be no frame to do it.
        let _ = self.kit.gpu.device.poll(wgpu::PollType::Poll);
        if self.kit.gpu.warm.is_some() {
            self.timers.set(Due::Warm, 20);
        }
        process::step_back(true);
    }

    fn wake_up(&mut self) {
        process::step_back(false);
        self.hooks.rest(false);
        self.hooks.follow(tasks::foreground());
        self.timers.rest(false);
        self.timers.set(Due::Tasks, 0);
        self.worker.scan(devices::watch);
        for s in &mut self.screens {
            s.resume();
        }
        for s in &mut self.surfaces {
            s.dirty = true;
            s.backdrop_dirty = true;
        }
        self.tick_clock();
        self.query_notices();
        for m in std::mem::take(&mut self.missed) {
            self.message(m);
        }
    }
}
