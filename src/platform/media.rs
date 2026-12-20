//! What is playing, from the same session list the Windows media controls use.

use crate::platform::worker::{Message, post};
use crate::renderer::icons::{IconPixels, SIZE};
use std::sync::Mutex;
use std::time::Instant;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackControls as Controls,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::System::Com::IStream;
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;
use windows::core::Result;

pub const ART_KEY: u64 = crate::utils::hash("media-art");

#[derive(Clone, Debug, PartialEq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub has_art: bool,
    /// Two colours of the cover, for the glass around it.
    pub tones: [[f32; 3]; 2],
    /// Seconds at the moment `read`, and the whole length. Zero when the program does not say.
    pub position: f32,
    pub length: f32,
    pub rate: f32,
    pub read: Instant,
    /// What the program lets others do.
    pub can_skip: bool,
    pub can_return: bool,
    pub can_seek: bool,
}

impl NowPlaying {
    /// Where the track is right now. Programs report it every few seconds, the rest is arithmetic.
    pub fn elapsed(&self) -> f32 {
        let run = if self.playing { self.read.elapsed().as_secs_f32() * self.rate } else { 0.0 };
        (self.position + run).clamp(0.0, self.length.max(0.0))
    }
}

static MANAGER: Mutex<Option<Manager>> = Mutex::new(None);
static WATCHED: Mutex<Option<Session>> = Mutex::new(None);

/// Runs on the worker thread. Subscribes on first use.
fn session() -> Result<Session> {
    let mut m = MANAGER.lock().unwrap_or_else(|e| e.into_inner());
    if m.is_none() {
        let manager = Manager::RequestAsync()?.join()?;
        manager.CurrentSessionChanged(&TypedEventHandler::new(|_, _| {
            post(Message::MediaChanged);
            Ok(())
        }))?;
        *m = Some(manager);
    }
    m.as_ref().unwrap().GetCurrentSession()
}

pub fn query() -> Option<NowPlaying> {
    let s = session().ok()?;
    {
        let mut w = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
        if w.as_ref() != Some(&s) {
            let _ = s.MediaPropertiesChanged(&TypedEventHandler::new(|_, _| {
                post(Message::MediaChanged);
                Ok(())
            }));
            let _ = s.PlaybackInfoChanged(&TypedEventHandler::new(|_, _| {
                post(Message::MediaChanged);
                Ok(())
            }));
            let _ = s.TimelinePropertiesChanged(&TypedEventHandler::new(|_, _| {
                post(Message::TimelineChanged);
                Ok(())
            }));
            *w = Some(s.clone());
        }
    }
    let p = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = p.Title().ok()?.to_string();
    if title.is_empty() {
        return None;
    }
    let art = (|| -> Result<Vec<u8>> {
        let stream = p.Thumbnail()?.OpenReadAsync()?.join()?;
        let com: IStream = unsafe { CreateStreamOverRandomAccessStream(&stream)? };
        crate::utils::image::load_stream_cover(&com, SIZE, SIZE)
    })()
    .ok();
    let has_art = art.is_some();
    let mut tones = [[0.0; 3]; 2];
    if let Some(px) = art {
        let px = IconPixels::new(px);
        tones = tones_of(&px);
        post(Message::Icon(ART_KEY, Some(px)));
    }
    let info = s.GetPlaybackInfo();
    let can = |f: fn(&Controls) -> Result<bool>| {
        info.as_ref().ok().and_then(|i| i.Controls().ok()).and_then(|c| f(&c).ok()).unwrap_or(false)
    };
    let t = timeline(&s);
    Some(NowPlaying {
        title,
        artist: p.Artist().map(|s| s.to_string()).unwrap_or_default(),
        album: p.AlbumTitle().map(|s| s.to_string()).unwrap_or_default(),
        playing: info.as_ref().is_ok_and(|i| i.PlaybackStatus().is_ok_and(|s| s == Status::Playing)),
        has_art,
        tones,
        position: t.0,
        length: t.1,
        rate: info.as_ref().ok().and_then(|i| i.PlaybackRate().ok()).and_then(|r| r.Value().ok()).unwrap_or(1.0) as f32,
        read: Instant::now(),
        can_skip: can(|c| c.IsNextEnabled()),
        can_return: can(|c| c.IsPreviousEnabled()),
        can_seek: can(|c| c.IsPlaybackPositionEnabled()),
    })
}

/// Position and length in seconds. The position is brought up to date from the moment it was reported.
fn timeline(s: &Session) -> (f32, f32) {
    let read = || -> Result<(f32, f32)> {
        let t = s.GetTimelineProperties()?;
        let seconds = |d: i64| d as f32 / 1.0e7;
        let (start, end) = (t.StartTime()?.Duration, t.EndTime()?.Duration);
        let mut at = seconds(t.Position()?.Duration - start);
        let playing = s.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing;
        let age = seconds(crate::platform::calendar::now_ticks() - t.LastUpdatedTime()?.UniversalTime);
        if playing && (0.0..36_000.0).contains(&age) {
            at += age;
        }
        let length = seconds(end - start);
        Ok((at.clamp(0.0, length.max(0.0)), length))
    };
    read().unwrap_or((0.0, 0.0))
}

/// Only the position, much cheaper than reading everything with the cover.
pub fn position() -> Option<(f32, f32)> {
    session().ok().map(|s| timeline(&s))
}

/// Colours of the upper left and the lower right part, lifted so that even a grey cover gives the glass
/// some life without turning garish.
fn tones_of(px: &IconPixels) -> [[f32; 3]; 2] {
    let Some(l) = px.levels.iter().rev().nth(1).filter(|l| l.len() == 16) else { return [[0.0; 3]; 2] };
    let at = |i: usize| -> [f32; 3] { std::array::from_fn(|c| l[i * 4 + c] as f32 / 255.0) };
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] { std::array::from_fn(|c| a[c] + (b[c] - a[c]) * t) };
    let vivid = |c: [f32; 3]| -> [f32; 3] {
        let grey = c[0] * 0.21 + c[1] * 0.72 + c[2] * 0.07;
        std::array::from_fn(|i| (grey + (c[i] - grey) * 1.5).clamp(0.02, 0.92))
    };
    [vivid(mix(at(0), at(1), 0.3)), vivid(mix(at(3), at(2), 0.3))]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Toggle,
    Next,
    Previous,
    /// Seconds from the start.
    Seek(f32),
}

pub fn send(c: Command) {
    let _ = session().and_then(|s| {
        match c {
            Command::Toggle => s.TryTogglePlayPauseAsync(),
            Command::Next => s.TrySkipNextAsync(),
            Command::Previous => s.TrySkipPreviousAsync(),
            Command::Seek(t) => s.TryChangePlaybackPositionAsync((t as f64 * 1.0e7) as i64),
        }?
        .join()
    });
}

/// Releases the WinRT objects before the process ends.
pub fn shutdown() {
    *WATCHED.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *MANAGER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}
