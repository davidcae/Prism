# Prism

Prism is an open-source replacement for the Windows 11 taskbar, written in Rust.
It draws its own dock, Start, Control Center and panels, and comes with its own
file explorer, all customized from one Settings window.

![The floating dock](docs/dock.png)

![The Rose layout with Liquid Glass](docs/rose-dock.png)

## What it does

- **Three layouts:** a floating dock, a full-width bar, or separate "Rose" pills,
  at the top or bottom of each display.
- **Liquid Glass or solid:** one switch for the whole of Prism, with your choice
  of tint, accent, size, spacing and motion. A Glass page adjusts clarity, blur,
  refraction and colour, and every window takes the taskbar's tint.
- **Your pins:** imports the apps pinned to your Windows taskbar.
- **Prism Start:** opens with the Windows key. It searches your apps, files and
  folders, opens a full path you paste, and has the power options. To search files it reads their names in
  your user folders and keeps that list in memory only.
- **Panels:** volume mixer with output and microphone choice, media controls,
  notifications, clipboard history, calendar and hidden tray icons. Now playing
  also has a volume slider for just the app that is playing.
- **Prism Files:** a file explorer with tabs, search, previews, drive space, zip
  and its own looks.
- **Stays out of the way:** can hide itself, and hides over full-screen apps.

| Prism Start | Settings |
| --- | --- |
| ![Searching in Prism Start](docs/start.png) | ![Prism Settings](docs/settings.png) |

![Prism Files](docs/files.png)

| Power | Calendar |
| --- | --- |
| ![Power options](docs/power.png) | ![Calendar](docs/calendar.png) |

The pictures are rendered by Prism itself with sample contents.

## Before you run it

Prism changes how your desktop works:

- **It hides the Windows taskbar** while it runs. To get it back, right-click an
  empty part of Prism and choose **Exit Prism**.
- **It watches the keyboard** for the Windows key and the volume keys, so they
  open Prism's own Start and volume pop-up. It does not record what you type.
- **It shows your Windows notifications.**
- **Clipboard history and start at sign-in are off** until you switch them on in
  Prism Settings. The history is kept in memory only, is never saved to disk and
  is gone when Prism exits.
- Settings are stored in `%LOCALAPPDATA%\PrismBar`. This includes the folders
  you pin or recently opened in Prism Files.

Prism has no feature that connects to the internet. It is a personal project that has had little
testing on other computers, so use it at your own risk.

## Install

On 64-bit Windows 11, download
[PrismSetup.exe](https://github.com/davidcae/Prism/releases/latest/download/PrismSetup.exe)
and run it. It installs for your user only, needs no administrator password, and
can be removed in Windows Settings under **Installed apps**.

The installer is not code-signed, so Windows may say it protected your PC. If you
trust this project, choose **More info**, then **Run anyway**.

Uninstalling leaves your settings and recently opened folders in
`%LOCALAPPDATA%\PrismBar`. Delete that folder to remove them too.

## Build

With [Rust](https://rustup.rs) installed, on Windows 11:

```powershell
cargo build --release
```

The program is `target\release\prism.exe`.

## Optional: open folders in Prism Files

This works only with a copy you built from source; the installer does not
include it.

```powershell
.\folder-handler.ps1
```

This changes a setting for your Windows user. **Run it with `-Undo` before you
move or delete the Prism folder**, or folders will stop opening:

```powershell
.\folder-handler.ps1 -Undo
```

## Helping out

Bug reports and pull requests are welcome. It helps to say which Windows version
you have, how many displays, and their scaling. Run the tests before sending a
change:

```powershell
cargo test --release
```

## License

[MIT](LICENSE). You can use, change and share Prism as long as you keep the
license notice. It comes with no warranty.
