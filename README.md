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
- **`rust\` - the Rust build.** One small `.exe`, no PowerShell in the path, and no runtime to
  install. It starts Android itself, unpacks the engine from `engine-parts\`, fetches adb from
  Google's own archive, reads APKs, has the Store, and can show one app in a window of its own. Build instructions are in
  [docs/RUST-BUILD.md](docs/RUST-BUILD.md); the design is in [ARCHITECTURE.md](ARCHITECTURE.md).

## What it does

- Starts an Android guest in QEMU from a portable folder that sits next to the app.
- Lists every `.apk` in `apks\`, reading each one's real package name and launcher screen.
- Types text from the Windows clipboard into Android: copy in Windows, click the window, press
  Ctrl+V, and the text lands in the app that is in front inside Android. The other direction is
  not possible and the window says so: Android 10 and later let nothing outside it read its
  clipboard unless it is the focused app or the default keyboard.
- Takes an APK dragged from Explorer and dropped anywhere on the window: it is copied into `apks\`
  and installed if Android is running, the same path the Add APK button uses. A file that is not
  an APK is named in one sentence rather than ignored.
- Opens a chosen app inside the running Android guest, or in a window of its own beside the app.
- Says, in the window, what is missing and what to do about it. It never fails into a console
  that flashes and disappears.
- Saves the guest's state when you stop it, so the next Start resumes in seconds instead of
  minutes. The state is written to `engine\state.bin` and is only kept once it is on the disk.
- Stops the guest again.

## Two ways to see an app

Both are always there, and neither is a fallback for the other.

- **Open in Android** shows the app inside the guest's own window. This needs nothing beyond the
  guest running, so it is the way that works on any Windows machine.
- **Own window** decodes the app's screen in this app and shows it in a separate window, with the
  guest still running behind it. It uses the H.264 decoder that Windows already ships (Media
  Foundation), so nothing is installed. If that decoder is missing (Windows N and KN editions ship
  without it) the button says so in one sentence and Open in Android still works.

The window says which of the two you are looking at: the per-app window carries its own line
saying the picture is decoded by Windows, and closing it leaves the app running in the guest.

## The Store tab

The store lists apps from F-Droid and nowhere else. Press **Load catalogue** once: it fetches
F-Droid's index with the HTTPS support that is already in Windows, keeps it in
`store\index-v1.json`, and from then on searches are instant and offline.

Installing downloads the APK from F-Droid's own repository, checks it against the SHA-256 the
index published, keeps the file in `apks\` so a second install does not fetch it again, and hands
it to the guest with `adb install`. A file that does not match its fingerprint is thrown away
before it can reach Android.

An app the catalogue does not list is not fetched from anywhere else. The store says so in one
sentence and points at the vendor's own page, which you open in your browser and bring back with
**+ Add APK**. Nothing third-party is mirrored or bundled here, which is what keeps this project
out of trouble.

The store cannot install anything until Android is running and reachable, and it says so in one
line rather than failing quietly.

## The Updates tab, and where adb comes from

The app needs one thing from outside that is not in this repository: `adb`, Google's tool for
talking to an Android device. Without it Android can start but no app can be put into it, so the
app fetches it rather than sending you to a web page.

**Get or repair the engine and adb** does two things in one press, on a thread of its own so the
window stays usable while they download:

1. Unpacks the engine from `engine-parts\` into `qemu\`, as before.
2. Reads Google's own SDK repository listing at
   `https://dl.google.com/android/repository/repository2-3.xml`, takes the Windows platform-tools
   archive it names for the stable channel, downloads exactly that file, and refuses it unless the
   bytes match the SHA-1 checksum that listing publishes for them. Only then is anything unpacked,
   into `platform-tools\`, and only if `adb.exe` came out of it. A download that fails the
   checksum writes nothing at all.

Each half reports in its own sentence, so a failed download cannot hide an engine that is in
place. If adb is already there, nothing is downloaded.

The repository listing is what makes this checkable: the `platform-tools-latest-windows.zip`
address that people are usually told to use carries no published checksum of its own. At the time
of writing it served exactly the bytes of `platform-tools_r37.0.3-win.zip`, the stable revision,
whose SHA-1 the listing publishes.

## When something goes wrong

- A crash writes `RunAPKPC-error.log` beside the exe and shows the same words in a message box, so
  a window that never opens still leaves something to send back.
- Everything the app notices is also written to that log: a missing engine, a missing image, no
  adb, a guest that never answers, a decoder that is not there. The line on screen is the same
  sentence, and it says what to do next.
- A guest that runs for ten minutes without ever answering adb is called "not answering" rather
  than left looking like it is still starting.
- A guest that resets is counted from QEMU's own reset event, and two resets without Android coming
  up is called a failure rather than a slow boot, with the memory figure in the sentence.
- Everything the window does is written to `RunAPKPC-trace.log` beside the exe: every click, every
  key, every page change, and every frame with a count of what was drawn, before and after. A
  window that stops painting and a window that stops listening look identical in a screenshot, and
  that file is what tells them apart. If the window is ever blank, or the guest window is, the
  trace is the first thing to send back: it says whether the app painted and whether it heard the
  click. While this was built, one run showed the app painting frames normally in the trace while
  nothing appeared on the display at all, which is how we know the trace is the right instrument
  for exactly that question.

## What is unproven

Stated here rather than discovered later:

- **The window has never been opened on Windows.** It has been opened under Wine on Linux, where
  every page drew, the design was checked screen by screen, and the trace log above was written.
  Wine is not Windows: a failure to start there writes `RunAPKPC-error.log` beside the exe and
  shows the same text in a message box, and that has only been seen under Wine.
- **The guest has never reached a usable Android.** Under Wine on a machine with about a gigabyte
  and no hardware acceleration, the guest reached its kernel, initialised SELinux, detected
  Android-x86, found the image and printed its own banner, and then ran out of memory. No Android
  interface has ever appeared.
- **Saving and resuming has never been driven by the app itself.** The QEMU half is proven: a
  stopped guest wrote 6,210,992 bytes over a socket, and a freshly started QEMU took those bytes
  back, reported the migration completed and came up paused. The app's own Stop and Start driving
  that is covered by tests against a scripted machine, not by a run. Whether a resumed guest comes
  back to a usable Android is a question only a real machine can answer.
- **The adb download has never run inside the app on Windows.** What has been run is the rest of
  it: the real `platform-tools_r37.0.3-win.zip` was downloaded here, its SHA-1 matched the value
  Google's listing publishes for it, and the app's own unpacking code turned it into
  `platform-tools\adb.exe`. The HTTPS request itself is the same Windows code the Store already
  uses for F-Droid, and that has not run on Windows either.
- **Ctrl+V has never been pressed on Windows.** The clipboard read is Win32 OpenClipboard and
  GetClipboardData, and the key handling is the window's own message loop; both compile and
  neither has run on a real machine. The typing underneath them is tested against a scripted adb.
- **Nothing has been dropped on the window yet.** The window accepts file drops, and the drop
  lands in the same code the Add APK button uses, but Explorer's drag-and-drop is a Windows
  message that has not been delivered to this app on a real machine.
- **The per-app window has never been opened.** The pipeline from `adb forward` to a decoded
  picture is built and tested against a scripted link and a fake decoder, and the Media
  Foundation decoder compiles for Windows, but no frame has ever been decoded on a real machine.
  If it does not work there, Open in Android is unaffected.

## What it does not do

- It does not run without the guest: an app in its own window still needs Android running,
  because that is where the picture comes from. The helper in `helper\` produces it.
- It does not bring text back from Android. Reading the guest's clipboard needs something running
  inside Android, and this app is not an input method, so copying inside Android and pasting in
  Windows is out of reach without the helper.
- It cannot type into an app shown in its own window. The picture arrives, the keyboard and mouse
  do not: for that, use Open in Android, where the guest's own window takes the input.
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
