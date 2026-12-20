# Security

## Supported versions

Only the latest release receives fixes.

## Reporting a vulnerability

Please do not open a public issue for a security problem.

- If this repository has **private vulnerability reporting** switched on, use **Security > Report a vulnerability** on GitHub.
- Otherwise send a direct message to the maintainer on the [Discord server](https://discord.gg/dhN5KAsaSe) and ask for a private channel. Do
  not post details in public channels.

Describe the problem, the version, and how to reproduce it. Please allow reasonable time to fix the problem before you publish it.

## Scope

Meniscus runs as the signed-in user, without administrator rights. Interesting reports include, for example:

- a way for content Meniscus displays (notifications, window titles, file names, tray icons, Wi-Fi network names) to run code or open
  something without the user's action;
- libraries or programs loaded from a place another user or a download could control;
- data that leaves the computer other than the documented weather request;
- settings that are not put back after Meniscus ends or crashes.

Problems in Windows itself, in graphics drivers or in games belong to their vendors.

What Meniscus does and does not touch is described in [the audit](docs/AUDIT.md).
