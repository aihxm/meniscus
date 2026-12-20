//! What Meniscus itself has to say.

use super::*;

impl App {
    /// An answer to something the user has just done. Shown in every focus mode.
    pub(super) fn toast(
        &mut self,
        symbol: &'static str,
        title: impl Into<String>,
        body: impl Into<String>,
        action: Option<Action>,
    ) {
        self.say(Weight::Asked, symbol, title, body, action);
    }

    pub(super) fn say(
        &mut self,
        weight: Weight,
        symbol: &'static str,
        title: impl Into<String>,
        body: impl Into<String>,
        action: Option<Action>,
    ) {
        self.say_with(weight, symbol, title, body, action, Vec::new());
    }

    /// Every message goes to the Notification Centre. The focus mode and full-screen programs decide
    /// whether it also gets a banner.
    pub(super) fn say_with(
        &mut self,
        weight: Weight,
        symbol: &'static str,
        title: impl Into<String>,
        body: impl Into<String>,
        action: Option<Action>,
        buttons: Vec<(String, Action)>,
    ) {
        self.next_message += 1;
        let m = centre::Message {
            id: self.next_message,
            symbol,
            title: title.into(),
            body: body.into(),
            at: calendar::now_ticks(),
            action,
            buttons,
        };
        let list = &mut self.sys.messages;
        list.retain(|o| o.title != m.title);
        list.insert(0, m.clone());
        list.truncate(30);
        self.redraw_bars();

        let allowed = match weight {
            Weight::Asked => true,
            Weight::Important => self.sys.focus.banners() >= Banners::Important,
            Weight::Casual => self.sys.focus.banners() == Banners::All,
        };
        let Some(screen) = self.quiet_screen().filter(|_| allowed) else { return };
        if let Some(s) = self.find(Kind::Toast)
            && let Component::Toast(st) = &mut s.comp
        {
            st.push(&m);
            s.dirty = true;
        } else {
            let mut st = notifications::State::default();
            st.push(&m);
            self.open(screen, Component::Toast(st), None, false);
        }
        self.timers.set(Due::Toasts, 1000);
    }
}
