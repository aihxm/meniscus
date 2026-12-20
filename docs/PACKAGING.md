# Packaging

## What a release contains

`scripts/package.ps1` builds the release and writes `dist\<version>`:

| File | Content |
|---|---|
| `Meniscus-<version>-x64.zip` | `Meniscus.exe`, `THIRD-PARTY-NOTICES.txt`, `Inter-LICENSE.txt`, `README.md`, `CHANGELOG.md`, `SUPPORT.md`, `LICENSE-MIT`, `LICENSE-APACHE` |
| `Meniscus.exe` | The same program on its own |
| `SHA256SUMS.txt` | Checksums of both |
| `RELEASE_NOTES.md` | The section of `CHANGELOG.md` for this version, for the release page |

The executable is optimised with fat link-time optimisation, one code generation unit and `panic = "abort"`, and stripped. It carries its
icon, the version in its file properties and manifest, and a manifest for per-monitor DPI awareness, long paths and UTF-8.

The release workflow does the same on GitHub when a tag `v<version>` is pushed and attaches the files to a **draft** release, which stays
private until a maintainer publishes it.

## Installer: a self-installing program, not MSIX (for now)

| | Self-installing `Meniscus.exe` (chosen) | MSIX |
|---|---|---|
| Administrator rights | None | None for the user, but the signing certificate must be trusted by the computer |
| Signing | Optional; unsigned works with a SmartScreen warning | Required. Without a certificate from a public authority, users must install and trust a certificate, which makes every program signed with it trusted |
| What Meniscus needs | Hide the taskbar, global shortcuts, a low-level keyboard hook, start helper processes, optionally replace the shell | Possible with `runFullTrust`, but the shell mode and some Win32 calls behave differently inside the package container (file system and registry virtualisation) |
| Notification change events | Through the sparse package (Developer Mode) or the event log | Native |
| Updates | Replace the file | Through App Installer |
| Clean removal | `--uninstall` removes every file and key it wrote | Windows removes the package |

The conventional route works for everybody today without a certificate. MSIX becomes the better choice once the project has a code signing
certificate from a trusted authority. The program already declares its package identity (`Meniscus.Desktop`, see `build.rs` and
`src/platform/identity.rs`), so a packaged build can reuse it.

### Install and remove

- `Meniscus.exe --install` copies itself to `%LOCALAPPDATA%\Programs\Meniscus`, writes the Inter licence next to it, adds a Start menu
  shortcut and an entry in **Installed apps**. A newer version installed over an older one keeps the settings.
- `--uninstall` (also from **Installed apps**) quits the running copy, restores the taskbar, removes the startup and shell entries, the
  package identity, the shortcut, the uninstall entry, the settings folder `%APPDATA%\Meniscus`, and finally the program and its folder.
- Settings are read from `%APPDATA%\Meniscus\config.toml`. Older versions are taken over; a damaged file falls back to `config.bak`.

## Code signing

Releases are not signed. Signing would remove the SmartScreen warning over time and is a prerequisite for MSIX. It needs a certificate
that only the project owner can obtain; the build does not assume one.
