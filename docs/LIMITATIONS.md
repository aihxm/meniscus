# The fourteen limitations, one by one

Version 2 listed fourteen things it could not do. This is what became of them in version 2.5, what is still only half there, and
what Windows does not let any program do. **Done** means implemented and seen working on real Windows 11. Where only a part was
seen working, the text says which.

| # | Limitation of version 2 | Now | State |
|---|---|---|---|
| 1 | Only parts of the interface are replaced | An application grid and the power commands join the launcher, so it covers what the Start menu does. The Windows key can open it. Optional shell mode without Explorer | Done; shell mode experimental |
| 2 | Glass over windows | Both sources stay on the graphics card and copy only what changed behind the glass. Full, half or automatic resolution, rotated displays, displays of a second graphics card | Done on one display; several, rotated and second-card displays **not tested** |
| 3 | Live glass or recording, not both | Two modes: **Live Glass** and **Capture-Compatible** | Done |
| 4 | Protected video is black behind glass | Such windows are recognised and the wallpaper takes their place. Light and edges stay | Done for protected windows |
| 5 | Tray icons of other programs | The native overflow opens from Meniscus. Optional tray of its own | Partial |
| 6 | Notifications need luck and a permission nobody asked for | One clear question, grouping, icons, history, dismissing, opening the program. New ones arrive about a second after Windows delivers them, silent ones too | Done with a test program; other kinds of apps not tried one by one |
| 7 | Buttons and replies | Own messages of Meniscus have working buttons. Foreign ones offer "Open" and "Answer in Windows" | Partial, see below |
| 8 | Focus modes rule Meniscus only | Optionally they switch Do Not Disturb of Windows, and Focus sessions of Windows are recognised | Partial |
| 9 | No Stage Manager | Named workspaces, virtual desktops, pictures of minimised windows, a shortcut | Done within the limits of Windows |
| 10 | San Francisco | Found when installed, otherwise Inter, then Segoe UI Variable. One type scale of ten sizes, set line heights, figures of equal width | Done; San Francisco itself was not installed here |
| 11 | Wi-Fi networks | Complete page: look, connect with password, disconnect, forget, errors in words | Implemented, **not tested with a Wi-Fi adapter** |
| 12 | Audio output | Output and input: choice, volume, mute, ready or not, checked after every change | Done; changing to a second device not tested |
| 13 | Battery of headsets | Battery Service of Bluetooth LE, several values per device, the value Windows keeps for classic devices | Implemented, **not tested with a device** |
| 14 | Brightness | One slider for each display over three ways, read back after every change, with a reason where there is none | Done for a monitor over DDC/CI |

## What stays partial, and why

**Interface (1).** Alt+Tab, title bars, the sign-in and security screens, the Windows settings, the banners of other programs and
the icons on the desktop stay those of Windows. Shell mode replaces Explorer for one account. Windows 11 Pro has no supported switch
for that, only the Winlogon value that shells have used since Windows XP. It was tested with the real programs on a separate,
invisible desktop, including crashes and the way back, but not with a real sign-in.

**Tray (5).** No interface lists the icons. What always works is the native flyout: Meniscus presses the button for hidden icons
through UI Automation. The tray of its own receives the same messages as the taskbar and passes them on. It can only show programs
that register an icon after it was switched on, which many do at once because Windows announces a new taskbar.

**Buttons in notifications (7).** `UserNotificationListener` gives program, texts, time and the right to dismiss. Buttons, reply fields
and the target of a click are not part of it. "Answer in Windows" opens the Notification Centre of Windows, where they work. There is
no inline reply in Meniscus, and it does not claim one.

**Focus (8).** Windows offers no documented call to switch Do Not Disturb. Meniscus can use the object behind the switch in the settings of
Windows, only after you ask for it, and puts the old state back. Windows carries such changes out with a delay, so Meniscus waits until the new state has
stayed for 150 ms. Starting a Focus session needs a permit from Microsoft (a Limited
Access Feature), so the Clock app is opened for that.

**Workspaces (9).** Windows are asked to move, as any program may ask. Those of programs running as administrator refuse. A program that
opens three windows gets them back by title and order, which can mix up windows of the same name.

**Recording (3).** In Live Glass mode the surfaces of Meniscus are excluded from capture, otherwise the glass would see itself. Screenshots,
recordings and calls then show the desktop without Meniscus. In Capture-Compatible mode the windows behind the glass are captured one by one
and Meniscus itself is in every recording. The price: what is not a window, such as a menu drawn over the taskbar by Windows, is not seen
behind the glass, at most five windows are shown through it, and it costs more processor time.

## What Windows fundamentally does not allow

- **Reading protected content.** Films with copy protection and windows that forbid capture are black or absent in every capture.
  Meniscus does not try to change that. It shows the wallpaper in their place. A film in a browser that is protected only inside its window cannot be told from
  a black picture, except that Windows reports that something was left out; the glass then treats pure black as a hole.
- **Pixels behind a window as an input for a shader.** There is no such function, so the glass needs the wallpaper it draws itself or a capture.
- **Drawing or grouping the windows of other programs** as one object. That belongs to the compositor. A true Stage Manager would need it.
- **Restyling** the sign-in screen, the dialogs of User Account Control, title bars and the Windows settings.
- **Reading or pressing buttons of foreign notifications**, see above.
- **Choosing the Wi-Fi network without location permission**, since Windows 11 24H2.
- **Batteries that are not reported.** AirPods, for example, tell Windows neither case nor single buds. Some makers broadcast these values
  openly, but with a changing address: the earbuds of somebody across the room look the same as your own. So Meniscus leaves them alone.
- **San Francisco as a part of the program.** Apple's licence forbids it.

## Undocumented interfaces

Each one sits in one file, is optional, and fails to "not available" instead of to something wrong.

| What | Where | Used for | Risk | What happens when it changes |
|---|---|---|---|---|
| `IPolicyConfig` (COM) | `platform/policy.rs` | Choosing the default audio device | Low: unchanged since Windows 7, but nothing promises it | The result is read back. On failure the sound settings open |
| `IQuietHoursSettings` (COM) | `platform/quiet.rs` | Do Not Disturb with a focus mode. Off by default | Medium | The state is read back. The switch says that Windows cannot be silenced |
| `IVirtualDesktopManagerInternal`, `IApplicationViewCollection` (COM) | `platform/desks.rs` | Moving a window to another virtual desktop | High: Microsoft changes it with large updates | The interface id no longer matches, nothing is called. It runs in a helper process, so a crash would not reach Meniscus |
| Registry key `Explorer\VirtualDesktops`, read only | `platform/desks.rs` | Names and number of desktops | Low | The desktops do not show up |
| `Shell_TrayWnd` and the message of `Shell_NotifyIcon` | `platform/tray.rs` | The tray of its own. Off by default | Medium: same layout since Windows 2000 | Messages that do not fit are passed on unread. The native tray goes on working |
| Automation names of the taskbar button | `platform/tray.rs` | Opening the native overflow | Medium: the names may change. The interface itself is documented | Meniscus shows the whole taskbar instead |
| Window between wallpaper and icons (`Progman`, message `0x052C`) | `platform/shell.rs` | The wallpaper | Medium, in use by many wallpaper programs | The normal wallpaper stays visible |
| Hiding the taskbar window | `platform/shell.rs` | Replacing the taskbar | Low. Guarded by a second process | The taskbar stays |
| Winlogon value `Shell` of the user, `runonce /AlternateShellStartup` | `shell_mode.rs` | Shell mode. Off by default | Medium | Explorer comes back after 60 seconds, see [RECOVERY.md](RECOVERY.md) |
| Event 3052 of the notification log | `platform/notices.rs` | Noticing new notifications at once. Its text is not read | Low | The list is read when a banner appears or the Centre opens |
| Battery value of Bluetooth devices (device property `{104EA319-…} 2`) | `platform/devices.rs` | Battery of classic headsets | Low. Windows shows the same value | No value is shown |

Nothing is injected into other processes, no system file is changed, no driver and no administrator is needed.

## Known gaps

- Windows Graphics Capture leaves one picture per stream in the graphics memory of its process, however it is closed (seen on build 26300).
  Meniscus therefore runs it in a helper process that ends when it is not needed.
- Windows refuses Desktop Duplication to a display on another graphics card. Such displays use the second method.
- Desktop icons under a panel are not part of the wallpaper glass, only of live glass.
- "My picture" always fills the screen. Fit, tile and centre are not reproduced.
- The Control Centre, the Notification Centre and the window groups open on one monitor, not on several at once.
- File search finds what the Windows index contains. Folders outside of it are not searched.
- The history of notifications lives in memory, holds 40, and is gone after a restart. That is on purpose.
- Gaming Mode recognises a game by the window that has the keyboard. A game in a window is only recognised when it is in the list. A film in
  full screen counts as a game too, with the rules of "Other games", until it leaves full screen.
- While a game puts Meniscus to sleep, other programs keep running. Recorders and overlays such as Discord Clips or the Xbox Game Bar have a cost of their own, which Meniscus cannot change.
- The end of a listed game is noticed through a wait on its process. If the game's protection refused even that right, the end is noticed
  when another window takes the keyboard instead.
