# Building the Rust build

One command produces one executable. This is the recipe that has actually been used, with the
error message each piece prevents.

## Toolchain

- Rust 1.100.1 (`cargo` and `rustc` from rustup).
- Target: `rustup target add x86_64-pc-windows-gnu`.
- A MinGW-w64 toolchain for the CRT objects and the static import libraries. On the build machine
  it is an extracted `mingw64/` folder; it is not installed system-wide and nothing is added to
  `PATH`.

```sh
cargo build -p droiddock-app --target x86_64-pc-windows-gnu --release
```

The result is `target/x86_64-pc-windows-gnu/release/droiddock.exe`.

## The linker recipe

`rust-lld` links it. The two directories and the three CRT objects below are what make that work
without a MinGW `gcc` on `PATH`. Copy `.cargo/config.toml.example` to `.cargo/config.toml` and put
your own MinGW path in it.

```toml
[target.x86_64-pc-windows-gnu]
linker = "rust-lld"
rustflags = [
  "-L", "/path/to/mingw64/x86_64-w64-mingw32/lib",
  "-L", "/path/to/mingw64/lib/gcc/x86_64-w64-mingw32/16.2.0",
  "-C", "target-feature=+crt-static",
  "-C", "link-arg=/path/to/mingw64/x86_64-w64-mingw32/lib/crt2.o",
  "-C", "link-arg=/path/to/mingw64/lib/gcc/x86_64-w64-mingw32/16.2.0/crtbegin.o",
  "-C", "link-arg=/path/to/mingw64/lib/gcc/x86_64-w64-mingw32/16.2.0/crtend.o",
]
```

What each piece is for, from the failures it fixes:

| Piece | Without it |
| --- | --- |
| `linker = "rust-lld"` | no linker is found for the target |
| `-L .../x86_64-w64-mingw32/lib` | `unable to find library -lmingw32`, `-lmsvcrt` |
| `-L .../gcc/.../16.2.0` | `unable to find library -lgcc_eh` |
| `+crt-static` | the executable wants `msvcrt.dll`-style runtime DLLs next to it |
| `crt2.o` | `undefined symbol: mainCRTStartup` |
| `crtbegin.o`, `crtend.o` | `undefined symbol: __mingw_vfprintf` and friends |

The version number in the gcc path (`16.2.0`) belongs to the toolchain, not to this project.

## Tests

Everything except the window builds and tests on the build machine (Linux):

```sh
cargo test --workspace --exclude droiddock-app
```

`droiddock-app` is excluded because `native-windows-gui` is a Windows-only crate; it only builds
for the Windows target. The architecture check that guards the window lives in
`droiddock-backends/tests/no_qemu_in_app.rs` and runs here, on Linux, by reading the manifests.

## The Media Foundation decoder

`droiddock-mf` decodes the helper's H.264 stream with the decoder Windows already ships. It uses
no wrapper crate. The `windows` crate cannot be built here at all: its build runs
`x86_64-w64-mingw32-dlltool`, which this box refuses (`Permission denied (os error 13)`), and
`kind = "raw-dylib"` hits the same wall because Rust implements it on the GNU target by generating
a `.def` and calling dlltool.

What does work is linking against the import libraries MinGW already provides, and writing the COM
calls ourselves:

```rust
#[link(name = "ole32")]   // libole32.a, from the mingw64 folder
unsafe extern "system" { fn CoCreateInstance(/* ... */) -> i32; }

#[link(name = "mfplat")]  // libmfplat.a
unsafe extern "system" { fn MFStartup(version: u32, flags: u32) -> i32; }
```

Every GUID and error code in `mf_raw.rs` was read out of the MinGW headers on disk (`mfapi.h`,
`wmcodecdsp.h`, `mferror.h`), not from memory, and each constant says which. The decoder itself is
created at runtime by its CLSID, so `msmpeg2vdec.dll` never appears in the import table: that is
also why the exe starts on a machine that has no decoder, and reports its absence in a sentence.

## What the executable is

- PE32+, x86-64, subsystem `WINDOWS_GUI` (2), so double-clicking it does not open a console.
- Statically linked C runtime: no redistributable to install.
- It imports only what Windows already has: `KERNEL32`, `USER32`, `GDI32`, `COMCTL32`, `OLE32`,
  `ntdll`, `bcryptprimitives` and the `api-ms-win-crt-*` shims.
- Unsigned. Windows SmartScreen will warn the first time it runs.
- No administrator rights, no installer, no registry writes. Delete the folder to remove it.

Check those facts yourself:

```sh
python3 - <<'PY'
import struct
d = open("target/x86_64-pc-windows-gnu/release/droiddock.exe", "rb").read()
pe = struct.unpack_from("<I", d, 0x3c)[0]
print("subsystem", struct.unpack_from("<H", d, pe + 24 + 68)[0], "(2 = GUI)")
print("size", len(d))
PY
```

## The PowerShell build still works

`app/` is untouched and still the more complete program: it has the Store, the engine installer and
78 passing checks. The Rust build is the one that is being carried forward.
