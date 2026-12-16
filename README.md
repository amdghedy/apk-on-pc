# Run APKPC

Run APKPC is a Windows app that starts Android on your PC in one double-click, lists the Android apps you
have put in its folder, and opens them. Nothing is installed, nothing needs administrator
rights, and nothing else has to be present on the machine.

The name and version live in one file, `branding.ps1`. Change it there and the window, the
title bar and the log file name change with it.

![The apps screen](docs/apps-screen.png)

*The design, and what the window is built to match.* The window has been built to this drawing:
dark, a sidebar with Apps, Settings, Updates and About, app tiles four across, and the engine,
image and mode summary along the bottom. A real capture follows once it has been opened on
Windows; until then this file is the drawing, and whoever runs it first should replace
`docs/apps-screen.png` with a capture and delete this sentence.

## Two builds, and which one to run

There are two programs in this repository, and they share the same engine folder, the same
`engine\config.txt`, the same `apks` folder and the same QEMU arguments.

- **`app\` - the PowerShell build.** Complete today: the window, the Store, the engine installer,
  and 78 checks that pass offline in a fresh clone. If anything below disappoints, this is the
  one to fall back to.
- **`rust\` - the Rust build.** One small `.exe`, no PowerShell in the path. It starts Android
  itself, but the Store and the engine download are not ported yet. Build instructions are in
  [docs/RUST-BUILD.md](docs/RUST-BUILD.md); the design is in [ARCHITECTURE.md](ARCHITECTURE.md).

## What it does

- Starts an Android guest in QEMU from a portable folder that sits next to the app.
- Lists every `.apk` in `apks\`, reading each one's real package name and launcher screen.
- Opens a chosen app inside the running Android guest.
- Says, in the window, what is missing and what to do about it. It never fails into a console
  that flashes and disappears.
- Stops the guest again.

## The Store tab

The store lists apps from F-Droid. Press **Load the catalogue** once: it fetches F-Droid's
index (18 MB on the wire, about 77 MB of JSON inside, so it takes a minute), keeps a compact
copy in `store/catalogue.json`, and from then on searches are instant and offline.

Installing downloads the APK from F-Droid, checks it against the SHA-256 in the index, keeps it
in `store/cache` so a second install does not fetch it again, and hands it to the guest with
`adb install`. An app that has no APK in the index is not mirrored here: the store opens its
own F-Droid page in the browser instead. That is deliberate. Nothing third-party is bundled or
re-hosted, which is what keeps this project out of trouble.

The store cannot install anything until Android is running and reachable, and it says so in one
line rather than failing quietly.

## What is unproven

Stated here rather than discovered later:

- **The window has never been opened.** There is no Windows machine where this is built, so the
  window is a build-time fact only. A failure to start writes `droiddock-error.log` beside the
  exe and shows the same text in a message box.
- **The boot path has never started a real guest.** Its order, its refusals and every sentence it
  can print are tested against a scripted machine, not an emulator.
- **The per-app window does not exist yet.** Apps open inside Android's own window, which works
  by construction because it is the emulator's own window. The planned upgrade decodes the
  helper's H.264 stream with the decoder Windows already ships (Media Foundation). The bitstream
  and colour maths are tested; the COM pipeline compiles for Windows and has never been run, and
  it is not reachable from the window until the streaming half exists.

## What it does not do

- It does not show an Android app in its own Windows window yet. Apps open in the guest's own
  window. Streaming one app into a separate Windows window is the next milestone, and the
  helper in `helper\` is the piece that makes it possible.
- It does not install Android or any driver. The guest runs in software emulation, so the first
  boot takes several minutes and the interface is unhurried. That is the price of needing no
  administrator rights and no BIOS change.
- It has not been run on a real Windows machine by us. Everything that could be tested without
  Windows is tested (see `tests\`); the window itself, the emulator start and the guest boot
  are untested by us.

## What is in here

| Path | What it is |
| --- | --- |
| `Start-RunAPKPC.cmd` | Double-click this. Also `Start-RunAPKPC.vbs` for no console flash at all. |
| `branding.ps1` | The product name, tagline and version. One place. |
| `app\Main.ps1` | The window. Presentation only. |
| `app\MainWindow.xaml` | The window layout. |
| `app\Core.ps1` | All the logic, with no window code, so it can be tested anywhere. |
| `engine\start-guest.ps1` | The engine: start, stop, status, open an app. Called by the window. |
| `engine\config.txt` | Image name, memory, cores, port, optional path to adb. |
| `engine\source.txt` | Where the app fetches the emulator from, and the checksum it must match. |
| `engine-recipe\` | How the emulator folder is built from upstream QEMU, on Linux, in one command. |
| `runbook\RUNBOOK.md` | The manual steps, for when you want to drive it by hand. |
| `tests\` | The tests that run without Windows. |
| `helper\` | The Android-side helper app, its source and the APK the probe talks to. |

## Requirements on the PC

Windows 10 or 11. That is all. The app uses Windows PowerShell 5.1 and the .NET Framework
that ships with Windows. No Python, no 7-Zip, no Visual C++ redistributable, no separate .NET
download, no administrator rights.

## ## The engine folder

The three engine archives are committed in `engine-parts\`, so the repository download
(Code, then Download ZIP) already contains everything: unzip it and the app finds the parts
beside itself, checks them, and unpacks them into `qemu\`. Nothing is fetched from the network
in that case. If the parts are not there, the window's Get the engine button downloads them
from the release page instead.

The app expects a folder named `qemu` next to it, holding `qemu-system-x86_64.exe` and a `share`
folder, plus the Android `.iso`. `engine-recipe\make-portable.sh` builds that folder from the
upstream QEMU Windows build on any Linux box in about 30 seconds:

```
./make-portable.sh
```

It downloads the installer, checks it against the checksum the distributor publishes, unpacks it
without ever running it (the installer itself demands administrator rights), trims it to what an
x86_64 BIOS boot needs, verifies that every imported DLL is present, and writes `engine.zip`.
See `docs\ENGINE-DELIVERY.md` for the numbers and for the licence position.

## Licence

The app code here is MIT (see `LICENSE`). The emulator folder is QEMU, which is GPLv2, and is
not part of this repository: it is downloaded separately and carries its own licence. See
`NOTICE.md`.
