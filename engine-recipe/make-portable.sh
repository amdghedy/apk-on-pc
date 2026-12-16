#!/bin/bash
# Produces a trimmed, portable QEMU-for-Windows folder from Stefan Weil's installer,
# without running the installer (its manifest demands administrator rights).
#
# One command, from nothing:
#   ./make-portable.sh
#
# Requirements on the build machine: 7z (p7zip-full), curl, sha512sum, python3 (optional,
# for the completeness check). Works on any Linux box with network access.
set -euo pipefail

URL="https://qemu.weilnetz.de/w64/qemu-w64-setup-20261213.exe"
SHA512_URL="${URL%.exe}.sha512"   # note: Weil drops the .exe for the checksum file
# Published by the distributor next to the installer; re-checked at run time.
EXPECTED_SHA512="ab1bfb3038718415ca20fe1243ed5af6cd5aabd9a20884af003a2398361ce57a238e05377b80a1b0e077886bb26d8dbd162f40b9bd582b0c3b0f2b8cbca73bee"

WORK="${1:-$PWD/qemu-build}"
OUT="$WORK/portable"
INSTALLER="$WORK/qemu-w64-setup.exe"

RECIPE_DIR="$(cd "$(dirname "$0")" && pwd)"

say() { printf '%s\n' "$*"; }
die() { printf 'ERROR: %s\n' "$*" >&2; exit 1; }

# ---- dependencies ----------------------------------------------------------
command -v curl >/dev/null || die "curl is missing (apt-get install curl)"
command -v sha512sum >/dev/null || die "sha512sum is missing (coreutils)"
command -v 7z >/dev/null || die "7z is missing. Install p7zip-full (apt-get install p7zip-full). The reduced 7za cannot read NSIS installers, so the full 7z is required."

mkdir -p "$WORK"

# ---- download --------------------------------------------------------------
if [ -f "$INSTALLER" ]; then
    say "using existing installer: $INSTALLER"
else
    say "downloading $URL"
    start=$(date +%s)
    curl -fL --retry 2 --progress-bar -o "$INSTALLER.part" "$URL" || die "download failed: $URL"
    mv "$INSTALLER.part" "$INSTALLER"
    say "downloaded in $(( $(date +%s) - start ))s: $(stat -c%s "$INSTALLER") bytes"
fi

# ---- verify against the distributor's published checksum --------------------
PUBLISHED=""
if ! PUBLISHED=$(curl -fsSL --max-time 60 "$SHA512_URL" 2>/dev/null | awk '{print $1}'); then
    PUBLISHED=""
fi
[ -n "${PUBLISHED:-}" ] || die "could not fetch the published checksum from $SHA512_URL (network or upstream change); refusing to continue without verification"
ACTUAL=$(sha512sum "$INSTALLER" | awk '{print $1}')
say "published sha512: $PUBLISHED"
say "actual    sha512: $ACTUAL"
[ "$PUBLISHED" = "$ACTUAL" ] || die "checksum mismatch against the distributor's published file: got $ACTUAL"
if [ -n "$EXPECTED_SHA512" ] && [ "$EXPECTED_SHA512" != "$ACTUAL" ]; then
    die "checksum differs from the value recorded in this script. Upstream rebuilt the file; update EXPECTED_SHA512 after checking the change."
fi
say "checksum verified against the distributor's published value"

# ---- unpack without running the installer ---------------------------------
say "unpacking (the installer itself is never executed)"
rm -rf "$OUT"
mkdir -p "$OUT"
7z x -y -o"$OUT" "$INSTALLER" > /dev/null || die "7z could not unpack the installer"

# ---- trim to what an x86_64 BIOS boot with the SDL window needs ------------
say "trimming to x86_64 only"
cd "$OUT"
for f in qemu-system-*; do
    case "$f" in
        qemu-system-x86_64.exe) ;;
        *) rm -f "$f" ;;
    esac
done
rm -f qemu-img.exe qemu-io.exe qemu-nbd.exe qemu-edid.exe qemu-keymap.exe
rm -f qemu-pr-helper.exe qemu-storage-daemon.exe qemu-bridge-helper.exe
rm -f ./*.pdb
rm -rf '$PLUGINSDIR' share/doc share/icons share/applications share/man

say "trimming firmware that belongs to other machine types"
rm -rf share/dtb share/locale
rm -f share/edk2-*.fd share/efi-*.rom share/opensbi-*.bin share/skiboot.lid
rm -f share/openbios-* share/slof.bin share/hppa-firmware* share/u-boot*
rm -f share/hexagon_* share/hexagon-* share/trace-events-all share/*.mo
rm -f share/s390-* share/sparc* share/ppc* share/mips* share/arm* share/aarch64*

say "trimming DLLs the emulator cannot load"
python3 "$RECIPE_DIR/trim-imports.py" "$OUT" --apply | tail -4
cd - > /dev/null

# ---- report ----------------------------------------------------------------
BYTES=$(du -sb "$OUT" | awk '{print $1}')
FILES=$(find "$OUT" -type f | wc -l)
say ""
say "portable folder: $OUT"
say "size: $((BYTES / 1048576)) MB in $FILES files"
say "main binary: $(stat -c%s "$OUT/qemu-system-x86_64.exe") bytes"

CHECK="$RECIPE_DIR/check-portable.py"
if [ -f "$CHECK" ] && command -v python3 >/dev/null; then
    say ""
    say "completeness check:"
    python3 "$CHECK" "$OUT"
else
    say "completeness check skipped (python3 or check-portable.py not found)"
fi

ZIP="$WORK/engine.zip"
say ""
say "zipping (the file the app downloads)"
rm -f "$ZIP"
( cd "$WORK" && zip -9 -q -r "$ZIP" portable )
say "engine.zip: $(( $(stat -c%s "$ZIP") / 1048576 )) MB  sha256 $(sha256sum "$ZIP" | awk '{print $1}')"
say ""
say "next: put this folder in the product as 'qemu', with the Bliss iso beside it."
