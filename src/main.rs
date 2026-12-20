//! ImgTool GPUI — native GPU-accelerated image annotation and viewing application.
pub mod annotations;
pub mod app;
pub mod canvas;
pub mod color;
pub mod desktop;
pub mod history;
pub mod icon;
mod icon_raster;
pub mod io;
pub mod overlay;
pub mod render;

use gpui::{App, AppContext, Bounds, QuitMode, TaskExt, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use gpui_platform::application;
use std::path::PathBuf;

const CLI_NAME: &str = env!("CARGO_BIN_NAME");
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn print_help() {
    println!("{CLI_NAME} {VERSION} — GPUI Image Viewer & Annotation Tool\n\n\
USAGE:\n    {CLI_NAME} [OPTIONS] [IMAGE_FILE]\n\n\
OPTIONS:\n    --install-desktop      Register as default image viewer\n    --uninstall-desktop    Remove file associations\n    --print-stable-path    Print the mise-safe executable path\n    -h, --help             Show help\n    -V, --version          Show version\n\n\
SHORTCUTS:\n    Ctrl/Cmd+O            Open image\n    Ctrl/Cmd+S            Quick Save as a NEW PNG file\n    Ctrl/Cmd+Shift+S      Save As (choose format)\n    Ctrl/Cmd+C / V        Copy / Paste\n    Ctrl/Cmd+Z / Y        Undo / Redo\n    V/P/H/A/L/R/E/T/N/B/X/C  Select/Pen/Highlighter/Arrow/Line/Rect/Ellipse/Text/Stamp/Pixelate/Blackout/Crop\n    F / 1                 Fit / 100%\n    Left / Right          Previous / Next image\n    Scroll                Zoom\n    Enter / Esc           Apply / cancel crop or text placement");
}

fn parse_args() -> Option<PathBuf> {
    let mut image_path = None;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "-h" | "--help" => { print_help(); std::process::exit(0); }
            "-V" | "--version" => { println!("{CLI_NAME} {VERSION}"); std::process::exit(0); }
            "--install-desktop" => {
                match desktop::install_desktop() {
                    Ok(m) => println!("{m}"),
                    Err(e) => { eprintln!("{e}"); std::process::exit(1); }
                }
                std::process::exit(0);
            }
            "--uninstall-desktop" => {
                match desktop::uninstall_desktop() {
                    Ok(m) => println!("{m}"),
                    Err(e) => { eprintln!("{e}"); std::process::exit(1); }
                }
                std::process::exit(0);
            }
            "--print-stable-path" => {
                match desktop::stable_path() {
                    Ok(p) => println!("{}", p.display()),
                    Err(e) => { eprintln!("{e}"); std::process::exit(1); }
                }
                std::process::exit(0);
            }
            s if s.starts_with('-') => {
                eprintln!("Unknown option {s}; see {CLI_NAME} --help");
                std::process::exit(2);
            }
            path => {
                if image_path.is_none() {
                    image_path = Some(PathBuf::from(path.strip_prefix("file://").unwrap_or(path)));
                }
            }
        }
    }
    image_path
}

fn main() {
    let initial_path = parse_args();
    desktop::refresh_exec_path();

    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            #[cfg(target_os = "macos")]
            icon::apply_macos_native_icon(None);
            let bounds = Bounds::centered(None, size(px(1280.), px(840.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("ImgTool GPUI".into()),
                        ..Default::default()
                    }),
                    app_id: Some("imgtoolgpui".into()),
                    icon: Some(std::sync::Arc::new(icon::generate_icon_rgba(128))),
                    ..Default::default()
                },
                move |window, cx| {
                    cx.new(move |cx| {
                        let view = app::ImgToolGpuiApp::new(initial_path, cx);
                        view.focus(window, cx);
                        view
                    })
                },
            ).detach_and_log_err(cx);
            cx.activate(true);
        });
}
