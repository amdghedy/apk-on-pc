#!/usr/bin/env python3
"""Splits the portable emulator folder into plain zips small enough to hand over.

Each part is an ordinary zip holding a different slice of the same tree, all rooted at
`qemu/`. Extracting every part into the product folder rebuilds one `qemu` folder. No
multi-part archive, no 7-Zip, no reassembly step: Windows Explorer extracts each part.

Files are balanced by size across the parts, and each part is checked to be under a hard
ceiling (default 24 MiB) so it can be uploaded or sent where a 25 MiB limit applies.

Usage:  ./split-engine.py <portable-folder> <out-dir> [parts] [--max-mib N]
Prints a JSON manifest on stdout: name, bytes, sha256, file count per part.
"""
import hashlib
import json
import os
import sys
import zipfile

ROOT_NAME = "qemu"
PREFIX = os.environ.get("PART_PREFIX", "droiddock-engine")


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    if len(args) < 2:
        print(__doc__)
        return 1
    folder, outdir = args[0], args[1]
    parts = int(args[2]) if len(args) > 2 else 2
    max_mib = 24.0
    for i, a in enumerate(sys.argv):
        if a == "--max-mib":
            max_mib = float(sys.argv[i + 1])
    os.makedirs(outdir, exist_ok=True)

    files = []
    for base, _dirs, names in os.walk(folder):
        for n in names:
            full = os.path.join(base, n)
            rel = os.path.relpath(full, folder).replace(os.sep, "/")
            files.append((rel, full, os.path.getsize(full)))
    if not files:
        print("nothing to split", file=sys.stderr)
        return 1

    # Balance by uncompressed size: biggest files first, into the lightest part.
    files.sort(key=lambda t: -t[2])
    bins = [[] for _ in range(parts)]
    loads = [0] * parts
    for rel, full, size in files:
        i = loads.index(min(loads))
        bins[i].append((rel, full, size))
        loads[i] += size

    manifest = []
    for idx, group in enumerate(bins, start=1):
        name = f"{PREFIX}-{idx}of{parts}.zip"
        path = os.path.join(outdir, name)
        with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            for rel, full, _size in group:
                z.write(full, f"{ROOT_NAME}/{rel}")
        size = os.path.getsize(path)
        if size > max_mib * 1048576:
            print(f"{name} is {size / 1048576:.1f} MB, over the {max_mib:.0f} MiB ceiling; "
                  f"use more parts", file=sys.stderr)
            return 2
        with zipfile.ZipFile(path) as z:
            count = len(z.namelist())
        manifest.append({"name": name, "bytes": size, "sha256": sha256(path),
                         "files": count})
        print(f"{name}: {size / 1048576:.1f} MB, {count} files", file=sys.stderr)

    total = sum(m["bytes"] for m in manifest)
    print(f"total: {total / 1048576:.1f} MB in {len(manifest)} parts", file=sys.stderr)
    print(json.dumps(manifest, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
