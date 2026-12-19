# ImgTool GPUI

**ImgTool GPUI** is the GPUI migration of the Rust image viewer and quick annotation application. The old `eframe` and `egui` UI backends have been removed; the new desktop UI is implemented using **`gpui` 0.3 / `gpui_platform`**. The image engine (annotation model, undo/redo, software export renderer, clipboard, image I/O) is reused without a dependency on either GUI framework.

## New identity

| Field | New value |
| --- | --- |
| Cargo package | `imgtoolgpui` |
| CLI executable | `imgtoolgpui` |
| Window name | `ImgTool GPUI` |
| Proposed GitHub repository | `https://github.com/manhavn/imgtoolgpui` |
| Desktop launcher (Linux) | `imgtoolgpui.desktop` |

**The GitHub repository URL is a proposed destination, not an existing or published repository.** Create the repository before pushing. Replace the package name, CLI name and repository URL as needed to fit your preferred branding.

## Build and run

Install the latest stable Rust toolchain and the native GPUI platform dependencies for your OS:

- Linux: Wayland/X11 and build libraries as described at [GPUI installation](https://gpui.rs/docs/installation/).
- macOS: Xcode and Metal shader tools.
- Windows: MSVC build tools and Windows SDK.

```bash
cargo build --release
cargo run --release -- ~/Pictures/example.png
./target/release/imgtoolgpui --help
```

Linux release archives built by `build-release.sh` / `build-all.sh` bundle the
non-system GUI libraries (`libxkbcommon`, `libxkbcommon-x11`, `libxcb`,
`libxcb-xkb`, `libXau`, `libXdmcp`) under `lib/` next to the binary and embed
`DT_RPATH=$ORIGIN/lib`. Extract the whole archive and run `./imgtoolgpui`; the
X11/XKB runtime packages don't need to be installed. A GPU driver, display
server (including the Wayland client libraries), and desktop portal still come
from the host.

Install the current executable's file-manager integration:

```bash
imgtoolgpui --install-desktop
imgtoolgpui --print-stable-path
imgtoolgpui --uninstall-desktop
```

For `mise` installation *after publishing GitHub Releases*:

```bash
mise use -g github:manhavn/imgtoolgpui
```

## Editing

**Toolbar:** Open, Save, Save As, Copy, Paste, Undo, Redo, Delete, previous/next image, rotate, flip, expand canvas. **Tools:** select/move, pen, highlighter, arrow, line, rectangle, ellipse, text, number stamps, pixelate/blackout redaction, crop. **Properties:** stroke width, fill, redaction style and color palette. **Viewport:** scroll to zoom, middle-button drag to pan, Fit, 100%.

Keyboard shortcuts: `Ctrl/Cmd+O`, `Ctrl/Cmd+S`, `Ctrl/Cmd+Shift+S`, `Ctrl/Cmd+C/V`, `Ctrl/Cmd+Z/Y`, `V/P/H/A/L/R/E/T/N/B/X/C`, `F`, `1`, `Left/Right`, `Delete`, `Enter/Esc`. Text placement uses a basic keyboard-entry implementation; press Enter to place a text annotation.

Quick Save creates a *new* PNG in the source directory, leaving the original intact. Save As supports common image formats. Annotation compositing always happens in the image's native pixel dimensions.

## Known migration gaps / verification needed

- The new UI and migration code have not been compiled or smoke-tested in the delivery environment because `cargo`/`rustc` is unavailable there. **Do not treat this archive as a verified production build.** Run `cargo check` and `cargo test` on a machine with the GPUI prerequisites installed.
- GPUI 0.3 is pre-1.0 and can change APIs rapidly. The code follows publicly documented 0.3 APIs as of December 2026.
- The preview currently re-rasterizes modified images as PNG after pen movement; this is simpler than the old egui texture/cache approach, but can be slower for large files. A native GPUI path/canvas overlay should be introduced for optimal interactive performance.
- Some advanced old canvas gestures, selected-object resizing handles, inline IME text editor, drag-and-drop opening, rich crop overlay controls and fine-grained pixelation texture cache have not yet reached feature parity. Text entry is keyboard-based and needs an IME-compliant GPUI input implementation for full multilingual composition.
- The old multi-platform static cross-compile script has been replaced by a native `cargo build --release` packaging script. Cross-compiling GPUI may require target-specific graphics SDKs.
- Existing desktop associations from `imgtool` are separate; installing the new CLI will create its own associations rather than silently modifying the old app.

## Publishing a new GitHub repo

```bash
# Create https://github.com/manhavn/imgtoolgpui first
cd imgtoolgpui
git init
git add .
git commit -m "Port ImgTool UI to GPUI and rename project"
git branch -M main
git remote add origin https://github.com/manhavn/imgtoolgpui.git
git push -u origin main
```

Edit `Cargo.toml`, `src/desktop.rs`, `build-release.sh`, and `README.md` if your final repository/CLI name is different.
