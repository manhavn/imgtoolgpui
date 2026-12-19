#!/bin/sh
# Copy the non-system Linux GUI runtime libraries next to the binary so release
# archives work on machines without the X11/XKB/Wayland runtime packages.
#
# The binary is built with DT_RPATH `$ORIGIN/lib` (see build.rs). Libraries are
# copied dereferenced under their SONAME and every non-system DT_NEEDED
# dependency is pulled in transitively.
set -eu

if [ "$#" -lt 2 ]; then
  echo "usage: $0 <target-triple> <dest-dir> [lib-dir ...]" >&2
  exit 2
fi

if ! command -v readelf >/dev/null 2>&1; then
  echo "stage-linux-libs: readelf is required to resolve library dependencies" >&2
  exit 1
fi

TARGET="$1"
DEST="$2"
shift 2

case "$TARGET" in
  x86_64-*linux*) ARCH=x86_64 ;;
  aarch64-*linux*) ARCH=aarch64 ;;
  *) echo "stage-linux-libs: unsupported target: $TARGET" >&2; exit 1 ;;
esac

case "$TARGET" in
  *-musl) LIBC=musl ;;
  *) LIBC=gnu ;;
esac

if [ "$#" -gt 0 ]; then
  SEARCH_DIRS="$*"
else
  SEARCH_DIRS=""
  if [ -n "${LD_LIBRARY_PATH:-}" ]; then
    SEARCH_DIRS="$(printf '%s' "$LD_LIBRARY_PATH" | tr ':' ' ')"
  fi
  if [ "$ARCH" = "x86_64" ]; then
    SEARCH_DIRS="$SEARCH_DIRS /usr/lib/x86_64-linux-gnu /lib/x86_64-linux-gnu /usr/lib64 /usr/lib /lib"
  else
    SEARCH_DIRS="$SEARCH_DIRS /usr/lib/aarch64-linux-gnu /lib/aarch64-linux-gnu /usr/lib64 /usr/lib /lib"
  fi
fi

find_lib() {
  _name="$1"
  for _dir in $SEARCH_DIRS; do
    [ -n "$_dir" ] || continue
    if [ -f "$_dir/$_name" ]; then
      printf '%s\n' "$_dir/$_name"
      return 0
    fi
  done
  return 1
}

is_system_lib() {
  case "$1" in
    ld-linux*.so.*|ld-musl-*.so.1)
      return 0 ;;
  esac
  if [ "$LIBC" = "gnu" ]; then
    case "$1" in
      libc.so.6|libm.so.6|libdl.so.2|libpthread.so.0|librt.so.1|libresolv.so.2|libutil.so.1|libanl.so.1|libgcc_s.so.1)
        return 0 ;;
    esac
  else
    case "$1" in
      libc.so|libc.musl-*.so.1)
        return 0 ;;
    esac
  fi
  return 1
}

# Required root libraries: the X11 keyboard stack used by GPUI.
#   imgtoolgpui -> libxkbcommon-x11.so.0, libxkbcommon.so.0, libxcb.so.1
REQUIRED="libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb.so.1"

# Do NOT bundle libwayland-client.so.0 or other Wayland libraries. The binary
# embeds DT_RPATH=$ORIGIN/lib, which glibc applies transitively to every
# dlopen'ed dependency, including Mesa Vulkan/EGL drivers. Bundled older
# Wayland clients shadow the system one for those drivers and leave the app
# hanging without ever presenting a window. Wayland sessions always ship a
# compatible system libwayland-client (it is part of the display server stack).
OPTIONAL=""

# musl has no base libgcc_s; the dynamically linked musl build needs it.
if [ "$LIBC" = "musl" ]; then
  REQUIRED="$REQUIRED libgcc_s.so.1"
fi

STAGE="$DEST/lib.tmp"
QUEUE="$STAGE.queue"
SEEN="$STAGE.seen"
rm -rf "$STAGE" "$QUEUE" "$SEEN"
mkdir -p "$STAGE"
: > "$QUEUE"
: > "$SEEN"

missing=""
for name in $REQUIRED $OPTIONAL; do
  if [ -n "$(find_lib "$name" || true)" ]; then
    printf '%s\n' "$name" >> "$QUEUE"
    continue
  fi
  case " $REQUIRED " in
    *" $name "*)
      missing="$missing $name" ;;
  esac
done

if [ -n "$missing" ]; then
  rm -rf "$STAGE" "$QUEUE" "$SEEN"
  echo "stage-linux-libs: missing required libraries:$missing" >&2
  exit 1
fi

while [ -s "$QUEUE" ]; do
  name="$(sed -n '1p' "$QUEUE")"
  sed '1d' "$QUEUE" > "$QUEUE.new"
  mv "$QUEUE.new" "$QUEUE"

  is_system_lib "$name" && continue
  if grep -Fxq "$name" "$SEEN"; then
    continue
  fi
  printf '%s\n' "$name" >> "$SEEN"

  src="$(find_lib "$name" || true)"
  if [ -z "$src" ]; then
    rm -rf "$STAGE" "$QUEUE" "$SEEN"
    echo "stage-linux-libs: missing dependency: $name" >&2
    exit 1
  fi
  cp -L "$src" "$STAGE/$name"
  chmod 0644 "$STAGE/$name"

  deps="$(readelf -d "$src" 2>/dev/null | sed -n 's/.*(NEEDED).*\[\(.*\)\].*/\1/p')"
  for dep in $deps; do
    if ! grep -Fxq "$dep" "$SEEN"; then
      printf '%s\n' "$dep" >> "$QUEUE"
    fi
  done
done

rm -f "$QUEUE" "$SEEN"
mv "$STAGE" "$DEST/lib"
printf 'Staged %s bundled libraries in %s/lib\n' "$(ls "$DEST/lib" | wc -l | tr -d ' ')" "$DEST"
