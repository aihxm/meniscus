//! Notifications of other programs, through the documented `UserNotificationListener`.
//!
//! What the listener hands out: program, texts, time, and the right to dismiss. What it keeps to itself:
//! buttons, reply fields and the link behind a click. Opening the program is therefore the most that can
//! be offered for a foreign notification.
//!
//! For a program without package identity Windows does not ask the user before it grants access. So
//! Meniscus asks itself, once, in the Notification Centre, and nothing here is called before the answer
//! is yes. Nothing is ever written to disk.
//!
//! The change event of the listener is reserved for packaged programs. Without identity the log of the
//! notification platform serves as a doorbell: Windows writes an entry for every delivery, also for the
//! silent ones. Only the fact that there is a new entry is used, its text is never read.

use crate::platform::worker::{Message, post};
use std::sync::Mutex;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus as Access,
};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::System::EventLog::*;
use windows::core::{Result, w};

#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    /// Number Windows knows it by.
    pub id: u32,
    /// Application user model id. Empty when Windows does not say.
    pub app_id: String,
    pub app: String,
    pub title: String,
    pub body: String,
    /// When it arrived, in 100 ns since 1601, as Windows counts.
    pub at: i64,
}

static LISTENER: Mutex<Option<UserNotificationListener>> = Mutex::new(None);
static BELL: Mutex<Option<Bell>> = Mutex::new(None);

/// Connects on first use. Fails when the user has switched the access off in the privacy settings.
fn with<T>(f: impl FnOnce(&UserNotificationListener) -> Result<T>) -> Result<T> {
    let mut l = LISTENER.lock().unwrap_or_else(|e| e.into_inner());
    if l.is_none() {
        let new = UserNotificationListener::Current()?;
        if new.GetAccessStatus()? != Access::Allowed && new.RequestAccessAsync()?.join()? != Access::Allowed {
            return Err(windows::core::Error::new(
                windows::Win32::Foundation::E_ACCESSDENIED,
                "no access to notifications",
            ));
        }
        listen(&new);
        *l = Some(new);
    }
    f(l.as_ref().unwrap())
}

// ------------------------------------------------------------------------------------- events

/// Subscription to the log of the notification platform.
struct Bell(EVT_HANDLE);

// SAFETY: the event log accepts its handles from any thread.
unsafe impl Send for Bell {}

impl Drop for Bell {
    fn drop(&mut self) {
        unsafe {
            let _ = EvtClose(self.0);
        }
    }
}

unsafe extern "system" fn rung(action: EVT_SUBSCRIBE_NOTIFY_ACTION, _: *const std::ffi::c_void, _: EVT_HANDLE) -> u32 {
    if action == EvtSubscribeActionDeliver {
        post(Message::NoticesChanged);
    }
    0
}

fn listen(l: &UserNotificationListener) {
    // With package identity there is a proper event.
    let event = l.NotificationChanged(&TypedEventHandler::new(|_, _| {
        post(Message::NoticesChanged);
        Ok(())
    }));
    if event.is_ok() {
        return;
    }
    // 3052: a notification is being delivered.
    let log = w!("Microsoft-Windows-PushNotification-Platform/Operational");
    let wanted = w!("*[System[(EventID=3052)]]");
    let made = unsafe { EvtSubscribe(None, None, log, wanted, None, None, Some(rung), EvtSubscribeToFutureEvents.0) };
    match made {
        Ok(h) => *BELL.lock().unwrap_or_else(|e| e.into_inner()) = Some(Bell(h)),
        // The banner window of Windows still tells about everything that is shown.
        Err(e) => crate::utils::log::warn(format!("notification log: {}", e.message())),
    }
}

// ------------------------------------------------------------------------------------ reading

fn read(n: &UserNotification) -> Result<Notice> {
    let info = n.AppInfo();
    let app = info.as_ref().ok().and_then(|i| i.DisplayInfo().and_then(|d| d.DisplayName()).ok());
    let app_id = info.as_ref().ok().and_then(|i| i.AppUserModelId().ok());
    let binding = n.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?;
    let mut lines = Vec::new();
    for t in binding.GetTextElements()? {
        let t = t.Text()?.to_string();
        if !t.trim().is_empty() {
            lines.push(t.trim().replace(['\r', '\n'], " "));
        }
    }
    let title = if lines.is_empty() { String::new() } else { lines.remove(0) };
    Ok(Notice {
        id: n.Id()?,
        app_id: app_id.map(|s| s.to_string()).unwrap_or_default(),
        app: app.map(|s| s.to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "Windows".into()),
        title,
        body: lines.join(" · "),
        at: n.CreationTime()?.UniversalTime,
    })
}

/// Everything in the notification list of Windows, newest first. `None` when it may not be read.
pub fn query() -> Option<Vec<Notice>> {
    let list = with(|l| l.GetNotificationsAsync(NotificationKinds::Toast)?.join());
    match list {
        Ok(list) => {
            let mut out: Vec<Notice> = list.into_iter().filter_map(|n| read(&n).ok()).collect();
            out.retain(|n| !n.title.is_empty() || !n.body.is_empty());
            out.sort_by_key(|n| std::cmp::Reverse(n.at));
            out.truncate(60);
            Some(out)
        }
        Err(e) => {
            crate::utils::log::warn(format!("notifications of Windows: {}", e.message()));
            shutdown();
            None
        }
    }
}

/// Also takes them out of the notification list of Windows itself.
pub fn remove(ids: &[u32]) {
    let _ = with(|l| {
        for id in ids {
            let _ = l.RemoveNotification(*id);
        }
        Ok(())
    });
}

pub fn shutdown() {
    *BELL.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *LISTENER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

// ------------------------------------------------------------------------------------ history

/// Most messages that are remembered after they left the list of Windows.
pub const HISTORY: usize = 40;

/// Brings the history up to date: what was in the list before and is gone now was read or dismissed
/// somewhere else. Newest first, bounded, and never the same message twice.
pub fn remember(history: &mut Vec<Notice>, before: &[Notice], now: &[Notice]) {
    history.retain(|h| !now.iter().any(|n| n.id == h.id));
    for b in before {
        if !now.iter().any(|n| n.id == b.id) && !history.iter().any(|h| h.id == b.id) {
            history.push(b.clone());
        }
    }
    history.sort_by_key(|n| std::cmp::Reverse(n.at));
    history.truncate(HISTORY);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u32) -> Notice {
        Notice {
            id,
            app_id: String::new(),
            app: "A".into(),
            title: format!("{id}"),
            body: String::new(),
            at: id as i64,
        }
    }

    #[test]
    fn the_history_keeps_what_left_the_list() {
        let mut h = Vec::new();
        remember(&mut h, &[note(1), note(2), note(3)], &[note(3)]);
        assert_eq!(h.iter().map(|n| n.id).collect::<Vec<_>>(), [2, 1]);
        remember(&mut h, &[note(3)], &[]);
        remember(&mut h, &[note(3)], &[note(2)]);
        assert_eq!(h.iter().map(|n| n.id).collect::<Vec<_>>(), [3, 1]);
        let many: Vec<Notice> = (10..200).map(note).collect();
        remember(&mut h, &many, &[]);
        assert_eq!((h.len(), h[0].id), (HISTORY, 199));
    }

    /// Sends silent test notifications and waits for the doorbell. Prints numbers only.
    #[test]
    #[ignore]
    fn a_silent_notification_rings() {
        use std::sync::atomic::{AtomicU32, Ordering};
        use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
        use windows::core::{HSTRING, h};
        unsafe {
            let _ =
                windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        static RINGS: AtomicU32 = AtomicU32::new(0);
        let before = query().expect("access").len();
        println!("{before} in the list, the bell hangs: {}", BELL.lock().unwrap().is_some());
        let id = HSTRING::from(r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe");
        let n = ToastNotificationManager::CreateToastNotifierWithId(&id).unwrap();
        let _ = crate::platform::worker::take();
        for i in 0..3 {
            let x = windows::Data::Xml::Dom::XmlDocument::new().unwrap();
            x.LoadXml(&HSTRING::from(format!(
                "<toast><visual><binding template='ToastGeneric'><text>Meniscus test {i}</text><text>Please ignore</text></binding></visual></toast>"
            )))
            .unwrap();
            let t = ToastNotification::CreateToastNotification(&x).unwrap();
            t.SetTag(&HSTRING::from(i.to_string())).unwrap();
            t.SetGroup(h!("meniscus")).unwrap();
            t.SetSuppressPopup(true).unwrap();
            let start = std::time::Instant::now();
            n.Show(&t).unwrap();
            while start.elapsed().as_secs() < 5 {
                let rang =
                    crate::platform::worker::take().iter().filter(|m| matches!(m, Message::NoticesChanged)).count();
                if rang > 0 {
                    RINGS.fetch_add(1, Ordering::Relaxed);
                    println!("rang after {:?}, {} in the list", start.elapsed(), query().unwrap().len());
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        let mine: Vec<u32> =
            query().unwrap().iter().filter(|n| n.title.starts_with("Meniscus test")).map(|n| n.id).collect();
        assert_eq!((mine.len(), RINGS.load(Ordering::Relaxed)), (3, 3));
        remove(&mine);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(query().unwrap().len(), before);
        shutdown();
    }
}
