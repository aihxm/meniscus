<p align="center"><img src="assets/meniscus.png" width="128" height="128" alt="Meniscus logo"></p>

<h1 align="center">Meniscus</h1>

A liquid glass desktop for Windows 11, written in Rust: a dock, a system bar, a Control Centre, a Notification Centre and a launcher,
drawn with real refraction on the GPU. One process, no web runtime, no administrator rights, nothing patched or injected.

**Help and support:** [Meniscus on Discord](https://discord.gg/dhN5KAsaSe)

![The desktop with the dock, Obsidian](docs/images/obsidian-desktop.jpg)

| Obsidian | Tide |
|---|---|
| ![System bar with its panel, Obsidian](docs/images/obsidian-pulldown.jpg) | ![System bar with its panel, Tide](docs/images/tide-pulldown.jpg) |
| ![Notification Centre, Obsidian](docs/images/obsidian-centre.jpg) | ![Launcher, Tide](docs/images/tide-launcher.jpg) |
| ![Control Centre, Obsidian](docs/images/obsidian-control.jpg) | ![Control Centre, Tide, light glass](docs/images/tide-light-control.jpg) |
| ![Dock, Obsidian](docs/images/obsidian-dock-hover.jpg) | ![Device panel, Tide](docs/images/tide-device.jpg) |
| ![Launcher start page, Obsidian](docs/images/obsidian-launcher.jpg) | ![The desktop, Tide](docs/images/tide-desktop.jpg) |
| ![Window groups and workspaces, Obsidian](docs/images/obsidian-groups.jpg) | ![Window groups and workspaces, Tide, light glass](docs/images/tide-light-groups.jpg) |
| ![Wi-Fi page, Obsidian](docs/images/obsidian-page-wifi.jpg) | ![Sound page, Tide](docs/images/tide-page-sound.jpg) |
| ![Gaming settings, Obsidian](docs/images/obsidian-gaming.jpg) | ![Gaming settings, Tide, light glass](docs/images/tide-light-gaming.jpg) |

The pictures are rendered by the app itself (`--preview`, a developer command) with example devices, networks, messages and music.

## Features

- **Dock**: pinned and running applications with their real icons, running marks, magnification, menus, recycle bin and clock. It stands
  on a free desktop, slides away when a window needs its place, and is gone completely while a full-screen program is in front. Each
  monitor decides for itself.
- **System bar**: comes down from the upper edge and opens into a panel with calendar, network, Bluetooth, focus, brightness, volume and
  outputs, music, notifications, settings and power. An always visible menu bar is optional.
- **Notification Centre**: the notifications Windows holds, grouped by program, after you have allowed it once. Dismissing them here
  removes them from Windows too. Below them the widgets.
- **Widgets**: clock, calendar with your appointments, music, weather, batteries and system load, in any order, also on the desktop.
- **Launcher** (Spotlight-style): applications in a grid, search in applications, files from the Windows index, recent documents, settings
  pages, system commands, sums ("12*(3+4.5)"), units ("72 f in c") and web search.
- **Control Centre**: radios, focus, brightness of every display, volume and music, with pages for Wi-Fi networks, Bluetooth devices and
  their batteries, sound devices and the tray.
- **Window groups and workspaces**: live miniatures of all windows by program; named sets of windows that come back where they were.
- **Focus**: Silent, Work, Personal and Gaming decide what may appear, and can silence Windows as well.
- **Gaming Mode**: see below.
- **Two themes**, Obsidian (dark silver) and Tide (blue and teal), each with dark and light glass, and procedural wallpapers that can move
  slowly, or your own Windows wallpaper.

## Technical highlights

- wgpu on Direct3D 12, one small DirectComposition swap chain per component, WGSL shaders for blur, refraction, lighting and the wallpaper.
- Three sources for what lies behind the glass: the wallpaper, DXGI Desktop Duplication (Live Glass), or Windows Graphics Capture of the
  windows one by one (Capture-Compatible), chosen per monitor and running only while something is behind a surface.
- Event-driven: the main thread sleeps in `MsgWaitForMultipleObjectsEx`, frames are drawn only while something moves, and nothing polls
  in the background.
- One pace for the whole program (`Asleep`, `Still`, `Lively`) that every part follows: drawing, capture, timers, hooks and device watchers.
- Recovery without the user's help: a guard process restores the taskbar if Meniscus ends unexpectedly, and failed starts lead to a safe start.

More in [Architecture](docs/ARCHITECTURE.md).

## Supported Windows versions

| | |
|---|---|
| Windows 11, x64 | Supported. Tested on Windows 11 Pro build 26300 only |
| Older Windows 11 builds, Home edition | Expected to work, not tested |
| Windows 10, ARM64 | Not supported |

## Requirements

- A graphics card with Direct3D 12 and a current driver. Tested with AMD Radeon; NVIDIA and Intel are untested.
- About 220 MB of memory and 150 MB of graphics memory at rest. See [Benchmarks](docs/BENCHMARKS.md).
- No administrator rights, no runtime to install.

## Installation

1. Download `Meniscus-<version>-x64.zip` from the release and check it against `SHA256SUMS.txt` if you like:

   ```powershell
   Get-FileHash .\Meniscus-2.6.0-x64.zip -Algorithm SHA256
   ```

2. Unpack it and start `Meniscus.exe`. It runs from where it is.
3. To install it for your user, open **Settings > Startup and data > Install**, or run `Meniscus.exe --install`. This copies the program
   to `%LOCALAPPDATA%\Programs\Meniscus`, adds a Start menu entry and an entry in **Settings > Apps > Installed apps** of Windows.

Windows SmartScreen may warn about a program it does not know yet, because the release is not signed with a code signing certificate.

To remove it, use **Installed apps** in Windows, **Settings > Startup and data > Uninstall** in Meniscus, or `Meniscus.exe --uninstall`.
Removal deletes the program, the shortcut, the startup entry and the settings folder `%APPDATA%\Meniscus`. The Windows taskbar and desktop
stay as they are.

Why there is no MSIX package yet: see [Packaging](docs/PACKAGING.md).

## Configuration

Everything can be set in **Settings** (Ctrl+Alt+S, or start `Meniscus.exe` a second time). The settings live in `%APPDATA%\Meniscus\config.toml`,
with the last good version as `config.bak`. Settings of versions 1, 2 and 2.5 are taken over.

On the first start Meniscus takes over the pins of your taskbar and hides the taskbar itself. To try it without that, start it with `--safe`,
or switch off **Settings > Desktop and search > Hide the Windows taskbar**.

| Shortcut | Action |
|---|---|
| Alt+Space | Launcher |
| Ctrl+Alt+B | System bar with its panel |
| Ctrl+Alt+N | Notification Centre |
| Ctrl+Alt+C | Control Centre |
| Ctrl+Alt+G | Window groups, desktops and workspaces |
| Ctrl+Alt+W | Next workspace |
| Ctrl+Alt+D | Calls the dock, also over a full-screen program |
| Ctrl+Alt+Shift+G | Gaming Mode on or off |
| Ctrl+Alt+S | Settings |
| **Ctrl+Alt+Shift+Q** | **Quit and restore Windows** |

All of them can be changed in **Settings > Shortcuts**. If you like, the Windows key opens the launcher instead of the Start menu
(**Settings > Windows**).

## Gaming Mode

Meniscus is an external program. It never injects code into a game, hooks its rendering, reads or writes its memory, or touches anti-cheat
software. It only looks at which window has the keyboard and which program it belongs to.

When a game is in front, Meniscus goes to sleep:

- nothing of it is on the screen, and nothing is drawn or presented;
- live glass capture stops, the moving wallpaper and all animations stop;
- timers, window event hooks, the keyboard hook and the Bluetooth watchers are switched off, so Meniscus has no code in the path of your input;
- banners wait in the Notification Centre;
- the process lowers its own priority and asks Windows for efficiency mode while it sleeps.

**What counts as a game.** With **Recognise games** on, every program that fills a display, in exclusive or borderless full screen, and every
program in your list, also in a window. Rocket League is in the list from the start. **Add a game** adds a running program or any `.exe`.

**Per game.** Each entry has its own rules: hide everything on every display (and leave all shortcuts to the game), rest the glass and
wallpaper, silence banners, and whether glass and banners return when you leave the game or only when it closes. The dock returns as soon as
another window has the keyboard. **Other games** holds the rules for programs that are not in the list.

**By hand.** Ctrl+Alt+Shift+G, the launcher entry "Gaming Mode", or the switch in **Settings > Gaming**. Pressed while a recognised game is in
front, the shortcut leaves that game alone until it ends. A game whose rules hide everything keeps all shortcuts for itself, including this one.

Switching **Recognise games** off keeps every other part of the desktop as it is.

## Performance

At rest Meniscus uses no measurable processor time and presents no frames. Measurements with Rocket League are in
[Benchmarks](docs/BENCHMARKS.md#games). They are the results of one computer; please do not read them as a promise for yours.

## Troubleshooting

| Situation | What to do |
|---|---|
| The taskbar does not come back | Run `Meniscus.exe --restore`. A crash is handled by the guard process by itself |
| Meniscus crashes at every start | After two failed starts the next one is a safe start. `--safe` forces it |
| A game stutters with Meniscus running | Check that **Settings > Gaming > Recognise games** is on, or add the game to the list. Recorders and overlays such as Discord Clips or the Xbox Game Bar have a cost of their own |
| Notifications do not appear | Allow access when the Notification Centre asks for it |
| The glass looks flat over windows | **Settings > Glass and speed**: Live Glass or Capture-Compatible |
| Anything else | Open the log in **Settings > About > Log file** and bring it to [Discord](https://discord.gg/dhN5KAsaSe) |

`MENISCUS_LOG=debug` in the environment adds detail to the log. More in [Installing and going back](docs/RECOVERY.md).

## Privacy

Meniscus uses the network for one thing: the weather widget, and only after you have named a place. Then the name, and later its
coordinates, go to [open-meteo.com](https://open-meteo.com). Notifications, files, appointments and music titles stay on the computer and
are never written to the log. Notifications are read only after you have said yes. A Wi-Fi password you type goes to Windows and is wiped;
saved ones are never read.

## Known limitations

- Wi-Fi, Bluetooth devices, several displays and laptops were not tested on real hardware. See [Tests](docs/TESTS.md#not-tested).
- Windows does not allow Desktop Duplication of a display on another graphics card; such displays use the second capture method.
- Three features rely on undocumented but long-stable interfaces of Windows (default audio device, Do Not Disturb, moving windows between
  virtual desktops). Each one is isolated and fails gracefully. See [Limitations](docs/LIMITATIONS.md).
- The release is not code-signed.

## Building

Rust 1.100 or later with the MSVC toolchain and the Windows 11 SDK.

```powershell
cargo build --release
```

```powershell
cargo test
```

```powershell
.\scripts\package.ps1
```

The last one builds the release and writes the zip, the checksums and the third-party notices to `dist\<version>`. Sixteen more tests talk to
real hardware, to Windows or to the weather service and run with `cargo test -- --ignored`. Developer commands such as `--preview` exist only
in builds with `--features tools`.

## Contributing and support

- [Contributing](CONTRIBUTING.md)
- [Support](SUPPORT.md), and the [Discord server](https://discord.gg/dhN5KAsaSe)
- [Security](SECURITY.md)
- [Changelog](CHANGELOG.md)

## Licence

Meniscus is licensed under either of

- [Apache License, Version 2.0](LICENSE-APACHE)
- [MIT License](LICENSE-MIT)

at your option. The bundled typeface Inter is licensed under the [SIL Open Font Licence](assets/fonts/Inter-LICENSE.txt). Third-party crates are listed
in [the audit](docs/AUDIT.md#dependencies-and-licences).

## Typeface

San Francisco is used when you have installed it yourself; it is never shipped. Otherwise the interface is set in
[Inter](https://rsms.me/inter/), which is part of the program.

## More

- [Architecture](docs/ARCHITECTURE.md)
- [Limitations](docs/LIMITATIONS.md)
- [Tests](docs/TESTS.md): what was seen working, and what was not tested
- [Benchmarks](docs/BENCHMARKS.md)
- [Security and dependency audit](docs/AUDIT.md)
- [Packaging](docs/PACKAGING.md)
- [Installing and going back](docs/RECOVERY.md)
- [Visual specification](docs/VISUAL_SPEC.md)
