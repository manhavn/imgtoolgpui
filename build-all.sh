#!/usr/bin/env bash
set -euo pipefail

PROJECT_NAME="imgtoolgpui"
BIN_NAME="imgtoolgpui"
ARM64_IMAGE="imgtoolgpui-cross-arm64:bookworm"
MUSL_HASH="$(sha256sum docker/Dockerfile.linux-musl 2>/dev/null | cut -c1-8 || shasum -a 256 docker/Dockerfile.linux-musl | cut -c1-8)"
MUSL_IMAGE="imgtoolgpui-cross-musl:alpine-${MUSL_HASH}"

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT_DIR"

mkdir -p release

HOST_OS="$(uname -s)"
HOST_ARCH="$(uname -m)"

BUILT_TARGETS=()
SKIPPED_TARGETS=()

detect_container_engine() {
  if [[ -n "${CONTAINER_ENGINE:-}" ]]; then
    printf '%s\n' "$CONTAINER_ENGINE"
    return 0
  fi
  if command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1; then
    printf 'docker\n'
    return 0
  fi
  if command -v podman >/dev/null 2>&1 && podman info >/dev/null 2>&1; then
    printf 'podman\n'
    return 0
  fi
  return 1
}

package_tar() {
  local target="$1"
  if [[ ! -d "target/$target/release/lib" ]]; then
    echo "Missing bundled libraries directory: target/$target/release/lib" >&2
    exit 1
  fi
  tar -C "target/$target/release" -czf "release/$PROJECT_NAME-$target.tar.gz" "$BIN_NAME" lib
  printf 'Packaged release/%s-%s.tar.gz\n' "$PROJECT_NAME" "$target"
}

package_zip() {
  local target="$1"
  local bin_path="target/$target/release/$BIN_NAME.exe"
  local zip_file="release/$PROJECT_NAME-$target.zip"
  python3 - "$bin_path" "$zip_file" <<'PY'
from pathlib import Path
import sys, zipfile
src, dest = map(Path, sys.argv[1:])
with zipfile.ZipFile(dest, 'w', zipfile.ZIP_DEFLATED) as z:
    z.write(src, src.name)
print(f"Packaged {dest}")
PY
}

build_linux_amd64() {
  local target="x86_64-unknown-linux-gnu"
  if [[ "$HOST_OS" == "Linux" && "$HOST_ARCH" == "x86_64" ]]; then
    echo "==> Building $target (native)"
    TARGET="$target" ./build-release.sh
    BUILT_TARGETS+=("$target")
  else
    echo "Skipping $target: native Linux x86_64 host required"
    SKIPPED_TARGETS+=("$target (requires Linux x86_64 host)")
  fi
}

build_linux_arm64() {
  local target="aarch64-unknown-linux-gnu"
  if [[ "$HOST_OS" == "Linux" && "$HOST_ARCH" == "aarch64" ]]; then
    echo "==> Building $target (native)"
    TARGET="$target" ./build-release.sh
    BUILT_TARGETS+=("$target")
    return 0
  fi

  local engine
  if ! engine="$(detect_container_engine)"; then
    echo "Skipping $target: neither docker nor podman daemon is available"
    SKIPPED_TARGETS+=("$target (no docker/podman)")
    return 0
  fi

  echo "==> Building $target via $engine ($ARM64_IMAGE)"
  if ! "$engine" image inspect "$ARM64_IMAGE" >/dev/null 2>&1; then
    "$engine" build -t "$ARM64_IMAGE" -f docker/Dockerfile.linux-arm64 .
  fi

  local cargo_home="${CARGO_HOME:-$HOME/.cargo}"
  mkdir -p "$cargo_home"
  "$engine" run --rm \
    -u "$(id -u):$(id -g)" \
    -e CARGO_HOME=/cargo \
    -e RUSTUP_HOME=/usr/local/rustup \
    -v "$cargo_home:/cargo" \
    -v "$ROOT_DIR:/work" \
    -w /work \
    "$ARM64_IMAGE" \
    sh -c "cargo build --release --target '$target' && sh /work/scripts/stage-linux-libs.sh '$target' 'target/$target/release' /usr/lib/aarch64-linux-gnu"

  package_tar "$target"
  BUILT_TARGETS+=("$target")
}

ensure_musl_image() {
  local engine="$1"
  if ! "$engine" image inspect "$MUSL_IMAGE" >/dev/null 2>&1; then
    "$engine" build --platform linux/amd64 -t "$MUSL_IMAGE" -f docker/Dockerfile.linux-musl .
  fi
}

build_linux_musl_amd64() {
  local target="x86_64-unknown-linux-musl"
  local engine
  if ! engine="$(detect_container_engine)"; then
    echo "Skipping $target: neither docker nor podman daemon is available"
    SKIPPED_TARGETS+=("$target (no docker/podman)")
    return 0
  fi

  echo "==> Building $target via $engine ($MUSL_IMAGE)"
  ensure_musl_image "$engine"

  local cargo_home="${CARGO_HOME:-$HOME/.cargo}"
  mkdir -p "$cargo_home"
  "$engine" run --rm \
    -u "$(id -u):$(id -g)" \
    -e CARGO_HOME=/cargo \
    -e RUSTUP_HOME=/usr/local/rustup \
    -e CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C target-feature=-crt-static" \
    -v "$cargo_home:/cargo" \
    -v "$ROOT_DIR:/work" \
    -w /work \
    "$MUSL_IMAGE" \
    sh -c "cargo build --release --target '$target' && sh /work/scripts/stage-linux-libs.sh '$target' 'target/$target/release' /usr/lib"

  package_tar "$target"
  BUILT_TARGETS+=("$target")
}

build_linux_musl_arm64() {
  local target="aarch64-unknown-linux-musl"
  local engine
  if ! engine="$(detect_container_engine)"; then
    echo "Skipping $target: neither docker nor podman daemon is available"
    SKIPPED_TARGETS+=("$target (no docker/podman)")
    return 0
  fi

  echo "==> Building $target via $engine ($MUSL_IMAGE)"
  ensure_musl_image "$engine"

  local cargo_home="${CARGO_HOME:-$HOME/.cargo}"
  mkdir -p "$cargo_home"
  "$engine" run --rm \
    -u "$(id -u):$(id -g)" \
    -e CARGO_HOME=/cargo \
    -e RUSTUP_HOME=/usr/local/rustup \
    -e CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=/usr/local/bin/aarch64-musl-cc \
    -e CC_aarch64_unknown_linux_musl=/usr/local/bin/aarch64-musl-cc \
    -e CXX_aarch64_unknown_linux_musl=/usr/local/bin/aarch64-musl-cxx \
    -e AR_aarch64_unknown_linux_musl=/usr/local/bin/aarch64-musl-ar \
    -e PKG_CONFIG_ALLOW_CROSS=1 \
    -e PKG_CONFIG_LIBDIR=/sysroot-arm64/usr/lib/pkgconfig:/sysroot-arm64/usr/share/pkgconfig \
    -e PKG_CONFIG_SYSROOT_DIR=/sysroot-arm64 \
    -e CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C target-feature=-crt-static" \
    -v "$cargo_home:/cargo" \
    -v "$ROOT_DIR:/work" \
    -w /work \
    "$MUSL_IMAGE" \
    sh -c "cargo build --release --target '$target' && sh /work/scripts/stage-linux-libs.sh '$target' 'target/$target/release' /sysroot-arm64/usr/lib"

  package_tar "$target"
  BUILT_TARGETS+=("$target")
}

build_windows_target() {
  local target="$1"
  if [[ "$HOST_OS" == MINGW* || "$HOST_OS" == MSYS* || "$HOST_OS" == CYGWIN* ]]; then
    echo "==> Building $target (native Windows)"
    TARGET="$target" ./build-release.sh
    BUILT_TARGETS+=("$target")
    return 0
  fi

  if [[ -n "${GPUI_SHADERS_DIR:-}" && -d "${GPUI_SHADERS_DIR:-}" ]] && command -v cargo-xwin >/dev/null 2>&1; then
    echo "==> Building $target via cargo-xwin (GPUI_SHADERS_DIR=$GPUI_SHADERS_DIR)"
    rustup target add "$target" >/dev/null 2>&1 || true
    cargo xwin build --release --target "$target"
    package_zip "$target"
    BUILT_TARGETS+=("$target")
  else
    echo "Skipping $target: GPUI release build requires fxc.exe on Windows or GPUI_SHADERS_DIR with precompiled .cso files (+ cargo-xwin)"
    SKIPPED_TARGETS+=("$target (needs Windows fxc.exe or GPUI_SHADERS_DIR)")
  fi
}

build_macos_target() {
  local target="$1"
  if [[ "$HOST_OS" == "Darwin" ]]; then
    echo "==> Building $target (macOS)"
    rustup target add "$target" >/dev/null 2>&1 || true
    TARGET="$target" ./build-release.sh
    BUILT_TARGETS+=("$target")
  else
    echo "Skipping $target: GPUI macOS Metal shaders require Xcode on macOS"
    SKIPPED_TARGETS+=("$target (requires macOS + Xcode)")
  fi
}

REQUESTED=("$@")
if [[ ${#REQUESTED[@]} -eq 0 ]]; then
  REQUESTED=("all")
fi

for item in "${REQUESTED[@]}"; do
  case "$item" in
    all)
      build_linux_amd64
      build_linux_arm64
      build_linux_musl_amd64
      build_linux_musl_arm64
      build_windows_target "x86_64-pc-windows-msvc"
      build_windows_target "aarch64-pc-windows-msvc"
      build_macos_target "x86_64-apple-darwin"
      build_macos_target "aarch64-apple-darwin"
      ;;
    linux-amd64) build_linux_amd64 ;;
    linux-arm64) build_linux_arm64 ;;
    linux-musl-amd64) build_linux_musl_amd64 ;;
    linux-musl-arm64) build_linux_musl_arm64 ;;
    windows-amd64) build_windows_target "x86_64-pc-windows-msvc" ;;
    windows-arm64) build_windows_target "aarch64-pc-windows-msvc" ;;
    macos-amd64) build_macos_target "x86_64-apple-darwin" ;;
    macos-arm64) build_macos_target "aarch64-apple-darwin" ;;
    *)
      echo "Unknown target selector: $item" >&2
      echo "Valid selectors: all linux-amd64 linux-arm64 linux-musl-amd64 linux-musl-arm64 windows-amd64 windows-arm64 macos-amd64 macos-arm64" >&2
      exit 2
      ;;
  esac
done

( cd release && for f in *.tar.gz *.zip; do
    [[ -f "$f" ]] || continue
    if command -v sha256sum >/dev/null 2>&1; then sha256sum "$f";
    else shasum -a 256 "$f"; fi
  done ) > release/SHA256SUMS.txt

echo ""
echo "=== Build Summary ==="
echo "Built (${#BUILT_TARGETS[@]}): ${BUILT_TARGETS[*]:-none}"
if [[ ${#SKIPPED_TARGETS[@]} -gt 0 ]]; then
  printf 'Skipped (%d):\n' "${#SKIPPED_TARGETS[@]}"
  printf '  - %s\n' "${SKIPPED_TARGETS[@]}"
fi
echo "SHA256SUMS:"
cat release/SHA256SUMS.txt
