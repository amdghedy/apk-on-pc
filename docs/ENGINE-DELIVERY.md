# Getting the emulator onto his PC

All numbers below were measured on a Linux box on 16 Dec 2026 by running
`engine-recipe/make-portable.sh` from an empty directory. The machine had network access and
nothing else: no cached installer, no previous build.

## What one command produces

```
./make-portable.sh            # 30 seconds, most of it the 190 MB download
```

1. Downloads `qemu-w64-setup-20261213.exe` (199,235,296 bytes) from
   `https://qemu.weilnetz.de/w64/qemu-w64-setup-20261213.exe`.
2. Fetches the distributor's published checksum from
   `https://qemu.weilnetz.de/w64/qemu-w64-setup-20261213.sha512` and refuses to continue unless
   it matches: `ab1bfb30…73bee` (SHA-512).
3. Unpacks the installer with 7-Zip. The installer is never executed, because its manifest
   demands administrator rights.
4. Trims it (see below).
5. Checks that every DLL the emulator imports is either in the folder or a Windows system DLL.
6. Writes `engine.zip`.

Result: **127 MB in 184 files**, and **engine.zip at 41 MB**.

## What the trim removed, and why it is safe

- Every `qemu-system-*` target except x86_64, plus the command line utilities (`qemu-img`,
  `qemu-nbd`, `qemu-edid`, `qemu-keymap`, `qemu-pr-helper`, `qemu-storage-daemon`,
  `qemu-bridge-helper`) and all `.pdb` symbol files.
- Ten DLLs the emulator cannot load: the ANGLE GLES/EGL stack (`libGLESv2*`, `libEGL*`,
  `libvk_swiftshader`, `libfeature_support`), `libjsoncpp` and `libVkICD_mock_icd`. The rule is
  mechanical: start at `qemu-system-x86_64.exe`, follow its import table through every DLL in
  the folder, and keep only what is reachable. That is `engine-recipe/trim-imports.py`.
  `SDL3.dll` is kept by hand because the display backend is loaded by name at run time and so
  never appears in an import table.
- Firmware for other machine types: `edk2-*.fd` (UEFI), `opensbi-*` (RISC-V), `skiboot` and
  `slof` (POWER), `openbios-*` (SPARC), `hppa-firmware`, `u-boot-*`, the Qualcomm Hexagon
  booters, device trees, translations and PXE option ROMs. The guest boots SeaBIOS
  (`share/bios-256k.bin`) on q35, which none of those serve.

What was deliberately kept: `bios-256k.bin`, the VGA BIOS images, `kvmvapic.bin`,
`linuxboot_dma.bin`, `multiboot_dma.bin`, the keymaps, `COPYING`, `COPYING.LIB`, and every DLL
in the emulator's import closure.

**Not verified by us:** that the trimmed folder still boots a guest. This box has one CPU core
and no `/dev/kvm`, so it cannot start a guest of any kind. The trim is justified by the import
graph and by which machine types the command line uses, not by a boot we watched.

## Delivery, three routes, in the order I would take them

### 1. The app fetches it itself (preferred)

The app downloads `engine.zip` over HTTPS from a release asset on his own GitHub repository,
verifies SHA-256, unpacks it with `Expand-Archive` (part of Windows PowerShell 5.1, no 7-Zip,
no admin), and starts. He never sees a 192 MB file and never assembles parts.

Why this works with nothing installed:

- `System.IO.Compression.ZipFile`, which `Expand-Archive` uses, ships with .NET Framework 4.5+,
  which every Windows 10 and 11 has.
- The payload is a plain zip, not the NSIS installer, so no 7-Zip is needed on his side.
- Downloading needs `System.Net.WebClient` and TLS 1.2, both present in 5.1. The app must set
  `[Net.ServicePointManager]::SecurityProtocol` explicitly, because 5.1's default can be older.
- A release asset on GitHub allows up to 2 GB per file, so 41 MB is not a constraint.

The one thing we cannot check from here is whether his laptop's network allows github.com. That
is why route 2 stays as the fallback, and why the window says which of the two it used.

### 2. One file over Telegram

At 41 MB the archive fits inside Telegram's 50 MB single-file limit. No splitting, no
reassembly, no `copy /b`, no multi-part archive. He saves it, right-clicks, Extract All, done.

### 3. Split into independent zips

Only if the archive grows past 50 MB again: two plain zips of ~21 MB, each holding a different
slice of the folder, both extracted into the same place. Windows Explorer extracts a plain zip
with no extra software. We would keep each part's own SHA-256 in the message so a bad download
is visible before he runs anything.

## The licence position

QEMU is GPLv2. Its own `COPYING` is in the folder, and the sentence that decides this case is in
section 3:

> If distribution of executable or object code is made by offering access to copy from a
> designated place, then offering equivalent access to copy the source code from the same place
> counts as distribution of the source code, even though third parties are not compelled to
> copy the source along with the object code.

So the release page that serves `engine.zip` must also serve the matching QEMU source archive,
and `engine/source.txt` records the exact upstream version. With that, shipping the binaries is
compliant. A bare link to qemu.org is not the same thing: the source has to be obtainable from
the same place.

Our own code stays separate: it launches `qemu-system-x86_64.exe` as its own process, passes a
command line, and links nothing from QEMU. That is aggregation, not a derived work, so the app
can be MIT while the emulator stays GPLv2.
