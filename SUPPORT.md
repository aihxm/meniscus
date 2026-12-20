# Support

## Where to ask

**[Meniscus on Discord](https://discord.gg/dhN5KAsaSe)** is the place for questions, ideas and problems. Meniscus opens the same link from
**Settings > About > Help and support**, the Meniscus menu in the system bar, and the launcher ("Help and support").

Bugs that you can describe step by step are also welcome as an issue in this repository. Please use the bug report form.

Security problems do not belong in public: see [SECURITY.md](SECURITY.md).

## What helps

- The version, from **Settings > About**.
- The Windows version (`winver`) and the graphics card.
- What you did, what you expected and what happened.
- The log: **Settings > About > Log file**, or `%APPDATA%\Meniscus\meniscus.log`. Look through it before you share it; it contains the
  names of your displays and programs, but never the content of notifications, files or messages. Start Meniscus with the environment
  variable `MENISCUS_LOG=debug` for more detail.

## First aid

- The taskbar does not come back: `Meniscus.exe --restore`.
- Meniscus does not start: it starts in safe mode after two failed attempts, or with `--safe`.
- More in [Installing and going back](docs/RECOVERY.md).
