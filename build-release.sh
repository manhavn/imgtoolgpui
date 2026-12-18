#!/usr/bin/env bash
# Native package build. GPUI native dependencies must be installed for the host.
set -euo pipefail
PROJECT_NAME="imgtoolgpui"
BIN_NAME="imgtoolgpui"
TARGET="${TARGET:-$(rustc -vV | sed -n 's/^host: //p')}"
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
mkdir -p release
cargo build --release --target "$TARGET"
if [[ "$TARGET" == *linux* ]]; then
  sh "$ROOT_DIR/scripts/stage-linux-libs.sh" "$TARGET" "target/$TARGET/release"
fi
if [[ "$TARGET" == *windows* ]]; then
  BIN_PATH="target/$TARGET/release/$BIN_NAME.exe"
  ZIP_FILE="release/$PROJECT_NAME-$TARGET.zip"
  python3 - "$BIN_PATH" "$ZIP_FILE" <<'PY'
from pathlib import Path
import sys,zipfile
src,dest=map(Path,sys.argv[1:])
with zipfile.ZipFile(dest, 'w', zipfile.ZIP_DEFLATED) as z:
    z.write(src,src.name)
print(dest)
PY
elif [[ "$TARGET" == *linux* ]]; then
  tar -C "target/$TARGET/release" -czf "release/$PROJECT_NAME-$TARGET.tar.gz" "$BIN_NAME" lib
else
  tar -C "target/$TARGET/release" -czf "release/$PROJECT_NAME-$TARGET.tar.gz" "$BIN_NAME"
fi
( cd release && for f in *.tar.gz *.zip; do
    [[ -f "$f" ]] || continue
    if command -v sha256sum >/dev/null 2>&1; then sha256sum "$f";
    else shasum -a 256 "$f"; fi
  done ) > release/SHA256SUMS.txt
printf 'Release archives: %s\n' "$(pwd)/release"
