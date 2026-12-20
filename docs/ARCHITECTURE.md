# Architecture

One Rust process, one GPU device, several small windows, and two tiny helpers of the same program that exist for a reason each.
No web runtime, no injected code.

## Rendering route

| Option | Verdict |
|---|---|
| `Windows.UI.Composition` host backdrop brush | Live and cheap, but only fixed effects. No displacement, so no refraction. Rejected for glass. |
| One full-screen overlay | Simple, but costs a full-size swap chain per monitor and blocks independent flip for games. Rejected. |
| Direct3D 11 only | Smallest footprint, but drops WGSL and the requested wgpu / D3D12 route. Rejected. |
| **wgpu on D3D12, one DirectComposition visual per component** | Chosen. Per-pixel alpha, small swap chains, WGSL shaders. |

### Where the glass gets its background from

Windows gives an application no API for "the pixels behind my window" as a shader input. Three honest sources:

1. **Wallpaper.** Meniscus renders (or decodes) the wallpaper itself, so the full-resolution texture is already on
   the GPU. Used whenever nothing but the desktop is behind a surface. Costs nothing at idle.
2. **The desktop** (Live Glass mode). DXGI Desktop Duplication delivers what the compositor put on the screen. Our windows are excluded with
   `WDA_EXCLUDEFROMCAPTURE`, or the glass would see itself. So recorders do not see them either.
3. **The windows** (Capture-Compatible mode). Windows Graphics Capture delivers each window behind the glass on its own, and Meniscus lays
   them over each other where they stand on the screen. Our own windows are simply not among them, nothing has to be excluded, and
   every recorder sees the glass.

The app chooses per monitor, starts a capture when a window comes behind a surface, and ends it 1.5 seconds after the last one has left. When
the second source is refused, for a display on another graphics card, the third one takes over.

What both captures have in common:

- Pixels stay on the graphics card: Direct3D 11 draws into a texture that Direct3D 12 has opened as well, and a shared fence orders the two.
- Windows reports which rectangles changed. Only their overlap with the areas behind our glass is copied, and a frame that changed elsewhere
  costs nothing.
- The resolution can be halved, which costs a quarter. "Automatic" keeps one pixel for each logical one: everything at 100 %, half at 200 %,
  where the blur hides the difference.
- A window that forbids capture leaves a hole, and the renderer fills it with the wallpaper. The program is asked again once a second, because
  Windows tells nobody when it changes its mind.
- Windows that lie completely under others are not captured.

### Why the third source has a process of its own

Every stream of Windows Graphics Capture leaves one picture of its window in the graphics memory of the process, 15 MB for a large one,
however it is closed. Found while measuring: 20 openings of the Control Centre took 300 MB. A test with a single window showed that neither the order of closing nor
trimming nor the end of the Direct3D device gives it back, only the end of the process does. `capture/helper.rs` therefore starts
`meniscus.exe --glass`, tells it through a pipe what to look at, and reads which rectangles are new. The texture and the fence are shared,
no pixel goes through the pipe. The helper ends with the capture, with its parent, or when it has left 300 MB behind, and then a successor takes
over without a gap in the glass. The small pictures of minimised windows come from such a helper too (`--stills`).

### Frame

```
wallpaper or shared capture texture
        | region under the surface + padding
        v
backdrop pyramid (13-tap downsample chain, mips)      blur.wgsl       only when the backdrop changed
        v
one instanced draw: shadow, glass, shapes, text, icons ui.wgsl, glass.wgsl, distortion.wgsl, lighting.wgsl
        v
DirectComposition swap chain (premultiplied alpha)
```

Any blur radius is one lookup into the pyramid with a bicubic filter, so every material shares one blur.

### What the glass shader computes

One function shades every glass surface. The height of the surface follows a rounded profile at the rim, and liquid
glass adds slow waves. Everything else follows from the slope of that surface:

1. Transmission: the ray is bent by Snell's law through the thickness of the slab, red and blue by different amounts.
2. Scattering: a second, much softer lookup is mixed in, so bright things behind the glass bloom inside it.
3. Body colour, thinner towards the rim. Glass that carries text gains body where the background would fight with the text.
4. Surroundings mirrored at flat angles (Fresnel), taken from the colours next to that side of the rim.
5. Lights: a soft box from the top left, a thin rim, the returned glow on the far side, and the pointer.

There are no full-screen passes. A surface is as large as its component, and a pass runs only when something in it changed.

## Windows

Each surface is a pair: a click-through visual window that holds the swap chain, and an invisible
input window with no redirection surface that covers only the interactive area. Shadows, labels and
magnified icons can therefore overflow without stealing clicks from other applications.

### Who owns a monitor

`platform/presence.rs` looks at the windows of each monitor from front to back and says *free*, *obstructed* or
*full screen*. A program is full screen when it fills the monitor without a frame, or when Windows itself reports an
exclusive Direct3D mode (`SHQueryUserNotificationState`). Version 1 asked only for the window with the focus, and
did not count maximised windows at all. That is why its dock lay over other programs.

The check runs when something happened: focus, move, show and hide events of windows, and the full-screen notice that
Windows sends to app bars. The end of full screen has to last 260 ms before anything returns, so games that recreate
their window and fast Alt+Tab do not flash the dock. A surface that steps aside is hidden, not transparent: the
compositor has nothing left to consider.

Nothing is drawn for a surface that cannot be seen, and nothing is captured for it.

The edge gestures use strips one pixel high that only receive the pointer. They are gone in full screen.

## Event model

The main thread blocks in `MsgWaitForMultipleObjectsEx`. It wakes for input, shell and WinEvent
notifications, Core Audio and WinRT callbacks, a once-a-minute clock timer, or new capture frames.
The frame loop runs only while a spring is moving. A component that shows time or progress says when it wants its next
frame, and gets none while it cannot be seen. Slow calls (icon extraction, DDC/CI, WinRT queries,
starting programs) run on three worker threads that sleep on their channels.

## Modules

| Folder | Task |
|---|---|
| `renderer` | Device, pipelines, `Painter` (draws a surface into any texture), `GpuSurface` (swap chain), text, icons, springs |
| `themes`, `renderer/materials.rs` | Design tokens and glass materials of both themes |
| `ui` | Immediate-mode input, focus, animation state and shared controls |
| `components` | Dock, system bar, menu bar, launcher (`launcher/`, search in `search.rs`), Control Centre with its pages (`pages.rs`), Notification Centre, widgets, window groups and workspaces, device panel, menus, notices, settings (`settings/`, one file per group of pages). No system calls here |
| `app` | Event loop (`mod.rs`, `events.rs`), messages of the workers (`messages.rs`), opening and closing panels (`panels.rs`), banners, timers and the minute tick (`upkeep.rs`). `actions.rs` holds every side effect, `presence.rs` keeps surfaces out of the way, `gaming.rs` holds the pace and Gaming Mode, `workspaces.rs` puts windows back |
| `platform` | Everything that talks to Windows, one file for each subject, see below |
| `config` | Settings and workspaces: reading, writing, taking over old versions |
| `lifecycle.rs` | Recovery, safe start, single instance, install and removal |
| `shell_mode.rs` | Meniscus instead of Explorer, with its supervisor |
| `tools.rs`, `app/preview.rs` | Off-screen pictures through the same drawing code, screenshots, icon. Only with `--features tools` |

A composition swap chain needs a `Commit` after every (re)configuration, not only after its creation. Without
it the compositor keeps showing the old, empty buffers.

### A driver that does not rest

With Radeon Anti-Lag switched on, AMD's Direct3D 12 driver times every submission in a thread of its own, using a ring of
256 fences. A fence that has never been used cannot be waited for, and the driver polls with `Sleep(0)` until the next
submission: 100 % of a core in a program that draws a few frames and rests. With AMD graphics, `renderer/warm.rs` measures
the processor time of the process after a new surface has appeared and once a minute. When a core is busy although nothing
moves, it fills the ring with 256 tiny submissions (about 10 ms). From then on the driver blocks properly. Found by
sampling the thread's stack and reading its loop.

## Pace

One value says how much Meniscus may do, and every part follows it:

| Pace | When | What runs |
|---|---|---|
| `Lively` | Normally | Everything: live glass, moving wallpaper, animations |
| `Still` | Gaming Mode by hand, or a game that is not in front but asks to rest the glass | Surfaces answer, but nothing moves by itself and nothing is captured |
| `Asleep` | A game in front, the session locked, the display off | No frame, no capture, no timer, no window event hook except the one for the foreground window, no keyboard hook, no device watcher, and for listed games that hide everything no global shortcuts. The process lowers its priority, asks for efficiency mode and low memory priority |

`app/gaming.rs` decides the pace from the foreground window. A program counts as a game when it is in the user's list (also in a window),
or, with automatic recognition, when it fills a display in exclusive or borderless full screen. The end of a game has to last 260 ms
before anything returns, because games recreate their windows and Alt+Tab takes the keyboard away for a moment. The end of a listed game is
reported by Windows through a wait on its process handle (`RegisterWaitForSingleObject` with `SYNCHRONIZE` access, which anti-cheat software
grants), not by polling. Nothing is injected into a game and none of its memory is read.

Events that arrive while asleep are kept and handled on waking, so no notification, device change or setting is lost.

## What talks to Windows

| File in `platform` | Interface |
|---|---|
| `capture/desktop.rs` | DXGI Desktop Duplication |
| `capture/windows.rs`, `still.rs`, `helper.rs` | Windows Graphics Capture, in the helper process |
| `notices.rs` | `UserNotificationListener`. Its change event is only for packaged apps. Without identity the event log of the notification platform serves as a doorbell: a new entry means a new notification, its text is never read |
| `identity.rs` | A package with an external location (`PackageManager`), for those who have Developer Mode |
| `wifi.rs` | Native Wi-Fi API with its notifications. A typed password lives in one buffer that is wiped, goes into a profile for this user, and Windows encrypts it. Stored passwords are never asked for |
| `audio.rs`, `policy.rs` | Core Audio: devices, volume and mute of both directions, change events. `policy.rs` is the only place that knows `IPolicyConfig` |
| `brightness.rs` | WMI and the older device interface for built-in panels, High-Level Monitor Configuration and DDC/CI for others |
| `devices.rs` | `DeviceWatcher` for classic and LE Bluetooth, GATT Battery Service with change events, the battery value Windows keeps |
| `quiet.rs` | `FocusSessionManager` (documented, read only) and Do Not Disturb |
| `process.rs` | The end of a game (`RegisterWaitForSingleObject`), and stepping back: priority, EcoQoS, memory priority |
| `desks.rs` | `IVirtualDesktopManager`, the list in the registry, Ctrl+Win+arrow to switch, a helper process (`--move-to-desktop`) to move |
| `tray.rs` | UI Automation for the native overflow, and the optional tray host |
| `winkey.rs` | A low-level keyboard hook on its own thread, only while the Windows key opens the launcher |
| `thumbs.rs` | DWM thumbnails, drawn by the compositor. Meniscus never sees the pixels |
| `calendar.rs`, `media.rs`, `files.rs`, `weather.rs` | `AppointmentStore`; `GlobalSystemMediaTransportControlsSessionManager`; the index of Windows Search over OLE DB; open-meteo.com over WinHTTP, at most every 20 minutes and only while the widget is looked at |

Nothing polls in the background. Devices, networks, audio, notifications, focus, power and displays report changes by themselves. The exceptions
run only while the thing is on the screen: brightness when the Control Centre opens, system load while its widget is visible, the capture permission of a window while
it is behind the glass.

Undocumented interfaces, their risks and what happens when they change are listed in [LIMITATIONS.md](LIMITATIONS.md#undocumented-interfaces).

## Type

`renderer/typeface.rs` looks for San Francisco first (installed by the user, never shipped), then takes Inter, which is part of the program, then Segoe UI
Variable. All text uses one scale of ten sizes; a size outside of it does not pass the debug build. Line heights are set by size: 1.31 times up to 15 px, 1.2 times from
19 px on. Letter spacing follows Apple's published table for San Francisco and a curve for Inter that comes close to it. Inter's optical size axis is used, so small text stays open
and large text gets tighter. Numbers that change in place have figures of equal width. Text is centred by the height of its capitals, not by its line box.

## Safety

The only thing Meniscus changes by itself is the taskbar: its auto-hide flag and its visibility. The original flag
is written to `restore.toml` first. It is put back on exit, from the panic hook, and by a small guard process that
does nothing but wait for the main process to end, so "End task" in Task Manager returns the normal desktop too.
Should all of that fail, the next start or `--restore` does it.

Libraries are loaded from System32 only (`SetDefaultDllDirectories` and `/DEPENDENTLOADFLAG`), and programs of Windows are started by
their full path, so nothing next to a downloaded copy of Meniscus can take their place.

The wallpaper set in Windows is never touched. Meniscus draws its own in a window between the wallpaper and the
desktop icons, and that window ends with the process.

Volume, devices, brightness, radios, networks and the Windows app mode change only when the user operates their control, and the
result is read back from Windows before it is shown. Do Not Disturb is switched only with the option for it, and the guard takes it back after
a crash. Shell mode has a supervisor of its own, see [RECOVERY.md](RECOVERY.md).

## Test switches

| Switch | Effect |
|---|---|
| `--safe` | Native taskbar stays, wallpaper glass only |
| `--standalone` | Behaves as if there were no Explorer. `--shell` adds the supervisor |
| `--shell-mode on`, `off`, `status` | Shell mode for this account |
| `--bystander` | No focus, no reserved space, no global shortcuts |
| `--unseen` | As above, and the compositor does not show the windows |
| `--dump` | Picture and counters of the running instance |
| `--crash` | Makes the running instance panic, to try out the recovery |
| `--preview <folder>` | Renders every component off-screen. Only with `--features tools` |
| `--screenshot <x> <y> <w> <h> <file>` | Part of the screen as the compositor shows it. Only with `--features tools` |

## Performance budgets

| Metric | Budget |
|---|---|
| Private working set, idle | 215 MB hard limit, 120 MB target |
| CPU, idle | below 0.1 % of the machine |
| GPU, idle, static wallpaper | no frames presented |
| Launcher shortcut to first frame | below 50 ms |
| Start to visible dock | below 1 s |
| Growth after 50 panel open/close cycles | below 5 MB |

Results, including the one budget that was missed, are in [BENCHMARKS.md](BENCHMARKS.md).
