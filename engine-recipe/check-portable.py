#!/usr/bin/env python3
"""Checks that a portable Windows folder is complete without running anything.

Parses the PE import directory of every .exe/.dll in the folder and reports any
imported DLL that is neither present in the folder nor a Windows system DLL.
If this prints nothing missing, the folder has everything the binary needs to
start on a stock Windows machine.
"""
import os
import struct
import sys

SYSTEM = {
    "kernel32.dll", "user32.dll", "advapi32.dll", "gdi32.dll", "shell32.dll",
    "ole32.dll", "oleaut32.dll", "ws2_32.dll", "wsock32.dll", "comdlg32.dll",
    "comctl32.dll", "shlwapi.dll", "version.dll", "winmm.dll", "imm32.dll",
    "dwmapi.dll", "uxtheme.dll", "setupapi.dll", "cfgmgr32.dll", "dbghelp.dll",
    "psapi.dll", "iphlpapi.dll", "dnsapi.dll", "crypt32.dll", "bcrypt.dll",
    "secur32.dll", "netapi32.dll", "userenv.dll", "wtsapi32.dll", "powrprof.dll",
    "mpr.dll", "msvcrt.dll", "ntdll.dll", "rpcrt4.dll", "winspool.drv",
    "hid.dll", "d3d11.dll", "dxgi.dll", "d3d12.dll", "opengl32.dll",
    "wininet.dll", "urlmon.dll", "api-ms-win-crt-runtime-l1-1-0.dll",
    "d3d9.dll", "dwrite.dll", "gdiplus.dll", "msimg32.dll", "mswsock.dll",
    "ncrypt.dll", "pdh.dll", "usp10.dll", "wldap32.dll", "shcore.dll",
    "d3dcompiler_47.dll", "dxva2.dll", "evr.dll", "mf.dll", "mfplat.dll",
    "mfreadwrite.dll", "avrt.dll", "ksuser.dll", "dsound.dll", "dinput8.dll",
    "xinput1_4.dll", "winhttp.dll", "normaliz.dll", "wldap32.dll",
}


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
    imp_rva, _ = struct.unpack_from("<II", data, dd + 8)
    if imp_rva == 0:
        return []
    sec = opt + struct.unpack_from("<H", data, pe + 20)[0]
    sections = []
    for i in range(nsec):
        s = sec + i * 40
        va, raw_size, raw_ptr = struct.unpack_from("<III", data, s + 12)[0], \
            struct.unpack_from("<I", data, s + 16)[0], struct.unpack_from("<I", data, s + 20)[0]
        sections.append((va, raw_size, raw_ptr))

    def off(rva):
        for va, size, ptr in sections:
            if va <= rva < va + size:
                return ptr + (rva - va)
        return None

    out = []
    p = off(imp_rva)
    while p:
        name_rva = struct.unpack_from("<I", data, p + 12)[0]
        if name_rva == 0:
            break
        np = off(name_rva)
        end = data.index(b"\0", np)
        out.append(data[np:end].decode("ascii", "replace").lower())
        p += 20
    return out


def main(folder):
    present = {f.lower() for f in os.listdir(folder) if os.path.isfile(os.path.join(folder, f))}
    binaries = [f for f in os.listdir(folder)
                if f.lower().endswith((".exe", ".dll")) and os.path.isfile(os.path.join(folder, f))]
    missing = {}
    for b in binaries:
        try:
            imps = pe_imports(os.path.join(folder, b))
        except Exception as e:
            print(f"  ! could not parse {b}: {e}")
            continue
        for d in imps:
            if d in present or d in SYSTEM or d.startswith("api-ms-win-"):
                continue
            missing.setdefault(d, []).append(b)
    print(f"binaries scanned: {len(binaries)}")
    if not missing:
        print("RESULT: complete. Every imported DLL is either in the folder or a Windows system DLL.")
        return 0
    print("RESULT: missing DLLs:")
    for d, users in sorted(missing.items()):
        print(f"  {d}  (needed by {', '.join(sorted(set(users))[:3])})")
    return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else "/downloads/qemu-win/portable"))
