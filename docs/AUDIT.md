# Security and dependency audit

Version 2.6.0, 20 December 2026. The whole source tree, the build script, the bundled assets and the dependency tree were read for this.

## Fixed in 2.6

| Finding | Risk | Change |
|---|---|---|
| Libraries were searched in the folder of the program first. A portable copy in the downloads folder would load a planted `dxgi.dll`, `dwmapi.dll` or similar | Code execution as the user, by whoever can put a file next to the program | `SetDefaultDllDirectories(System32 \| user folders)` as the first call, and `/DEPENDENTLOADFLAG:0x800` for the import table |
| Explorer, Task Manager, `cmd.exe` and `runonce.exe` were started by name | A program of the same name in the current folder or in `PATH` could run instead | Started by their full path in the Windows folder |
| `WlanReasonCodeToString` writes into a buffer the `windows` binding declares as read-only | Undefined behaviour; an automatic Clippy fix had already made the buffer immutable | Own declaration with a mutable buffer |
| The log grew without limit while the program ran | Disk use over weeks of uptime | Rotates at 256 KB while running, two files at most |
| `--screenshot` and `--preview` were part of every build | A command that writes a picture of the screen to any path | Only in builds with `--features tools` |
| Uninstall left `dump-2.png` and further pictures of `--dump` | Leftovers | Removed |

## Checked, nothing to change

**Secrets and personal data.** No credentials, keys, tokens or certificates in the tree. The weather service needs no key. No user names,
personal paths, places or e-mail addresses in sources, documents or pictures. The pictures in `docs/images` are rendered by the program from
example data. The repository has no commits yet, so there is no history to clean.

**Network.** One purpose: the weather widget, after the user has typed a place. HTTPS through WinHTTP to `geocoding-api.open-meteo.com`
and `api.open-meteo.com`; certificates are checked by Windows. The launcher's web search and the support link open the default browser
and send nothing themselves.

**Rights.** The manifest asks for `asInvoker`. Nothing is written outside the user's profile and `HKEY_CURRENT_USER`. One value is read
from `HKEY_LOCAL_MACHINE` (whether Developer Mode is on).

| Written | Where | When |
|---|---|---|
| Settings, log, taskbar state, workspaces | `%APPDATA%\Meniscus` | Always |
| Program and Inter licence | `%LOCALAPPDATA%\Programs\Meniscus` | Install only |
| Start menu shortcut | `%APPDATA%\Microsoft\Windows\Start Menu\Programs` | Install only |
| `Run\Meniscus` | `HKCU\Software\Microsoft\Windows\CurrentVersion` | "Start with Windows" |
| `Uninstall\Meniscus` | the same key | Install only |
| `Winlogon\Shell` | `HKCU\Software\Microsoft\Windows NT\CurrentVersion` | Shell mode, only when switched on |
| Taskbar auto-hide | `SHAppBarMessage`, original state in `restore.toml` | While running, put back on exit and after a crash |

Uninstall removes all of it. No temporary files are written.

**Other processes.** All helpers are the same executable: the guard (`--guard`), the capture helper (`--glass`, `--stills`), the desktop
mover (`--move-to-desktop`) and the shell supervisor (`--shell`). None of them stays when the main process ends. No code is injected
anywhere: window events come from out-of-context WinEvent hooks and the shell hook window; the only global hook is a low-level keyboard hook
that exists only while the Windows key opens the launcher, looks at the Windows key alone, records nothing, and is removed while a game is
in front.

**Commands from other programs.** The control window accepts four commands from any program of the same user: open the settings, quit,
`--dump` and `--crash`. A program of the same user can do more than that anyway, so this crosses no security boundary. `--dump` writes a
picture of the screen into the user's own settings folder.

**Undocumented interfaces.** `IPolicyConfig` (default audio device), `IQuietHoursSettings` (Do Not Disturb) and the virtual desktop
manager's internal interface (moving a window, in a helper process). Each checks the interface id before any call, reads its result back
through a documented API, and falls back to the Windows settings. See [Limitations](LIMITATIONS.md#undocumented-interfaces).

**Unsafe code.** 308 `unsafe` blocks, almost all of them single calls into Windows through the `windows` crate. The 19 places that cast pointers,
read foreign memory or declare their own interface carry a `// SAFETY:` comment.

**Failures and leaks.** Out parameters of Direct3D are unwrapped only after the call has reported success. Every handle has an owner that
closes it. The panic hook restores the taskbar before the process ends, and the guard does it if even that fails. The known leak of Windows
Graphics Capture is confined to a helper process that ends when it is not needed.

**Shutdown.** Taskbar, Do Not Disturb and shell entry are put back on a normal exit, on a panic, by the guard after "End task", and by
`--restore`.

**Build.** No development-only dependencies. The debug build prints the log to the console; the release build does not.

## Bundled assets

| Asset | Origin | Licence |
|---|---|---|
| `assets/fonts/InterVariable.ttf` | [Inter](https://github.com/rsms/inter) by Rasmus Andersson | SIL Open Font Licence 1.1, text in `assets/fonts/Inter-LICENSE.txt`, installed and packaged with the program |
| `assets/meniscus.ico`, `assets/meniscus.png` | Rendered by Meniscus itself (`--render-icon`) | Part of the project |
| Wallpapers | Generated at run time by `shaders/wallpaper.wgsl` | Part of the project |
| Symbols | Segoe Fluent Icons, part of Windows, not shipped | Microsoft |
| `docs/images/*.jpg` | Rendered by Meniscus with example data | Part of the project |

No Apple fonts, icons or artwork are part of the program or the repository. San Francisco is used only when the user has installed it,
and is never shipped.

## Dependencies and licences

66 crates are compiled into the program, a few more run only during the build (procedural macros, `winresource`). All of them use
permissive licences that allow use in closed and open source programs. The MIT and Apache licences ask for their notices to travel with the
program: `scripts/package.ps1` collects them into `THIRD-PARTY-NOTICES.txt` in the release zip.

| Licence | Crates |
|---|---|
| MIT or Apache-2.0 | Most of them, among them wgpu, naga, windows, serde, toml |
| MIT | libm, ordered-float, winnow, cfg_aliases, winresource (build) |
| Zlib, or Zlib/MIT/Apache-2.0 | bytemuck, foldhash, raw-window-handle, macro_rules_attribute |
| BSD-2-Clause or MIT or Apache-2.0 | zerocopy |
| Apache-2.0 | codespan-reporting |
| ISC | libloading |
| (MIT or Apache-2.0) and Unicode-3.0 | unicode-ident (build) |

Direct dependencies: `wgpu` 31 (Direct3D 12 only), `windows` 0.62 with `windows-core` and `windows-collections`, `serde`, `toml`, `bytemuck`,
and `winresource` for the build. `cargo deny` (see `deny.toml`) checks advisories, licences and sources in CI. It was not run on this computer,
because installing it would have meant downloading a tool; the first CI run will be its first run.

## Project licence

Meniscus is licensed under MIT OR Apache-2.0, chosen by the owner on 20 December 2026: `LICENSE-MIT`, `LICENSE-APACHE`, and
`license` in `Cargo.toml`. Every dependency and the Inter typeface are compatible with it. Both licence files travel in the release zip.
