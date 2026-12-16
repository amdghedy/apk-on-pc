# apkrun architecture

A Windows program that runs Android apps natively: no virtual machine, no Android image, one
Windows process and one window per app. Written from zero in Rust, with no code taken from
win.apk, Mac.apk, or any GPL or AGPL project.

Status of this document: it describes the design as built so far and the order of work.
Slice 1 (DEX loading, interpretation, host system layer) exists and runs. Nothing above it does.

## 1. Process model

One Windows process per running app. `apkrun.exe <package>` starts, loads that app, and owns
everything the app touches until it exits.

Inside the process, in the order data flows:

| Layer | What it does | Language |
|---|---|---|
| APK reader | Opens the zip, reads `AndroidManifest.xml` (binary XML), `resources.arsc`, `classes*.dex`, `lib/<abi>/*.so`, assets | Rust |
| DEX loader | Parses dex headers, string/type/proto/method tables, class data, code items | Rust |
| Execution engine | Interprets DEX bytecode; later a JIT over the same IR | Rust |
| Core library | The `java.lang`, `java.util`, `java.io` subset apps actually call, implemented against the shim | Rust |
| Bionic shim | The kernel-facing surface Android native code expects: memory, threads, clocks, files, sockets, `dlopen`, TLS | Rust |
| ELF loader | Maps Android `.so` files, applies relocations, resolves imports against the shim | Rust |
| Framework subset | `Context`, `PackageManager`, `ActivityManager`, `WindowManager`, `Resources`, `SharedPreferences`, `SQLite`, `Notification` | Rust |
| Presentation | View tree to pixels, pixels to a Win32 window via Direct3D 11 | Rust, with C++ behind a C ABI for Skia/ANGLE if needed |
| Input | Win32 messages to Android `MotionEvent`/`KeyEvent`, plus IME | Rust |
| Host bridge | Optional authenticated channel for a shell (app list, launch, window handles) | Rust |

Why one process per app: a crash takes down one app, not the runner; each app gets its own
allocator arena, its own file descriptor table, and its own copy of static state, which is what
Android apps assume; and Windows job objects give deterministic cleanup of child processes and
handles when a window closes. Shared-nothing is also what makes the ARM64 question (section 6)
contained to a single process.

## 2. Where Rust ends and C++ begins

Everything above is Rust, with two exceptions, both chosen only where a Rust alternative would
mean rewriting a decade of work:

1. **Skia and ANGLE**, if we need pixel-identical Android rendering and real GLES on D3D11.
   These are C++ and are reached through a narrow C ABI: create surface, draw display list,
   present. They never call back into Rust except through that ABI. The alternative, a pure
   Rust rasteriser, is cheaper to integrate but will not match Android's rendering for complex
   apps; the decision is deferred until rung 2, and the boundary is the same either way.
2. **Nothing else.** In particular we do not host ART. AOSP ART is C++ and would drag in the
   whole runtime we are trying to replace; the execution engine is ours.

The ABI rules, so the boundary stays cheap: C linkage, fixed-width types, no C++ exceptions or
STL types crossing, no Rust types with destructors crossing, and no FFI call on the frame path.
Frames move as handles (a D3D11 texture shared by handle), never as copied buffers through the
boundary.

## 3. How an app is reached, in the order it is needed

1. **DEX** (done): parse the file, resolve a method, interpret its bytecode. Slice 1 runs real
   d8 output, including a loop and a static call.
2. **Core library**: the app's own classes call `java.lang.*` immediately. Until `String`,
   `StringBuilder`, `Object`, boxed types, `ArrayList`/`HashMap`, `System.currentTimeMillis`,
   `Log` and exceptions exist, nothing runs. This is hand-written Rust, method by method, driven
   by what the target app actually calls.
3. **Native libraries**: parse the APK's `lib/x86_64/*.so`, map them with the shim's `mmap`,
   apply relocations, resolve imports (`memcpy`, `pthread_*`, `__android_log_print`, JNI entry
   points) against our shim, and expose them to DEX through `native` method binding.
4. **Framework**: the subset the target app uses. `Context`/`Application`, `Activity` lifecycle,
   `Resources` (binary XML + `resources.arsc`), `View`/`ViewGroup`, `WindowManager`, `Handler`/
   `Looper`, `SharedPreferences`, `SQLiteDatabase`, `HttpURLConnection`/`OkHttp` on real sockets
   with TLS, `NotificationManager`.
5. **Presentation**: inflate a layout, measure, layout, draw into a bitmap, present it.
6. **Input and IME**: pointer and key events, then text entry.
7. **Services and background work**: `Service`, alarms, and whatever the app uses to stay
   connected.
8. **WebView**, if the app needs it: this is a browser engine, so it is shimmed onto the
   Windows-native WebView2 rather than implemented. Not before rung 4.

## 4. The compatibility ladder

Each rung is a claim we are allowed to make. A rung is done only when its criterion is met on
the target machine, with the app version recorded.

| Rung | What it proves | Done when |
|---|---|---|
| 0 | Our loader and interpreter execute real DEX | A method produced by d8 returns the expected value for arithmetic, strings, branches, loops and static calls. **Met** (slice 1) |
| 1 | An app's own code runs | The target APK's `Application.onCreate` and a no-UI `Activity.onCreate` execute to completion, with no unimplemented opcode and no missing core-library method in the path |
| 2 | Pixels | A real app's Activity inflates its layout and draws, appears in a Win32 window, resizes, and responds to a mouse click that changes what is drawn |
| 3 | The target app's first screen | The app launches, shows its real first screen with live data from its backend, and scrolling and typing work |
| 4 | The target app usable | Log in, send and receive a message, background service stays alive, a notification appears |
| 5 | Not just this app | A second and third app reach rung 3, chosen from a named list, with failures classified |

Rung 2 is where the project stops being a demonstration. If the View/layout/draw path is not
real by then, nothing above it matters.

## 5. Refusal list

Part of the product, stated in the UI rather than discovered by the user:

- Games, and anything needing Vulkan or frame-accurate GLES.
- DRM-protected video and audio: no Widevine, no secure decode path.
- Anything requiring Google Play services: push, maps, Google sign-in, Play Integrity.
- 32-bit ARM apps, and 64-bit ARM-only apps until section 6 is answered.
- Apps that verify device integrity, or demand a CTS-approved build.
- Apps needing hardware we do not present: camera, cellular, Bluetooth, most sensors.
- Apps that require root.

## 6. The open question that changes the size of the project

If the target app ships `x86_64` native libraries, the work is what sections 1 to 4 describe.
If it is `arm64-v8a` only, every native call needs ARM64 to x64 translation, which is a second
project of comparable size. We will not link QEMU user-mode for it: that is GPL-2.0 and would
put this repository under GPL, which is the licensing trap we are avoiding. The decision waits
on the real APK's manifest and `lib/` contents, which is why the file was requested before any
of this was scoped further.

## 7. Verification, given we cannot run Android here

The machine that builds this has one CPU core and no hardware virtualisation, so no Android
guest can be booted and no Android app can be executed locally. Verification is therefore split
by what can be checked where:

- **Any machine, including CI on Linux**: `cargo test` plus the probe DEX. Slice 1 is exactly
  this: a real DEX built by `javac` and `d8`, executed by our interpreter, with assertions on
  the results. This runs headless and catches regressions in the loader and engine.
- **Windows CI (GitHub Actions `windows-latest`)**: build, run the same probe DEX, and later a
  headless window test that renders a layout offscreen and compares a hash.
- **The user's PC, which is the only place a window exists**: everything visual and interactive,
  at each rung, recorded with the app version, the exact commands, and a screenshot.
- **Human-only checks**: typing with a real IME, DPI scaling, window snapping, whether it feels
  fast.

A rung that has only been seen on CI is not a rung. The claim always names the machine.

## 8. Where this will hurt

1. **The core library is unbounded in principle.** Every app pulls a slightly different slice of
   `java.*`. The only thing that keeps it finite is driving it from one target app and refusing
   the rest until rung 5.
2. **No JIT at first.** Interpretation is slow. A chat app that scrolls a list will feel it. The
   JIT is a real project on its own and lands after rung 4, not before.
3. **Graphics fidelity.** Layout, text metrics, and draw behaviour differ from Android in ways
   that show up as subtly wrong UI rather than crashes, which is harder to test than a failure.
4. **ARM64.** Section 6. It can double the project and it is not in our control.
