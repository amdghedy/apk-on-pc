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
| `droiddock-qemu` | the shipped backend: process handling, probe, boot, stop, install | real, tested against stub processes |
| `droiddock-native` | the stub backend | stub, tested |
| `droiddock-dex` | the preserved from-zero DEX runtime | kept, not wired in, see its STATUS.md |
| `droiddock-app` | the window | builds, never run |

`droiddock-dex` is its own crate for a reason: it is a research artifact, it has its own limits
documented in `crates/droiddock-dex/STATUS.md`, and nothing in the product depends on it. If it
one day runs a real app, it becomes a backend. Until then it stays out of the window's way.

## Why the layout is its own crate

The machine that builds this cannot open a Windows window, so the geometry cannot be seen. What
can be checked is arithmetic: no two footer facts overlap, nothing leaves the client area, the
sidebar does not run into the content, the lists do not run into the footer. Those checks are
tests in `droiddock-layout`, and they run on Linux with no display.

## The window

Stock Win32 controls through `native-windows-gui`. The layout, the wording and the order of every
control follow `app/MainWindow.xaml`, the drawing the owner approved. The palette does not: those
controls take the Windows theme, and a dark rail with dark buttons needs owner-draw painting,
which this crate does not expose. The two list views are painted in the drawing's colours because
that control does support it.

`egui`/`eframe` was the first choice and was abandoned: it does not cross-build for Windows from
this machine (`dlltool: Permission denied` out of `parking_lot_core`). `native-windows-gui` builds
to a single small executable and gives the native look the drawing asks for.

## What has actually been run

Nothing in this directory has ever been executed on Windows. There is no Windows machine and no
Wine here. Everything claimed about the window is a build-time fact: it compiles for
`x86_64-pc-windows-gnu`, it links statically, and the result is a PE32+ GUI-subsystem executable.
The first person to double-click it will be the first person to see it.
