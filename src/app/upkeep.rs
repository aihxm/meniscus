//! What Meniscus holds of Windows while it runs: shortcuts, the Windows key, the tray, the taskbar.

use super::*;

impl App {
    pub(super) fn unregister_shortcuts(&self) {
        for id in 1..=SHORTCUTS {
            unsafe {
                let _ = UnregisterHotKey(Some(self.control), id);
            }
        }
    }

    /// The number of a shortcut is what `Event::Hotkey` brings back.
    pub(super) fn register_shortcuts(&mut self) {
        self.unregister_shortcuts();
        let before = std::mem::take(&mut self.sys.shortcut_errors);
        if self.recording || window::bystander() {
            return;
        }
        let s = &self.cfg.shortcuts;
        let all: [&String; SHORTCUTS as usize] = [
            &s.launcher,
            &s.control_centre,
            &s.settings,
            &s.quit,
            &s.pull_down,
            &s.dock,
            &s.notifications,
            &s.groups,
            &s.workspace,
            &s.gaming,
        ];
        for (id, keys) in (1..).zip(all) {
            if self.gave_way && !matches!(id, HOTKEY_QUIT | HOTKEY_GAMING) {
                continue;
            }
            let ok = window::parse_shortcut(keys)
                .is_some_and(|(m, k)| unsafe { RegisterHotKey(Some(self.control), id, m, k.0 as u32).is_ok() });
            if !ok {
                self.sys.shortcut_errors.push(keys.clone());
            }
        }
        let new = self.sys.shortcut_errors.iter().find(|k| !before.contains(k)).cloned();
        if let Some(keys) = new {
            log::warn(format!("shortcut not available: {}", self.sys.shortcut_errors.join(", ")));
            self.toast(
                glyph::KEYBOARD,
                format!("{keys} is already in use"),
                "Choose another shortcut in the settings.",
                Some(Action::Settings(settings::PAGE_SHORTCUTS)),
            );
        }
    }

    /// The taskbar of Windows makes room for us.
    pub(super) fn takes_taskbar(&self) -> bool {
        self.cfg.replace_taskbar && !self.safe && !self.sys.standalone
    }

    /// Do Not Disturb of Windows follows our modes, when the user asked for that.
    pub(super) fn keep_quiet(&mut self) {
        let a = &self.cfg.attention;
        let wanted = a.silence_windows && self.sys.focus.banners() == Banners::None && !self.safe;
        if std::mem::replace(&mut self.silencing, wanted) != wanted {
            self.worker.call(move || {
                if !wanted {
                    quiet::unsilence();
                } else if let Err(e) = lifecycle::silence_windows() {
                    worker::post(Message::Failed("Windows could not be silenced".into(), e));
                }
                worker::post(Message::QuietChanged);
            });
        }
    }

    /// Listens to the Windows key, as the settings say. Without Explorer somebody has to.
    pub(super) fn keep_key(&mut self) {
        let wanted = (self.cfg.windows_key || self.sys.standalone) && !window::bystander() && !self.game_in_front();
        if !wanted {
            self.win_key = None;
        } else if self.win_key.is_none() {
            match winkey::WinKey::new() {
                Ok(k) => self.win_key = Some(k),
                Err(e) => log::warn(format!("Windows key: {e}")),
            }
        }
    }

    /// Starts or ends our own tray, as the settings say.
    pub(super) fn keep_tray(&mut self) {
        let wanted = (self.cfg.own_tray && !self.safe || self.sys.standalone) && !window::bystander();
        if wanted && self.host.is_none() {
            match tray::Host::new(true) {
                Ok(h) => self.host = Some(h),
                Err(e) => self.toast(glyph::WARNING, "The tray could not be taken over", e, None),
            }
        } else if !wanted {
            self.host = None;
        }
        self.sys.own_tray = self.host.is_some();
        self.sys.tray = tray::items();
    }

    pub(super) fn hide_taskbar(&mut self) {
        if let Err(e) = lifecycle::hide_taskbar() {
            log::error(format!("the taskbar stays visible: {e}"));
            self.toast(glyph::WARNING, "The taskbar stays visible", e, None);
        }
    }
}
