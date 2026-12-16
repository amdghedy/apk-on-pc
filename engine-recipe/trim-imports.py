#!/usr/bin/env python3
"""Deletes every DLL in the portable folder that the emulator cannot load.

The rule is mechanical, not a guess: start at qemu-system-x86_64.exe, read its
import table, follow every DLL that is present in the folder, and repeat. Anything
outside that set is a DLL for a code path this build never takes (GTK's GUI, the
AV1/JPEG-XL image decoders, ANGLE's GLES backends, the arm and riscv targets' helpers).
Delay-loaded imports are not followed, because Windows only resolves them when the
code path is entered.

Usage:  ./trim-imports.py <portable-folder> [--apply]
"""
import os
import struct
import sys


def pe_imports(path):
    with open(path, "rb") as f:
        data = f.read()
    if data[:2] != b"MZ":
        return []
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe:pe + 4] != b"PE\0\0":
        return []
    nsec = struct.unpack_from("<H", data, pe + 6)[0]
    opt = pe + 24
    magic = struct.unpack_from("<H", data, opt)[0]
    dd = opt + (112 if magic == 0x20B else 96)
    imp_rva = struct.unpack_from("<I", data, dd + 8)[0]
    if imp_rva == 0:
        return []
    sec = opt + struct.unpack_from("<H", data, pe + 20)[0]
    sections = []
    for i in range(nsec):
        s = sec + i * 40
        va = struct.unpack_from("<I", data, s + 12)[0]
        raw_size = struct.unpack_from("<I", data, s + 16)[0]
        raw_ptr = struct.unpack_from("<I", data, s + 20)[0]
        sections.append((va, raw_size, raw_ptr))

    def off(rva):
        for va, size, ptr in sections:
            if va <= rva < va + size:
                return ptr + (rva - va)
        return None

    out = []
    p = off(imp_rva)
    if not p:
        return []
    while p:
        name_rva = struct.unpack_from("<I", data, p + 12)[0]
        if name_rva == 0:
            break
        np = off(name_rva)
        if not np:
            break
        end = data.index(b"\0", np)
        out.append(data[np:end].decode("ascii", "replace").lower())
        p += 20
    return out


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        return 1
    folder = sys.argv[1]
    apply = "--apply" in sys.argv
    dlls = {f.lower(): f for f in os.listdir(folder)
            if f.lower().endswith(".dll") and os.path.isfile(os.path.join(folder, f))}

    # The display backend is loaded by name at run time, so it never appears in an
    # import table. Keep it by hand; without it there is no window.
    always_keep = [n for n in dlls if n.startswith("sdl")]

    roots = [f for f in os.listdir(folder) if f.lower().endswith(".exe")]
    keep, seen, queue = set(), set(), []
    for r in roots:
        for imp in pe_imports(os.path.join(folder, r)):
            if imp in dlls:
                queue.append(imp)
    queue.extend(always_keep)
    while queue:
        name = queue.pop()
        if name in seen:
            continue
        seen.add(name)
        keep.add(name)
        for imp in pe_imports(os.path.join(folder, dlls[name])):
            if imp in dlls and imp not in seen:
                queue.append(imp)

    drop = sorted(set(dlls) - keep)
    saved = sum(os.path.getsize(os.path.join(folder, dlls[d])) for d in drop)
    print(f"dlls in folder : {len(dlls)}")
    print(f"reachable from the emulator : {len(keep)}")
    print(f"not reachable              : {len(drop)}  ({saved / 1048576:.1f} MB)")
    for d in drop:
        print(f"  drop {dlls[d]:40s} {os.path.getsize(os.path.join(folder, dlls[d])) / 1048576:6.1f} MB")
    if apply:
        for d in drop:
            os.remove(os.path.join(folder, dlls[d]))
        print(f"removed {len(drop)} files")
    else:
        print("(dry run: add --apply to delete)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
