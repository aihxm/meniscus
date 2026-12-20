# What was tested, and how

All of this happened on one desktop computer: Windows 11 Pro build 26300, Core i5-12400F, Radeon RX 6650 XT, one display 2560 x 1440
at 100 % and 170 Hz. "Works" is only claimed for what stands in the sections before "Not tested".

## Version 2.6

| What | Result |
|---|---|
| `cargo fmt --check`, Clippy with and without `--features tools` and `-D warnings` | Clean |
| `cargo test` | 68 passed, 16 ignored (they need hardware, Windows services or the network) |
| The 124 preview pictures before and after the clean-up, pixel by pixel | Only the clock, live memory figures, the version and one changed default differ |
| Packaged program with its own data folder: start, `--dump`, quit | Desktop visible after 673 ms, ended normally, 143 MB private after 6 s |
| Settings of 2.5 (version 3) | Taken over as version 4, "Recognise games" on |
| `--install` and `--uninstall` in a private profile | Program, licence, shortcut and uninstall entry written; afterwards all of them and the settings folder gone. Without a Start menu folder the first attempt failed; install now creates it |
| Libraries only from System32 | Start, icons of pinned programs and the previews work as before |

Not yet seen in 2.6, because each needs the real screen while nobody uses the computer, and that moment had not come when this was written:

- Gaming Mode recognising a game, putting Meniscus to sleep, and waking it when the game is left or closed, in borderless and exclusive full
  screen. On a hidden second desktop the stand-in game was not recognised, because Windows reports no foreground window there; that test
  says nothing about the real desktop.
- Frame times of Rocket League with 2.6 (see [Benchmarks](BENCHMARKS.md#games)).
- Live glass on the real screen with libraries restricted to System32.
- The "Choose a program" dialogue of **Add a game**.

Not run for 2.6: the 16 ignored tests (they change brightness and Do Not Disturb for a moment), the GitHub workflows and `cargo deny`
(there is no remote repository yet, and installing `cargo-deny` here would have meant a download).

## Version 2.5, on the real screen with real keys

| What | Result |
|---|---|
| Windows key alone | Opens the launcher, Start stays closed. Pressed again, or Esc: closed, and the focus is back |
| Win+Ctrl+Right and Left | Windows changes desktops as always, the launcher stays closed |
| Recording in Capture-Compatible mode (Desktop Duplication as the recorder) | The picture holds the dock, with the coloured window behind it bent in its glass |
| Recording in Live Glass mode | The picture holds the window, without any dock |
| Taskbar | Hidden while Meniscus runs. Back with the old work area after the process was killed |
| Native tray flyout while the taskbar is hidden | Opens with all icons, closes with Esc |
| Borderless full-screen window | Nothing of Meniscus on the screen, no lit pixel among 175,680 samples |
| Do Not Disturb with the mode Silent | On with the mode, off without it, off again after the process was killed in the middle |
| "Answer in Windows" | The Notification Centre of Windows opens |

The Windows key was pressed by a test program, not by a finger. The hook sees both the same way.

## Version 2.5, with the real services and devices of Windows

| What | Result |
|---|---|
| Both kinds of live glass over a moving window, and over one that forbids capture | Content refracted. The forbidden window is replaced by the wallpaper, also when the program forbids it later |
| Helper for Windows Graphics Capture: lost, and parent killed | A successor within two seconds. Nothing stays behind |
| 60 openings of panels in Capture-Compatible mode | Graphics memory stays level |
| Notification permission: card, **Allow**, list | Asked once, kept, list read |
| Silent notifications of a test program | All of them noticed, about one second after they were sent. Dismissed ones disappear from Windows |
| Sliders in the running app: monitor brightness, microphone level and mute | Read back without Meniscus: 40 %, 50 %, level 0.5, muted, not muted. A change by another program shows up |
| Default audio device chosen through `IPolicyConfig` | Accepted and read back, output and input. Only one device of each kind was there, so it was the same one again |
| Brightness of the monitor | 60 to 55 %, confirmed by the monitor after 0.2 s, and back |
| Do Not Disturb | On, read back, off again, and still off 1.5 seconds later |
| A window to another virtual desktop and back | Confirmed by the documented interface |
| Small pictures of all open windows | 45 ms for each |
| Wi-Fi service | Answers that there is no adapter, and the page says so |
| Bluetooth | No paired devices, and the page says so |

## Version 2.5, on a desktop of its own without Explorer

A second desktop inside the same session, invisible to the user, with only Meniscus and test programs on it. This is as close to shell mode as it
gets without signing out.

| What | Result |
|---|---|
| Meniscus as the only shell: wallpaper, dock, launcher, pages | Complete |
| Tray icon of another program: shown, changed, left, double and right click, removed | All of it reaches the program |
| Supervisor: one crash | Meniscus starts again after 15 ms |
| Supervisor: three crashes, quitting, no answer for 60 seconds | Explorer is called each time (only noted, not started, in this test) |
| The `Shell` entry, on a key without a meaning | Written, recognised, removed. The real one was never written |
| Workspace with two programs, one window moved and minimised, the other program closed | Both are back, at the pixel |

## Version 2.5, installing

In a private copy of the user profile: settings of version 2.0 taken over, installed, listed as 2.5.0, removed without a trace. Shell mode refuses a copy
that is not installed.

## On the real screen, version 2.0

Not repeated for 2.5 unless it stands above. The code for it has not changed.

- A normal, a maximised and a borderless full-screen window, and an exclusive Direct3D full-screen program. In both kinds of full screen no window
  of Meniscus was visible. In the borderless one a screenshot of the black window had no lit pixel among 175,680 samples.
- Both edge gestures, and that they do nothing in full screen. Calling the dock and the system bar over a full-screen window by
  shortcut, and the focus returning to it. Eight fast Alt+Tab.
- Choosing a window group, also with its window minimised.

## Without a screen

68 tests run (65 in 2.5) with `cargo test`: presence on several monitors, parts of the desktop that show behind the glass, rotated displays, Wi-Fi profiles and reasons, tray messages,
battery labels, workspaces that match windows by title, calendar, arithmetic, springs, contrast of text on all glass, taking over old settings.

## Not tested

Because the hardware was missing:

- **Wi-Fi**: scanning, connecting, passwords, errors. The computer has no adapter. The page was drawn with example data.
- **Bluetooth devices and their batteries.** Nothing was paired. The page was drawn with example data.
- **A second audio device.** The only other output, a virtual one, is refused by Windows itself.
- **More than one display**, mixed scaling, rotated displays, a display on a second graphics card.
- **A laptop**: battery and the brightness of a built-in panel.
- NVIDIA and Intel graphics, ARM, Windows 11 Home, older builds of Windows 11.

Because it would have disturbed the person at that computer:

- A real sign-in with Meniscus instead of Explorer.
- Notifications from many kinds of apps (chat, mail, store apps), and opening one of these apps from its notification. One test program stood in for them.
- Sleep and resume, signing out, restarting, shutting down, a real restart of Explorer.
- Switching Bluetooth off, pausing music, emptying the bin, "Show only the chosen group".
- A protected film from a streaming service, particular games and particular recording programs. Windows that forbid capture, full-screen
  test programs and Desktop Duplication as a recorder stand in for them.

Because it needs a change in Windows that only the owner should make: package identity, which needs Developer Mode.
