# Architecture

The window is the product. The emulator is a part inside it.

That sentence is the whole design. Everything below exists to keep it true, because the next
thing this project needs is a different engine, and that should not mean rewriting the window.

## The seam

`crates/droiddock-core` defines one trait, `Engine`. It knows nothing about QEMU, about a file
called `qemu-system-x86_64.exe`, about adb, or about Windows. It speaks in terms the window
understands:

| Method | What the window learns |
| --- | --- |
| `kind()` | which backend answered |
| `capabilities()` | what this backend can do at all (boot, install, open an app, capture) |
| `probe()` | is the engine in place, what version, which preflight checks fail |
| `status()` | is the guest running, and a sentence for the footer |
| `boot()` / `stop()` | start and stop the guest |
| `install_apk(path)` | install an APK file the user picked |
| `open_app(package, activity)` | bring an app to the front |
| `paths()` | the folders the backend owns |

A backend is anything that implements it. Three exist:

- `crates/droiddock-qemu` — the shipped backend. Starts the bundled emulator, talks to it, reports
  what happened. This is the one that actually boots Android today.
- `crates/droiddock-native` — a stub, and deliberately so. It compiles, it answers `probe()` and
  `status()` honestly, and `boot()` returns "not implemented yet". It exists so the seam is
  exercised by something that is not QEMU from the first day, not bolted on later.
- `crates/droiddock-backends` — the only crate that names a concrete backend. It builds one from a
  name (`DROIDDOCK_ENGINE=qemu|native`) and hands it back as `Box<dyn Engine>`.

## The rule, and the test that enforces it

The window crate, `crates/droiddock-app`, depends on `droiddock-core` and `droiddock-backends`.
It must never depend on a backend crate. That is checked, not promised:
`crates/droiddock-backends/tests/no_qemu_in_app.rs` reads the app's manifest and fails if
`droiddock-qemu`, `droiddock-native` or the string `qemu` appears in it. A second test fails if the
core crate's source names the backend crate. If someone wires QEMU into the window, the suite goes
red before the mistake ships.

## The crates

| Crate | What it holds | State |
| --- | --- | --- |
| `droiddock-core` | the `Engine` trait, the report types, `config.txt` read/validate/rewrite, a binary-XML APK manifest reader, a `FakeEngine` for tests | real, tested |
| `droiddock-layout` | where every control goes, as plain numbers | real, tested |
| `droiddock-backends` | picks a backend by name | real, tested |
| `droiddock-qemu` | the shipped backend: the boot path, adb, probe, stop, install | real, tested against a scripted machine |
| `droiddock-native` | the stub backend | stub, tested |
| `droiddock-dex` | the preserved from-zero DEX runtime | kept, not wired in, see its STATUS.md |
| `droiddock-store` | F-Droid's index, the SHA-256 check, and the download over WinHTTP | real, tested |
| `droiddock-scene` | what the window shows: lines, buttons, fields, tables, and which page each belongs to, with no Windows in it | real, tested |
| `droiddock-app` | the window, and the per-app window | builds, never run |

`droiddock-dex` is its own crate for a reason: it is a research artifact, it has its own limits
documented in `crates/droiddock-dex/STATUS.md`, and nothing in the product depends on it. If it
one day runs a real app, it becomes a backend. Until then it stays out of the window's way.

## The boot path, and why it has a fake machine

The Rust backend no longer calls the PowerShell engine script. It does the work itself, in this
order, and each step is a sentence the window can print:

1. **Preflight.** QEMU, its firmware files, an Android image, a usable port, adb, the apps folder,
   the picture helper. Anything missing is named with what to do about it, and a missing item
   stops the boot before anything is started. The footer's number counts only what is missing, not
   what is worth knowing: adb is needed to install rather than to start, the picture helper is
   optional, and a memory warning still starts the guest, so those keep their own sentences on the
   Updates page and are not counted. The engine's firmware files go with the engine, so a missing
   engine counts once however much of its folder is absent. `EngineReport::missing_count` holds
   that rule, and its tests are the place to change it.
2. **Already running?** A process id from the last run, checked for liveness. A second click on
   Start does not start a second guest. Only one copy of the window runs at a time either: a named
   mutex refuses the second, because two copies downloading the same image into the same part file
   is how one of them loses a finished download.
3. **Spawn.** The same QEMU argument list the engine script used: `q35`, `-cpu max`,
   `-accel tcg,thread=multi`, the port forwarded to `127.0.0.1`, `-display sdl`, the image as a
   cdrom, the serial log to a file. The process id goes into `engine\guest.pid`.
4. **Four seconds later.** If the process is gone, the boot fails with the last lines from the
   serial log, not with "something went wrong".
5. **Status.** Running but not answering adb is `Starting`, not `Running`. A running guest with no
   adb is not called reachable.
6. **adb.** Install and open go through `adb -s 127.0.0.1:<port>`, and Android's own refusal is
   quoted back rather than translated into a guess.

Every one of those effects goes through one trait, `System`: files, processes, PATH, sleeping.
`crates/droiddock-qemu/src/fake_system.rs` is a scripted machine, and
`crates/droiddock-qemu/tests/boot.rs` drives the whole path against it - fifteen tests, no
emulator, no Windows, no guest. That is the only way this path can be checked on a Linux box, and
it is why the code was shaped this way.

## One window per app

The path, and where it stands:

1. `adb forward tcp:27183 tcp:27183`, then make sure the helper app is running in the guest.
2. `CREATEH264 <w> <h> <dpi> <bitrate> <fps>` - the helper makes a virtual display and answers with
   its display number.
3. `STREAMH264 <display> <fps>` - the helper answers `csd=inband` and then sends frames as
   `[4-byte length][1 byte flags][payload]`, bit 0 for a key frame, bit 1 for the SPS and PPS.
4. Each sample goes to the decoder in `droiddock-mf`: Annex-B in, NV12 out.
5. NV12 becomes BGRA and goes into a window of its own.

`droiddock-helper` owns the protocol (tested), `droiddock-stream` owns the order and every sentence
(tested with a scripted link and a fake decoder), `droiddock-mf` owns the decoding, and
`droiddock-backends` builds the decoder and the link so the window never names either.

Step 5 lives in `crates/droiddock-app/src/viewer.rs`. The window carries a `StreamPlan` - adb, port,
the guest's own screen size from `adb shell wm size`, density, frame rate - and a worker thread
builds the link and the decoder there, because a socket and a COM object are not moved between
threads. Frames land in a one-slot cell holding the newest picture, a `nwg::Notice` wakes the
window, and the window turns BGRA into a 32-bit bitmap. Late frames are dropped rather than queued.

The guest window stays a first-class path: the Apps page has both buttons, the per-app window says
on its own line that the picture is decoded by Windows, and every way the stream can fail ends in a
sentence pointing back at Open in Android.

## The Store

One catalogue, F-Droid's `index-v1.json`, fetched with WinHTTP (part of Windows, so no TLS library
and no certificate bundle is shipped) and kept in `store\index-v1.json`. `droiddock-store` parses
the index, searches it, and installs like this:

1. Download the APK from `https://f-droid.org/repo/<apkName>`.
2. Hash it and compare with the `hash` field the index published. A mismatch throws the file away
   and nothing is installed.
3. Keep the file in `apks\` so a second install costs nothing.
4. Hand the path to `Engine::install_apk`, the same path `+ Add APK` uses.

An app the catalogue does not list is never fetched from anywhere else: `catalogue::not_in_catalogue`
is the sentence, and it points at the vendor's own page. That rule is a test, not a comment.

## Why the layout is its own crate

The machine that builds this cannot open a Windows window, so the geometry cannot be seen. What
can be checked is arithmetic: no two footer facts overlap, nothing leaves the client area, the
sidebar does not run into the content, the lists do not run into the footer. Those checks are
tests in `droiddock-layout`, and they run on Linux with no display.

## The window

The window draws everything itself: the text, the buttons, the fields, the tables, the sidebar and
the footer strip. Nothing on it is a stock control. That is not a preference. A stock label paints
its own background, an edit control paints itself white whatever the app asks for, and a themed
button takes the Windows theme, and the drawing the owner approved is dark with one accent.

What is on screen lives in `droiddock-scene`, which holds no Windows types: the lines, the buttons,
the fields and the tables, the page each belongs to, and the little state a click or a key changes.
`crates/droiddock-app/src/theme.rs` is the only thing that draws it and the only thing that turns a
mouse or a key into a change. The window procedure is wrapped once and handles painting, hover,
clicks, typing and the wheel; a fault in there is caught and written down rather than left to end
the process with the last frame still on screen.

A page switch is one call. `show_page(n)` walks four lists and shows what belongs to the page plus
what belongs to every page, and the sidebar highlight is worked out from the page that is showing
rather than stored somewhere else. That question - "after clicking Store, are the Store page's
buttons on screen, and is Start Android still there?" - is a unit test in `droiddock-scene`, which
is why that crate has no Windows in it. The window answered it wrongly twice while the answer lived
only in a screenshot.

Every click, key, page switch and frame is written to `RunAPKPC-trace.log` beside the exe, with the
count of what was drawn, once before each frame and once after. A window that stops painting and a
window that stops listening look identical in a screenshot; the trace tells them apart.

`egui`/`eframe` was the first choice and was abandoned: it does not cross-build for Windows from
this machine (`dlltool: Permission denied` out of `parking_lot_core`). `native-windows-gui` builds
to a single small executable and gives the native look the drawing asks for.

## What has actually been run

The owner has opened it under Wine 11 on Linux with Xvfb, and screenshotted it: the process starts,
the window is created, the sidebar and the five pages draw, the apps table draws, the footer shows
its four facts, and the error log carries the preflight sentences. Wine is not Windows.

Nothing here has been executed on Windows. No QEMU boot has been started by this window, the
per-app window has never shown a frame, the Store has never downloaded an APK, no adb call has run
against a real device, and the helper APK has never run in a guest. Everything else claimed about
the window is a build-time fact: it compiles for `x86_64-pc-windows-gnu`, it links statically, and
the result is a PE32+ GUI-subsystem executable.

The same goes for the boot path: the order of events and every sentence are tested, but no QEMU
process has ever been started by this code, because there is nothing here that can run one. The
first real boot happens on the owner's PC. When it happens, what the window says is the evidence,
and the serial log in `engine\serial.log` is the record.

The per-app window and the Store are in the same position: they compile and link for Windows, their
logic is tested with a scripted link, a fake decoder and a fixed index, and no frame has been
decoded and no APK downloaded by this code. The first download and the first decoded picture happen
on the owner's machine.

Every failure the app notices is written to `RunAPKPC-error.log` beside the exe with a UTC stamp, so
the first report from that machine can carry the exact words instead of a description.
