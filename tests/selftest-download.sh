#!/bin/bash
# Runs the whole test suite, including a real download over HTTP from a local server,
# so the fetch, checksum and unpack path is exercised end to end rather than described.
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
PRODUCT="$(dirname "$HERE")"
PWSH="${PWSH:-pwsh}"
PARTS="${PARTS:-/tmp/release}"
PORT="${PORT:-8765}"
BADPORT=$((PORT + 1))

if [ ! -d "$PARTS" ]; then
  echo "no parts in $PARTS: run engine-recipe/split-engine.py first" >&2
  exit 1
fi

mkdir -p /tmp/parts-bad && rm -f /tmp/parts-bad/*
cp "$PARTS"/*.zip /tmp/parts-bad/
# Flip one byte in the second part so its SHA-256 no longer matches.
python3 - "$PARTS" /tmp/parts-bad <<'PY'
import sys, os, glob
src, dst = sys.argv[1], sys.argv[2]
parts = sorted(glob.glob(os.path.join(dst, '*.zip')))
part2 = parts[1]
data = bytearray(open(part2, 'rb').read())
data[len(data) // 2] ^= 0xFF
open(part2, 'wb').write(data)
print('corrupted', os.path.basename(part2))
PY

python3 -m http.server "$PORT" --directory "$PARTS" >/tmp/partserver.log 2>&1 &
S1=$!
python3 -m http.server "$BADPORT" --directory /tmp/parts-bad >/tmp/partserver-bad.log 2>&1 &
S2=$!
trap 'kill $S1 $S2 2>/dev/null' EXIT
sleep 2

"$PWSH" -NoProfile -File "$HERE/Test-Core.ps1" \
  -ProductRoot "$PRODUCT" \
  -PartServerUrl "http://127.0.0.1:$PORT" \
  -BadPartServerUrl "http://127.0.0.1:$BADPORT" \
  -PartsDir "$PRODUCT/engine-parts"
rc=$?
echo "exit=$rc"
exit $rc
