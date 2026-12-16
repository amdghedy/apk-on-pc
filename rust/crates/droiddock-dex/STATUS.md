# apkrun: status and handover note

**What this is.** A Rust crate that loads a real Android DEX file, executes its bytecode with
our own interpreter, and routes host services (memory, protection changes, clock, stdout)
through our own system layer with separate Linux and Windows implementations. It was built as
the first vertical slice of a from-zero Android app runtime: the smallest thing that proves the
core claim, with no window, no graphics and no Android framework. It has zero external crate
dependencies, about 650 lines of Rust plus a build script that generates the test DEX with
`javac` and `d8`.

**What it actually does, verified.** `tools/mkdex.sh` compiles `Probe.java` and runs `d8` to
produce a 952-byte DEX (version 039). `apkrun probe/dex/classes.dex` parses that file (17
strings, 5 types, 5 protos, 7 methods, 1 class) and executes six cases, all passing:
`answer()` = 42, `add(2,3)` = 5, `mul(6,7)` = 42, `greet()` = "hello from dex" via the string
table, `sumTo(10)` = 55 and `sumTo(100)` = 5050. The last two exercise a real loop over
`const/4`, `add-int/lit8`, `add-int/2addr`, `if-le` and `goto`. The host shim allocates 4 KiB,
fills it, re-protects it executable, verifies and frees it; the monotonic clock advances; a
write reaches stdout. Total: 466 interpreter steps, printed on the last line.

**What it does not do, and must not be mistaken for.** This is not ART and it runs no real app.
There is no class loading beyond the single parsed file, no garbage collector, no exception
handling, no objects other than host strings, no JNI, no native library loading, no framework,
no graphics. The opcode set is the small subset `javac` and `d8` emit for straight-line code,
integer arithmetic, string constants, branches and static calls; anything else stops with
"unimplemented opcode". Object references are host `String`s, not heap objects with headers.
Consequently the "all checks passed" line at the end means the skeleton works, not that any
Android application can run.

**Windows status.** `cargo check --target x86_64-pc-windows-gnu` passes, so the Windows branch
of the shim (`VirtualAlloc`, `VirtualFree`, `VirtualProtect`, `QueryPerformanceCounter` against
kernel32) type-checks. No Windows binary was produced: the build machine had no Linux-hosted
mingw cross-compiler and `rust-lld` lacked the mingw import libraries. Nothing has been executed
on Windows. On a Windows machine with the GNU or MSVC Rust toolchain, `cargo run --release --
probe/dex/classes.dex` should print the same results, and that is the first thing to check.

**Where the design is written down.** `docs/ARCHITECTURE.md` holds the process model, the
Rust/C++ boundary, the order in which DEX, native libraries and the framework get reached, the
compatibility ladder with its done-criteria, the refusal list, the verification split by
machine, and the ARM64 question that can double the size of the project. Read that before
changing anything here; this crate is rung 0 of that ladder and nothing more.
