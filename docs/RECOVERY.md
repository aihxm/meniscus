# Installing, going back, and what to do when something is wrong

## Installing

Meniscus runs from any folder. Installing it (**Settings > Startup and data > Install**, or `--install`) copies the program to
`%LOCALAPPDATA%\Programs\Meniscus` and adds a Start menu entry and an entry in the list of installed apps. No administrator
is needed for any of it.

An update is the same step again with the newer file: quit Meniscus, start the new one, press **Install**. Settings of versions
1 and 2 are taken over. One thing is asked again: version 2 read the notifications of other programs without asking, version
2.5 asks once in the Notification Centre. If you had switched them off, they stay off.

What may be added later, always by you and never by itself:

| Switch in the settings | What it changes in Windows | How it goes away |
|---|---|---|
| Start with Windows | One entry under `HKCU\...\CurrentVersion\Run` | The same switch, or uninstalling |
| Windows > Package identity | Registers the app package `Meniscus.Desktop` for your account. Needs Developer Mode | The same button, uninstalling, or the command below |
| Windows > Meniscus instead of Explorer | The value `Shell` under `HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon` | The same button, uninstalling, or the commands below |
| Notifications > Silence Windows as well | Do Not Disturb, while a focus mode is on | When the mode ends, when Meniscus ends, also after a crash |

## Permissions

| What | Asked by | When |
|---|---|---|
| Notifications of other programs | Meniscus, on a card in the Notification Centre. With package identity also Windows | Once. Nothing is read before the answer is yes |
| List of Wi-Fi networks | Windows: *Privacy & security > Location*, the switch for desktop apps | When Windows 11 24H2 or newer refuses the list, the Wi-Fi page says so and opens that page |
| Switching Wi-Fi and Bluetooth on and off | Windows | Granted to desktop programs by default |
| Appointments | Windows: *Privacy & security > Calendar* | Read only |
| Administrator | Nobody | Never. For that reason Meniscus cannot move windows of programs that run as administrator |

## Going back to plain Windows

Quit Meniscus with **Ctrl+Alt+Shift+Q**, from the system bar, or in the settings. Taskbar and desktop are back at once.

| What happened | What brings Windows back |
|---|---|
| Meniscus crashed or was ended in Task Manager | A small guard process restores the taskbar and Do Not Disturb by itself |
| The taskbar is missing nevertheless | Start Meniscus and quit it, or run the command below |
| It crashes at every start | After two failed starts the third one is a safe start: native taskbar, no live glass. `--safe` does the same |
| The settings are damaged | The last good version, `config.bak`, is used |
| Windows stays silent | Settings of Windows > System > Notifications > Do not disturb |

```powershell
& "$env:LOCALAPPDATA\Programs\Meniscus\Meniscus.exe" --restore
```

This ends Meniscus, shows the taskbar, switches off a silence Meniscus had ordered, and makes Explorer the shell again.

## Meniscus instead of Explorer

This is an experiment, it is off, and it is only for your account. Other accounts on the computer are not touched.

Switched on, Windows starts a small supervisor after the next sign-in, and that one starts Meniscus. It hands the computer
back to Explorer by itself

1. when you quit Meniscus,
2. when Meniscus ends by itself three times within two minutes,
3. when nobody presses **Keep Meniscus** within 60 seconds after the first sign-in. So a black screen lasts a minute at most.

Handing back means that the `Shell` value is deleted and Explorer is started.

Should even that fail:

1. Press **Ctrl+Alt+Del**. This screen belongs to Windows and always works.
2. Choose **Task Manager**, then **Run new task**.
3. Enter `explorer.exe`. Desktop and taskbar appear.
4. Open a terminal and delete the value, so that the next sign-in is a normal one:

```powershell
Remove-ItemProperty "HKCU:\Software\Microsoft\Windows NT\CurrentVersion\Winlogon" -Name Shell
```

Without Task Manager: hold **Shift** while choosing *Restart* on the sign-in screen, then *Troubleshoot > Advanced options >
Startup Settings > Safe Mode with Command Prompt*. Enter the following line there and restart:

```
reg delete "HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon" /v Shell /f
```

What is missing without Explorer: the icons on the desktop, the touch keyboard, and the host for apps from the Microsoft Store.
Such apps, the Windows settings among them, may not open. Microsoft's own way to replace the shell, Shell Launcher, exists only in the Enterprise, Education and
IoT Enterprise editions.

## Removing

In the list of installed apps, in the settings, or with

```powershell
& "$env:LOCALAPPDATA\Programs\Meniscus\Meniscus.exe" --uninstall
```

This removes the program, the Start menu entry, the startup entry, the package identity, the shell entry and the settings folder
`%APPDATA%\Meniscus` with the kept workspaces. If a package identity should ever be left over:

```powershell
Get-AppxPackage Meniscus.Desktop | Remove-AppxPackage
```
