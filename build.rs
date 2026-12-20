use std::env;
use std::path::{Path, PathBuf};

#[allow(dead_code)]
#[path = "src/icon_raster.rs"]
mod icon_raster;

const LINUX_SHLIBS: &[(&str, &str)] = &[
    ("libxcb.so", "libxcb.so.1"),
    ("libfreetype.so", "libfreetype.so.6"),
    ("libxkbcommon.so", "libxkbcommon.so.0"),
    ("libxkbcommon-x11.so", "libxkbcommon-x11.so.0"),
];

fn main() {
    match env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("linux") => linux_main(),
        Ok("windows") => windows_icon_resource(),
        _ => {}
    }
}

/// Rasterizes `assets/icon.svg` into a multi-resolution `.ico` and embeds it as resource ID 1
/// (what GPUI's Windows window-class loader requests) so the executable shows the same icon
/// as Linux.
fn windows_icon_resource() {
    println!("cargo:rerun-if-changed=assets/icon.svg");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by Cargo"));
    let svg = include_str!("assets/icon.svg");
    let ico_path = out_dir.join("imgtoolgpui.ico");
    std::fs::write(&ico_path, icon_raster::encode_ico(svg))
        .expect("failed to write generated Windows icon");

    let ico_for_rc = ico_path.to_string_lossy().replace('\\', "/");
    let rc_path = out_dir.join("imgtoolgpui.rc");
    std::fs::write(&rc_path, format!("1 ICON \"{}\"\n", ico_for_rc))
        .expect("failed to write generated Windows resource script");

    embed_resource::compile(&rc_path, embed_resource::NONE)
        .manifest_optional()
        .expect("failed to embed Windows icon resource");
}

fn linux_main() {
    // Release archives ship the non-system GUI libraries in `lib/` next to the
    // binary. `--disable-new-dtags` emits DT_RPATH (not DT_RUNPATH) so glibc
    // also uses it for transitive dependencies such as libxcb-xkb.so.1.
    println!("cargo:rustc-link-arg-bins=-Wl,--disable-new-dtags,-rpath,$ORIGIN/lib");

    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("musl") {
        return;
    }

    println!("cargo:rerun-if-env-changed=LD_LIBRARY_PATH");
    println!("cargo:rerun-if-env-changed=LIBRARY_PATH");
    println!("cargo:rerun-if-env-changed=HOME");

    link_linux_shlibs();
}

fn link_linux_shlibs() {
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let standard_dirs: Vec<PathBuf> = match target_arch.as_str() {
        "x86_64" => vec![
            PathBuf::from("/usr/lib/x86_64-linux-gnu"),
            PathBuf::from("/lib/x86_64-linux-gnu"),
            PathBuf::from("/usr/lib64"),
            PathBuf::from("/usr/lib"),
            PathBuf::from("/usr/local/lib"),
        ],
        "aarch64" => vec![
            PathBuf::from("/usr/lib/aarch64-linux-gnu"),
            PathBuf::from("/lib/aarch64-linux-gnu"),
        ],
        _ => vec![PathBuf::from("/usr/lib"), PathBuf::from("/usr/local/lib")],
    };

    let mut link_dirs = Vec::new();
    if let Some(paths) = env::var_os("LIBRARY_PATH") {
        link_dirs.extend(env::split_paths(&paths));
    }
    link_dirs.extend(standard_dirs.iter().cloned());
    if target_arch == "x86_64" {
        if let Some(home) = env::var_os("HOME") {
            link_dirs.push(
                PathBuf::from(home)
                    .join(".local")
                    .join("gui-sysroot")
                    .join("usr")
                    .join("lib")
                    .join("x86_64-linux-gnu"),
            );
        }
    }

    let mut runtime_dirs = Vec::new();
    if target_arch == env::consts::ARCH {
        if let Some(paths) = env::var_os("LD_LIBRARY_PATH") {
            runtime_dirs.extend(env::split_paths(&paths));
        }
    }
    runtime_dirs.extend(standard_dirs.iter().cloned());

    let Some(out_dir) = env::var_os("OUT_DIR").map(PathBuf::from) else {
        return;
    };

    let mut any_created = false;
    let mut extra_search_dirs: Vec<PathBuf> = Vec::new();

    for &(unversioned, soname) in LINUX_SHLIBS {
        if link_dirs.iter().any(|dir| dir.join(unversioned).exists()) {
            continue;
        }

        let Some(soname_path) = runtime_dirs
            .iter()
            .map(|dir| dir.join(soname))
            .find(|candidate| candidate.exists())
        else {
            continue;
        };

        if create_symlink(&soname_path, &out_dir.join(unversioned)) {
            any_created = true;
            if let Some(parent) = soname_path.parent() {
                let parent = parent.to_path_buf();
                if !standard_dirs.contains(&parent) && !extra_search_dirs.contains(&parent) {
                    extra_search_dirs.push(parent);
                }
            }
        }
    }

    if any_created {
        println!("cargo:rustc-link-search=native={}", out_dir.display());
        for dir in extra_search_dirs {
            println!("cargo:rustc-link-search=native={}", dir.display());
        }
    }
}

#[cfg(unix)]
fn create_symlink(target: &Path, link: &Path) -> bool {
    if link.symlink_metadata().is_ok() {
        let _ = std::fs::remove_file(link);
    }
    std::os::unix::fs::symlink(target, link).is_ok()
}

#[cfg(not(unix))]
fn create_symlink(_target: &Path, _link: &Path) -> bool {
    false
}
