# Provenance and clean-room status

This file records, component by component, what was written here and what was read while
writing it. It is deliberately not a claim of purity. If something was shaped by having read
another project, it says so.

## What is in this repository that we did not write

Exactly one thing: `engine-parts/`, three zip archives holding the QEMU emulator built for
Windows by Stefan Weil, plus the licence texts that travel inside them (`qemu/COPYING`,
`qemu/COPYING.LIB`, `qemu/share/edk2-licenses.txt`, `qemu/README.rst`). QEMU is GPLv2. The
source pointer and the written offer are in `NOTICE.md`, `engine/source.json` and the release
notes. Nothing else in the tree came from anywhere else.

Also generated rather than authored: `helper/debug.keystore` (a throwaway signing key made with
`keytool`) and `helper/apkpc-helper.apk` (built from the source in `helper/app/`).

## What was read, and what came of it

| Source | What it is | What it was used for | Code carried over |
| --- | --- | --- | --- |
| AOSP `android11-release` sources | Apache-2.0 | The feasibility finding that an ordinary APK cannot launch another app onto a virtual display it owns: `ActivityStackSupervisor`, `DisplayManagerService`, the `Shell` app's manifest. Read to answer a question about permissions. | None. No AOSP code is in this repository, and no AOSP code was copied or adapted. |
| developer.android.com | Documentation | MediaProjection, MediaCodec, adb, the platform behaviour described in `docs/` and the runbook. | None. |
| QEMU documentation and its command line | Documentation | Which flags a headless x86_64 BIOS boot needs, and what `-display sdl` requires. | None. |
| The PE/COFF format, the Android binary XML format, the zip format | Published specifications | `engine-recipe/check-portable.py`, `engine-recipe/trim-imports.py` and the manifest reader in `app/Core.ps1` were written from the format descriptions. The manifest reader was tested against a real APK and reproduces its package name, versions, minSdk and launcher activity. | None. |
| `Mubarrat/WinAnd` (MIT) | Another project's source | Read earlier in this project, at the parent's direction, while assessing whether to build on an existing approach rather than start from nothing. It is a Go launcher. | **None.** This repository contains no Go, and no file, function, structure or identifier was taken from it. The design here was specified afterwards by the parent, not derived from that reading. |
| `win.apk`, `Mac.apk` (AGPL-3.0) | Another project's metadata | Their public metadata only: licence, description, repository layout as listed by the API. Their source was never read, by explicit instruction, because of the licence and because the user excluded them. | None. |

## Where that leaves the clean-room question

Strict clean room means the implementer never saw another implementation. That is not true here:
`Mubarrat/WinAnd` was read earlier in the project, before this code was written, and this
document says so rather than claiming otherwise. What is true is narrower and checkable: no line
of this repository was copied, transcribed, adapted or translated from it or from any other
project, and the components most likely to be accused of it are small, readable and written
against published specifications:

- the APK manifest reader in `app/Core.ps1` reads the documented binary XML chunk format;
- `engine-recipe/check-portable.py` and `trim-imports.py` read the documented PE import table;
- `engine/probe.ps1` is a line-oriented socket client for a protocol this project defined in
  `helper/`;
- `app/Main.ps1` and `app/MainWindow.xaml` are a WPF window with no borrowed markup.

If a strict clean room is required, the honest way to get one is a rewrite of `app/Core.ps1`
by someone who has not read any of the projects above, working from this repository's tests.
The tests are the specification: 61 checks that describe the behaviour without describing any
other implementation.

## What the app does with the emulator, in one sentence

The app starts `qemu-system-x86_64.exe` as a separate program, passes it a command line, and
reads nothing back except its exit status, so the app is not a derived work of QEMU and stays
MIT, while QEMU keeps its own GPLv2 licence and its source pointer travels beside its binaries.
