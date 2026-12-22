//! Embedded application icon generator.
//!
//! Every platform icon (Linux PNG, window RGBA, macOS ICNS/NSImage, Windows ICO) is rasterized
//! from the same `assets/icon.svg` source so installed icons match across platforms.

use image::RgbaImage;

/// Raw SVG source embedded from `assets/icon.svg` for scalable Linux desktop icon installation
/// and as the single source of truth for all rasterized icons.
pub const ICON_SVG: &str = include_str!("../assets/icon.svg");

/// Generates a crisp RGBA application icon of `size × size` rasterized from `assets/icon.svg`.
pub fn generate_icon_rgba(size: u32) -> RgbaImage {
    let size = size.max(1);
    let rgba = crate::icon_raster::render_pixmap(ICON_SVG, size).take_demultiplied();
    RgbaImage::from_raw(size, size, rgba).expect("rendered RGBA length must match icon size")
}

/// Encodes an icon rendered from `assets/icon.svg` at `size × size` as PNG bytes.
pub fn generate_icon_png_sized(size: u32) -> Vec<u8> {
    crate::icon_raster::encode_png(&crate::icon_raster::render_pixmap(ICON_SVG, size))
}

/// Encodes the 128x128 icon as a PNG byte vector for desktop icon installation.
pub fn generate_icon_png() -> Vec<u8> {
    generate_icon_png_sized(128)
}

pub struct MacosIcons {
    pub icns: Vec<u8>,
    pub png: Vec<u8>,
}

/// Share the same artwork between the app bundle, Finder and the running Dock icon.
pub static MACOS_ICONS: std::sync::LazyLock<MacosIcons> = std::sync::LazyLock::new(|| {
    use resvg::tiny_skia::{Pixmap, Transform};
    let entries: [(&[u8; 4], u32); 7] = [
        (b"icp4", 16),
        (b"icp5", 32),
        (b"icp6", 64),
        (b"ic07", 128),
        (b"ic08", 256),
        (b"ic09", 512),
        (b"ic10", 1024),
    ];

    let tree = crate::icon_raster::parse_svg(ICON_SVG);
    // The macOS tile occupies 824 px of a 1024 px canvas, including the outer stroke.
    let bounds = tree.root().abs_stroke_bounding_box();
    let mut chunks = Vec::with_capacity(entries.len());
    for (ostype, sz) in entries {
        let side = sz as f32;
        let scale = side * (824.0 / 1024.0) / bounds.width().max(bounds.height());
        let dx = (side - bounds.width() * scale) / 2.0 - bounds.x() * scale;
        let dy = (side - bounds.height() * scale) / 2.0 - bounds.y() * scale;
        let mut pixmap = Pixmap::new(sz, sz).expect("valid icon pixmap size");
        let transform = Transform::from_scale(scale, scale).post_translate(dx, dy);
        resvg::render(&tree, transform, &mut pixmap.as_mut());
        chunks.push((*ostype, crate::icon_raster::encode_png(&pixmap)));
    }

    let total_len: u32 = 8 + chunks.iter().map(|(_, p)| 8 + p.len() as u32).sum::<u32>();
    let mut icns = Vec::with_capacity(total_len as usize);
    icns.extend_from_slice(b"icns");
    icns.extend_from_slice(&total_len.to_be_bytes());
    let mut png_128 = Vec::new();
    for (tag, png) in chunks {
        let chunk_len = (8 + png.len()) as u32;
        icns.extend_from_slice(&tag);
        icns.extend_from_slice(&chunk_len.to_be_bytes());
        icns.extend_from_slice(&png);
        if &tag == b"ic07" {
            png_128 = png;
        }
    }
    MacosIcons { icns, png: png_128 }
});

/// Generates a multi-resolution Windows `.ico` (16–256 px) rasterized from `assets/icon.svg`.
pub fn generate_icon_ico() -> Vec<u8> {
    crate::icon_raster::encode_ico(ICON_SVG)
}

/// On macOS, loads the generated ICNS into an `NSImage` and applies it as the running
/// `NSApplication` Dock icon when one already exists, plus optionally as the custom Finder icon
/// on `target_path` (`ImgToolGpui.app` or binary) via `NSWorkspace::setIcon:forFile:options:`.
///
/// Never creates `NSApplication` itself: GPUI installs its own `NSApplication` subclass during
/// `Application::run`, and allocating a plain `NSApplication` beforehand would break it.
#[cfg(target_os = "macos")]
pub fn apply_macos_native_icon(target_path: Option<&std::path::Path>) {
    use objc2::AnyThread as _;
    use objc2_app_kit::{
        NSApplication, NSImage, NSWorkspace, NSWorkspaceIconCreationOptions,
    };
    use objc2_foundation::{NSData, NSString};

    let data = NSData::with_bytes(&MACOS_ICONS.icns);
    let Some(ns_img) = NSImage::initWithData(NSImage::alloc(), &data) else {
        return;
    };

    unsafe extern "C" {
        static NSApp: Option<&'static NSApplication>;
    }

    unsafe {
        if let Some(app) = NSApp {
            app.setApplicationIconImage(Some(&ns_img));
        }
    }

    if let Some(path) = target_path {
        let path_str = NSString::from_str(&path.to_string_lossy());
        let workspace = NSWorkspace::sharedWorkspace();
        let _ = workspace.setIcon_forFile_options(
            Some(&ns_img),
            &path_str,
            NSWorkspaceIconCreationOptions::empty(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icon_raster::ICO_SIZES;

    fn pixel(img: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
        img.get_pixel(x, y).0
    }

    #[test]
    fn rendered_icon_matches_svg_geometry() {
        let img = generate_icon_rgba(128);
        assert_eq!(img.dimensions(), (128, 128));

        // Sun center (46, 48) is #fbbf24.
        let [r, g, b, a] = pixel(&img, 46, 48);
        assert_eq!(a, 255);
        assert!(
            r > 235 && (175..=205).contains(&g) && b < 55,
            "sun pixel {:?}",
            [r, g, b, a]
        );

        // (70, 60) is background in the SVG mountain valley; the old procedural generator
        // wrongly painted a blue mountain peak here.
        let [r, g, b, _] = pixel(&img, 70, 60);
        assert!(r < 60 && g < 80 && b < 110, "background pixel {:?}", [r, g, b]);

        // Mountain interior (52, 80) uses the blue accent gradient.
        let [r, g, b, _] = pixel(&img, 52, 80);
        assert!(r < 120 && g > 100 && b > 180, "mountain pixel {:?}", [r, g, b]);

        // Left rounded-tile border at (6, 64) is #38bdf8.
        let [r, g, b, _] = pixel(&img, 6, 64);
        assert!(r < 100 && g > 150 && b > 210, "border pixel {:?}", [r, g, b]);
    }

    #[test]
    fn ico_contains_bmp_and_png_frames_from_svg() {
        let ico = generate_icon_ico();
        assert_eq!(&ico[0..4], &[0, 0, 1, 0]);
        let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        assert_eq!(count, ICO_SIZES.len());

        for (i, &size) in ICO_SIZES.iter().enumerate() {
            let entry = 6 + i * 16;
            let expected_dim = if size >= 256 { 0 } else { size as u8 };
            assert_eq!(ico[entry], expected_dim);
            assert_eq!(ico[entry + 1], expected_dim);
            assert_eq!(u16::from_le_bytes([ico[entry + 4], ico[entry + 5]]), 1);
            assert_eq!(u16::from_le_bytes([ico[entry + 6], ico[entry + 7]]), 32);

            let len = u32::from_le_bytes(ico[entry + 8..entry + 12].try_into().unwrap()) as usize;
            let offset =
                u32::from_le_bytes(ico[entry + 12..entry + 16].try_into().unwrap()) as usize;
            let frame = &ico[offset..offset + len];

            if size >= 256 {
                assert_eq!(&frame[..8], b"\x89PNG\r\n\x1a\n");
                let width = u32::from_be_bytes(frame[16..20].try_into().unwrap());
                let height = u32::from_be_bytes(frame[20..24].try_into().unwrap());
                assert_eq!((width, height), (size, size));
            } else {
                assert_eq!(u32::from_le_bytes(frame[0..4].try_into().unwrap()), 40);
                let width = u32::from_le_bytes(frame[4..8].try_into().unwrap());
                let height = u32::from_le_bytes(frame[8..12].try_into().unwrap());
                assert_eq!((width, height), (size, size * 2));
            }
        }
    }
}
