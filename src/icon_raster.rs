//! SVG rasterization and Windows ICO encoding shared by runtime icon generation (`src/icon.rs`)
//! and the Windows build script (`build.rs`).

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg;

/// Sizes embedded in the Windows `.ico`: 16–128 as 32-bit BMP frames, 256 as PNG.
pub const ICO_SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256];

/// Parses `svg` once for reuse across multiple rendered sizes.
pub fn parse_svg(svg: &str) -> usvg::Tree {
    usvg::Tree::from_str(svg, &usvg::Options::default())
        .expect("embedded icon SVG must parse")
}

/// Rasterizes a parsed SVG tree into a square RGBA pixmap of `size × size`.
pub fn render_tree(tree: &usvg::Tree, size: u32) -> Pixmap {
    let size = size.max(1);
    let mut pixmap = Pixmap::new(size, size).expect("valid icon pixmap size");
    let scale_x = size as f32 / tree.size().width();
    let scale_y = size as f32 / tree.size().height();
    resvg::render(
        tree,
        Transform::from_scale(scale_x, scale_y),
        &mut pixmap.as_mut(),
    );
    pixmap
}

/// Rasterizes `svg` into a square RGBA pixmap of `size × size`.
pub fn render_pixmap(svg: &str, size: u32) -> Pixmap {
    render_tree(&parse_svg(svg), size)
}

/// Encodes a rendered pixmap as PNG.
pub fn encode_png(pixmap: &Pixmap) -> Vec<u8> {
    pixmap.encode_png().expect("icon PNG encoding failed")
}

/// Generates a multi-resolution Windows `.ico` from `svg`.
///
/// Frames up to 128×128 are stored as 32-bit BMP DIBs with an AND mask for maximum shell
/// compatibility; the 256×256 frame is PNG-compressed, as Windows expects.
pub fn encode_ico(svg: &str) -> Vec<u8> {
    let tree = parse_svg(svg);
    let frames: Vec<(u32, Vec<u8>)> = ICO_SIZES
        .iter()
        .map(|&size| {
            if size >= 256 {
                let pixmap = render_tree(&tree, size);
                (size, encode_png(&pixmap))
            } else {
                let rgba = render_tree(&tree, size).take_demultiplied();
                (size, encode_bmp_frame(&rgba, size))
            }
        })
        .collect();

    let mut ico = Vec::new();
    push_u16(&mut ico, 0);
    push_u16(&mut ico, 1);
    push_u16(&mut ico, frames.len() as u16);

    let mut offset = 6 + 16 * frames.len() as u32;
    for (size, data) in &frames {
        let dim = if *size >= 256 { 0 } else { *size as u8 };
        ico.push(dim);
        ico.push(dim);
        ico.push(0);
        ico.push(0);
        push_u16(&mut ico, 1);
        push_u16(&mut ico, 32);
        push_u32(&mut ico, data.len() as u32);
        push_u32(&mut ico, offset);
        offset += data.len() as u32;
    }
    for (_, data) in &frames {
        ico.extend_from_slice(data);
    }
    ico
}

fn encode_bmp_frame(rgba: &[u8], size: u32) -> Vec<u8> {
    debug_assert_eq!(rgba.len(), (size * size * 4) as usize);
    let mask_stride = size.div_ceil(32) * 4;
    let pixel_bytes = size * size * 4;
    let mut buf = Vec::with_capacity(40 + (pixel_bytes + mask_stride * size) as usize);

    push_u32(&mut buf, 40); // biSize
    push_u32(&mut buf, size); // biWidth
    push_u32(&mut buf, size * 2); // biHeight: XOR bitmap + AND mask
    push_u16(&mut buf, 1); // biPlanes
    push_u16(&mut buf, 32); // biBitCount
    push_u32(&mut buf, 0); // biCompression = BI_RGB
    push_u32(&mut buf, pixel_bytes); // biSizeImage
    push_u32(&mut buf, 0); // biXPelsPerMeter
    push_u32(&mut buf, 0); // biYPelsPerMeter
    push_u32(&mut buf, 0); // biClrUsed
    push_u32(&mut buf, 0); // biClrImportant

    // XOR bitmap: bottom-up BGRA rows.
    for y in (0..size).rev() {
        for x in 0..size {
            let idx = ((y * size + x) * 4) as usize;
            buf.push(rgba[idx + 2]);
            buf.push(rgba[idx + 1]);
            buf.push(rgba[idx]);
            buf.push(rgba[idx + 3]);
        }
    }

    // AND mask: bottom-up 1-bit rows (1 = transparent), padded to 32 bits.
    for y in (0..size).rev() {
        let row_start = buf.len();
        buf.resize(row_start + mask_stride as usize, 0);
        for x in 0..size {
            let alpha = rgba[((y * size + x) * 4 + 3) as usize];
            if alpha == 0 {
                buf[row_start + (x / 8) as usize] |= 0x80 >> (x % 8);
            }
        }
    }
    buf
}

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}
