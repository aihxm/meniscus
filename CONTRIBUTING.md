# Contributing

Thank you for helping. Questions first? Ask on [Discord](https://discord.gg/dhN5KAsaSe).

Before you put work into a larger change, please open an issue or ask on Discord, so that it fits the direction of the project. The look
of Meniscus is deliberate: changes to materials, motion or layout should follow the [visual specification](docs/VISUAL_SPEC.md).

## Building

Windows 11, Rust 1.100 or later with the MSVC toolchain, and the Windows 11 SDK.

```powershell
cargo build
```

```powershell
cargo test
```

Run a development copy next to your own with a data folder of its own, so it does not touch your settings and does not talk to the copy you
use:

```powershell
$env:MENISCUS_DATA = "$env:TEMP\meniscus-dev"; cargo run -- --bystander
```

`--bystander` leaves focus, shortcuts and the taskbar alone. `cargo run --features tools -- --preview <folder>` renders every component
into pictures without a window.

## Before you open a pull request

```powershell
cargo fmt --check
```

```powershell
cargo clippy --all-targets --features tools -- -D warnings
```

```powershell
cargo test
```

The CI runs the same commands.

## How the code is written

- Plain and direct. A function does one thing; a module talks about one subject. No abstraction before there is a second user for it.
- Everything that calls Windows lives in `src/platform`. Components in `src/components` draw and return actions; they never call Windows.
- Documented Windows interfaces first. An undocumented one needs a reason, a fallback, and an entry in [Limitations](docs/LIMITATIONS.md).
- `unsafe` blocks that do more than call a Windows function, such as casts of pointers or slices of foreign memory, get a `// SAFETY:`
  comment that says why they are sound.
- Nothing runs in the background without a reason. Prefer events of Windows to polling, and respect the pace (`Asleep`, `Still`,
  `Lively`) in `src/app/gaming.rs`.
- Never inject code into other processes, patch Windows files, or need administrator rights.
- British English in the interface and the documentation.
- Comments explain why, not what.

## Pull requests

Keep them small and about one thing. Say what you tested and on which hardware, and what you could not test. Pictures help for anything
visible.

## Licence of contributions

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in Meniscus by you, as defined in the
Apache-2.0 licence, shall be dual licensed under the MIT and Apache-2.0 licences, without any additional terms or conditions.
