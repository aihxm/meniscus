# Changelog

All notable changes. Versions follow [Semantic Versioning](https://semver.org/) loosely: the minor number grows with new features, the
patch number with fixes only.

## 2.6.0 – unreleased

### Gaming Mode

- One pace for the whole program: `Asleep`, `Still` or `Lively`. Drawing, live glass capture, the moving wallpaper, timers, window event hooks,
  the keyboard hook, global shortcuts and the Bluetooth watchers all follow it.
- While a game is in front Meniscus sleeps: nothing on the screen, no frames, no capture, no timers, no hooks in the path of input, banners
  held back. The process lowers its priority and asks for efficiency mode while it sleeps.
- Games are recognised in exclusive and borderless full screen, and by a list of programs, also in a window. Rocket League is in the list
  from the start.
- Rules per game: hide everything on every display, rest glass and wallpaper, silence banners, and whether glass returns when the game is
  left or only when it closes.
- Ctrl+Alt+Shift+G, a launcher entry and **Settings > Gaming** switch Gaming Mode by hand. Automatic recognition can be switched off without
  any other effect.
- Settings of 2.5 are taken over. "Gaming in full screen: off" becomes "Recognise games: off".

### Performance

- The workaround for the Radeon Anti-Lag driver thread measured its own main thread as well, which could start it without need, and gave up
  after four attempts. It now looks at the other threads only and keeps watching.
- Leftovers that 2.5 kept running behind a game are gone: a location hook on the game's window, the minute tick with its window
  enumeration, device watchers, the keyboard hook and global shortcuts.

### Security

- Libraries are loaded from the Windows folder only, also those the program imports, never from the folder it was started in.
- Programs of Windows (Explorer, Task Manager, `cmd.exe`, `runonce.exe`) are started by their full path.
- The text of a Wi-Fi error was written into a buffer the binding declares as read-only. It now uses a correct declaration.

### Other

- Meniscus is licensed under MIT OR Apache-2.0.
- **Help and support** opens the Discord server, from **Settings > About**, the Meniscus menu and the launcher.
- The log is quieter: details only with `MENISCUS_LOG=debug`. It also rotates while the program runs.
- Uninstall removes pictures written by `--dump` for further displays too.
- Developer commands (`--preview`, `--screenshot`, `--render-wallpaper`, `--render-icon`) exist only in builds with `--features tools`.
- The version is part of the application manifest and of the file properties.
- Code: the application module, the settings window and the launcher are split into smaller files; `rustfmt.toml`, no Clippy warnings,
  safety comments on every delicate `unsafe` block.

## 2.5.0

Advanced Windows integration: Capture-Compatible glass through Windows Graphics Capture in a helper process, notification access with
consent, Wi-Fi and Bluetooth pages, default audio devices, brightness of every display, Do Not Disturb, virtual desktops, workspaces, tray
host, the Windows key for the launcher, and an optional shell mode with a supervisor. See [Limitations](docs/LIMITATIONS.md).

## 2.0.0

Major refinement of the design: stronger glass materials and lighting, the Tide theme, a new dock, system bar, Control Centre, launcher
with grid and calculator, widgets, window groups, and behaviour around maximised and full-screen windows.

## 1.0.0

First version: dock, menu bar, Control Centre, Notification Centre and launcher with liquid glass on wgpu and DirectComposition, recovery of
the taskbar, safe start.
