//! Windows Graphics Capture in a process of its own.
//!
//! Every stream of `Windows.Graphics.Capture` leaves one picture of the window in the graphics memory of
//! the process that asked for it, about 15 MB for a large window, no matter how carefully it is closed
//! (measured on build 26300, see the test below). Only the end of the process gives it back. So the streams
//! live in a helper that is started when a window is behind the glass and ends when none is.
//!
//! The two talk in lines of text. The picture itself never leaves the graphics card: the helper draws into
//! a texture that this process has opened as well. A helper whose parent is gone reads the end of its
//! input and ends too.

use super::{Method, News, Pane, Shared, Target, Wish, find, open, texture_size};
use crate::renderer::icons::{IconPixels, SIZE};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Threading::{GetCurrentProcess, INFINITE, WaitForSingleObject};
use windows::core::{Error, Result};

/// The helper ends by itself with this code when it has left too much behind. Its successor takes over.
const WORN: i32 = 9;

fn failed(what: impl std::fmt::Display) -> Error {
    Error::new(E_FAIL, what.to_string())
}

fn line_of(r: &RECT) -> String {
    format!("{} {} {} {}", r.left, r.top, r.right, r.bottom)
}

fn numbers(s: &str) -> Vec<i64> {
    s.split(' ').filter_map(|n| n.parse().ok()).collect()
}

fn rect(n: &[i64]) -> Option<RECT> {
    let [left, top, right, bottom] = *n.first_chunk::<4>()?;
    Some(RECT { left: left as i32, top: top as i32, right: right as i32, bottom: bottom as i32 })
}

/// What the helper has to look at: time between two pictures, rectangles, windows.
fn describe(interval: u64, regions: &[RECT], panes: &[Pane]) -> String {
    let regions: Vec<String> = regions.iter().map(line_of).collect();
    let panes: Vec<String> = panes
        .iter()
        .map(|p| format!("{} {} {} {}", line_of(&p.frame), p.hwnd, p.affinity, p.protected as u8))
        .collect();
    format!("{interval}|{}|{}\n", regions.join(";"), panes.join(";"))
}

fn understand(line: &str) -> Option<(u64, Vec<RECT>, Vec<Pane>)> {
    let mut parts = line.trim_end().split('|');
    let interval = parts.next()?.parse().ok()?;
    let regions = parts.next()?.split(';').filter_map(|s| rect(&numbers(s))).collect();
    let pane = |s: &str| {
        let n = numbers(s);
        Some(Pane {
            frame: rect(&n)?,
            hwnd: *n.get(4)? as isize,
            affinity: *n.get(5)? as u32,
            protected: *n.get(6)? != 0,
        })
    };
    Some((interval, regions, parts.next()?.split(';').filter_map(pane).collect()))
}

// ------------------------------------------------------------------------------------ this side

/// Takes the place of the capture thread: passes wishes on, and news back.
pub(super) fn follow(device: &wgpu::Device, luid: (u32, i32), wish: &Wish, s: &Arc<Shared>) -> Result<()> {
    loop {
        let begun = Instant::now();
        let mut child = start(luid, wish, s)?;
        let worn = serve(&mut child, device, wish, s);
        // Whatever happened, nobody stays behind.
        let _ = child.kill();
        let code = child.wait().ok().and_then(|c| c.code());
        worn?;
        if s.stopped() {
            return Ok(());
        }
        // One that is lost after a while gets a successor. One that cannot even start does not.
        if code != Some(WORN) {
            if begun.elapsed() < Duration::from_secs(5) {
                return Err(failed("the helper process ended"));
            }
            crate::utils::log::warn("the helper process for live glass was lost, another one takes over");
        }
        s.refresh.store(true, Ordering::Release);
        s.nudge();
    }
}

fn start(luid: (u32, i32), wish: &Wish, s: &Shared) -> Result<Child> {
    let exe = std::env::current_exe().map_err(failed)?;
    let args = [
        luid.0.to_string(),
        luid.1.to_string(),
        wish.monitor.to_string(),
        wish.size.0.to_string(),
        wish.size.1.to_string(),
        wish.detail.to_string(),
        s.frame.load(Ordering::Acquire).to_string(),
    ];
    Command::new(exe).arg("--glass").args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(failed)
}

/// Runs until the helper ends or nobody needs it any more.
fn serve(child: &mut Child, device: &wgpu::Device, wish: &Wish, s: &Arc<Shared>) -> Result<()> {
    let (Some(mut to), Some(from)) = (child.stdin.take(), child.stdout.take()) else { return Err(failed("no pipes")) };
    let mut from = BufReader::new(from);
    let mut first = String::new();
    let _ = from.read_line(&mut first);
    let handles = numbers(first.trim_end());
    let [texture, fence] = handles[..] else { return Err(failed(format!("the helper says: {}", first.trim_end()))) };
    let process = HANDLE(child.as_raw_handle() as _);
    let take = |h: i64| unsafe {
        let mut own = HANDLE::default();
        DuplicateHandle(
            process,
            HANDLE(h as _),
            GetCurrentProcess(),
            &mut own,
            0,
            false,
            DUPLICATE_SAME_ACCESS | DUPLICATE_CLOSE_SOURCE,
        )?;
        Ok::<HANDLE, Error>(own)
    };
    let (w, h) = texture_size((wish.size.0 as i32, wish.size.1 as i32), wish.detail);
    let parts = open(device, take(texture)?, take(fence)?, w, h)?;
    *s.parts.lock().unwrap_or_else(|e| e.into_inner()) = Some(parts);

    let ended = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (news, done, monitor) = (s.clone(), ended.clone(), wish.monitor);
    let reader = std::thread::Builder::new()
        .name("meniscus-glass-news".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            for line in from.lines().map_while(|l| l.ok()) {
                if line == "protection" {
                    news.tell(News::Protection);
                } else if let Some((head, parts)) = line.split_once('|')
                    && let [value, delay, windows] = numbers(head)[..]
                {
                    news.stats.windows.store(windows as u32, Ordering::Relaxed);
                    let touched = parts.split(';').filter_map(|p| rect(&numbers(p))).collect();
                    news.tell(News::Frame { monitor, value: value as u64, touched, delay: delay as u64 });
                }
            }
            done.store(true, Ordering::Release);
            news.nudge();
        })
        .map_err(failed)?;

    s.refresh.store(true, Ordering::Release);
    while !s.stopped() && !ended.load(Ordering::Acquire) {
        if s.refresh.swap(false, Ordering::AcqRel) {
            let text = describe(s.interval.load(Ordering::Relaxed), &s.regions(), &s.panes());
            if to.write_all(text.as_bytes()).and_then(|_| to.flush()).is_err() {
                break;
            }
        }
        unsafe { WaitForSingleObject(HANDLE(s.wake as _), INFINITE) };
    }
    // The end of its input is the helper's sign to leave.
    drop(to);
    unsafe { WaitForSingleObject(process, 500) };
    if s.stopped() {
        let _ = child.kill();
    }
    let _ = reader.join();
    Ok(())
}

/// Small pictures of windows, taken by a helper that ends afterwards.
pub fn stills(windows: &[isize], mut each: impl FnMut(isize, IconPixels)) -> Result<()> {
    let exe = std::env::current_exe().map_err(failed)?;
    let ids = windows.iter().map(|h| h.to_string());
    let mut child = Command::new(exe)
        .arg("--stills")
        .args(ids)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    if let Some(mut from) = child.stdout.take() {
        let mut id = [0u8; 8];
        while from.read_exact(&mut id).is_ok() {
            let mut px = vec![0u8; (SIZE * SIZE * 4) as usize];
            if from.read_exact(&mut px).is_err() {
                break;
            }
            each(i64::from_le_bytes(id) as isize, IconPixels::new(px));
        }
    }
    let _ = child.wait();
    Ok(())
}

// ------------------------------------------------------------------------------- in the helper

/// Body of `--glass`. Returns the exit code.
pub fn glass(args: &[String]) -> i32 {
    match draw(args) {
        Ok(true) => WORN,
        Ok(false) => 0,
        Err(e) => {
            println!("{}", e.message());
            1
        }
    }
}

fn draw(args: &[String]) -> Result<bool> {
    let n: Vec<i64> = args.iter().filter_map(|a| a.parse().ok()).collect();
    let detail: f32 = args.get(5).and_then(|a| a.parse().ok()).ok_or_else(|| failed("missing arguments"))?;
    let ([low, high, monitor, w, h, ..], Some(value)) = (&n[..], args.get(6).and_then(|a| a.parse().ok())) else {
        return Err(failed("missing arguments"));
    };
    let wish =
        Wish { monitor: *monitor as isize, size: (*w as u32, *h as u32), method: Method::Windows, fps: 30, detail };
    let s = Shared::new(&wish, true)?;
    let (adapter, _) = find(LUID { LowPart: *low as u32, HighPart: *high as i32 }, wish.monitor)?;
    let mut target = Target::new(&adapter, &wish)?;
    target.value = value;
    let (texture, fence) = target.handles()?;
    println!("{} {}", texture.0 as isize, fence.0 as isize);

    let shared = s.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(|l| l.ok()) {
            let Some((interval, regions, panes)) = understand(&line) else { continue };
            shared.interval.store(interval, Ordering::Relaxed);
            *shared.regions.lock().unwrap_or_else(|e| e.into_inner()) = regions;
            *shared.panes.lock().unwrap_or_else(|e| e.into_inner()) = panes;
            shared.refresh.store(true, Ordering::Release);
            shared.nudge();
        }
        // The parent is gone or has enough. Nothing here needs an orderly end.
        std::process::exit(0);
    });
    super::windows::run(target, &s)
}

/// Body of `--stills`.
pub fn photograph(args: &[String]) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let windows: Vec<isize> = args.iter().filter_map(|a| a.parse().ok()).collect();
    let mut out = std::io::stdout().lock();
    let _ = super::still::stills(&windows, |h, px| {
        let _ = out.write_all(&(h as i64).to_le_bytes()).and_then(|_| out.write_all(&px)).and_then(|_| out.flush());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wishes_survive_the_way_to_the_helper() {
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        let regions = vec![r(0, 1300, 800, 1440), r(-5, 0, 10, 20)];
        let panes = vec![
            Pane { hwnd: 0x1234_5678, frame: r(-8, -8, 2568, 1408), affinity: 0, protected: false },
            Pane { hwnd: 7, frame: r(1, 2, 3, 4), affinity: 17, protected: true },
        ];
        assert_eq!(understand(&describe(33_333, &regions, &panes)), Some((33_333, regions, panes)));
        assert_eq!(understand("100||\n"), Some((100, vec![], vec![])));
        assert_eq!(understand("nonsense"), None);
    }
}
