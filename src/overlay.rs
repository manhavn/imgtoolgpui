//! GPU-accelerated vector & texture overlay renderer for GPUI.
//!
//! Keeps `base_image` as a synchronous `RenderImage` (BGRA) uploaded once per image
//! or canvas transform, and renders all annotations, live drawing previews, crop
//! guides, and text input carets directly on the GPU inside `gpui::canvas`.

use crate::annotations::{
    compute_arrow_geometry, Annotation, AnnotationKind, BBox, Pt, RedactStyle,
};
use crate::color::Color32;
use gpui::{
    fill, point, px, quad, rgba, transparent_black, App, BorderStyle, Bounds, ContentMask,
    Corners, Edges, Hsla, LineCap, LineJoin, PathBuilder, PathStyle, Pixels, Point, RenderImage,
    Rgba, StrokeOptions, TextAlign, TextRun, Window,
};
use image::{Frame, RgbaImage};
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::sync::Arc;

pub type PixelatePatchMap = HashMap<([u32; 4], u32), Arc<RenderImage>>;

pub struct OverlayScene {
    pub base_image: Arc<RenderImage>,
    pub image_size: (u32, u32),
    pub zoom: f32,
    pub annotations: Vec<Annotation>,
    pub pending: Option<Annotation>,
    pub crop_rect: Option<(Pt, Pt)>,
    pub text_preview: Option<(Pt, String, Color32, f32)>,
    pub selected_id: Option<u64>,
    pub pixelate_patches: PixelatePatchMap,
}

/// Converts an RGBA `RgbaImage` into a synchronous BGRA `gpui::RenderImage`.
pub fn rgba_to_render_image(img: &RgbaImage) -> Arc<RenderImage> {
    let mut bgra = img.clone();
    for px in bgra.as_mut().as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(bgra)]))
}

pub fn color32_to_hsla(c: Color32) -> Hsla {
    Hsla::from(Rgba {
        r: c.r() as f32 / 255.0,
        g: c.g() as f32 / 255.0,
        b: c.b() as f32 / 255.0,
        a: c.a() as f32 / 255.0,
    })
}

/// Computes the exact clamped `[x0, y0, x1, y1]` pixel bounds matching `render::render_pixelate_patch`.
pub fn pixelate_rect_u32(image_size: (u32, u32), bbox: BBox) -> Option<[u32; 4]> {
    let (w, h) = image_size;
    let x0 = (bbox.min.x.floor().max(0.0) as u32).min(w);
    let y0 = (bbox.min.y.floor().max(0.0) as u32).min(h);
    let x1 = (bbox.max.x.ceil().max(0.0) as u32).min(w);
    let y1 = (bbox.max.y.ceil().max(0.0) as u32).min(h);
    if x1 <= x0 || y1 <= y0 {
        None
    } else {
        Some([x0, y0, x1, y1])
    }
}

pub fn paint_overlay(
    stage_bounds: Bounds<Pixels>,
    image_bounds: Bounds<Pixels>,
    scene: &OverlayScene,
    window: &mut Window,
    cx: &mut App,
) {
    if stage_bounds.size.width <= Pixels::ZERO
        || stage_bounds.size.height <= Pixels::ZERO
        || image_bounds.size.width <= Pixels::ZERO
        || image_bounds.size.height <= Pixels::ZERO
    {
        return;
    }

    let scale = scene.zoom;
    let to_screen = |p: Pt| -> Point<Pixels> {
        point(
            image_bounds.origin.x + px(p.x * scale),
            image_bounds.origin.y + px(p.y * scale),
        )
    };

    window.with_content_mask(Some(ContentMask { bounds: stage_bounds }), |window| {
        let frame_bounds = Bounds::new(
            point(
                image_bounds.origin.x - px(1.0),
                image_bounds.origin.y - px(1.0),
            ),
            gpui::size(
                image_bounds.size.width + px(2.0),
                image_bounds.size.height + px(2.0),
            ),
        );
        window.paint_quad(quad(
            frame_bounds,
            Corners::default(),
            transparent_black(),
            Edges::all(px(1.0)),
            color32_to_hsla(Color32::from_rgb(71, 85, 105)),
            BorderStyle::Solid,
        ));

        window.with_content_mask(Some(ContentMask { bounds: image_bounds }), |window| {
            let _ = window.paint_image(
                image_bounds,
                image_bounds,
                Corners::default(),
                scene.base_image.clone(),
                0,
                false,
            );

            for ann in scene.annotations.iter().chain(scene.pending.iter()) {
                paint_annotation(ann, scene, scale, &to_screen, window, cx);
            }

            if let Some((pos, text, color, font_size)) = &scene.text_preview {
                let preview = format!("{text}|");
                paint_text(
                    *pos,
                    &preview,
                    *font_size,
                    *color,
                    true,
                    scale,
                    &to_screen,
                    window,
                    cx,
                );
            }

            if let Some((start, current)) = scene.crop_rect {
                let bbox = BBox::from_points(start, current);
                let crop_bounds = Bounds::from_corners(to_screen(bbox.min), to_screen(bbox.max));
                let dim = rgba(0x00000073);

                let top_h = crop_bounds.origin.y - image_bounds.origin.y;
                if top_h > Pixels::ZERO {
                    window.paint_quad(fill(
                        Bounds::new(
                            image_bounds.origin,
                            gpui::size(image_bounds.size.width, top_h),
                        ),
                        dim,
                    ));
                }
                let bot_y = crop_bounds.bottom();
                let bot_h = image_bounds.bottom() - bot_y;
                if bot_h > Pixels::ZERO {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(image_bounds.origin.x, bot_y),
                            gpui::size(image_bounds.size.width, bot_h),
                        ),
                        dim,
                    ));
                }
                let left_w = crop_bounds.origin.x - image_bounds.origin.x;
                if left_w > Pixels::ZERO && crop_bounds.size.height > Pixels::ZERO {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(image_bounds.origin.x, crop_bounds.origin.y),
                            gpui::size(left_w, crop_bounds.size.height),
                        ),
                        dim,
                    ));
                }
                let right_x = crop_bounds.right();
                let right_w = image_bounds.right() - right_x;
                if right_w > Pixels::ZERO && crop_bounds.size.height > Pixels::ZERO {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(right_x, crop_bounds.origin.y),
                            gpui::size(right_w, crop_bounds.size.height),
                        ),
                        dim,
                    ));
                }

                window.paint_quad(quad(
                    crop_bounds,
                    Corners::default(),
                    transparent_black(),
                    Edges::all(px(2.0)),
                    color32_to_hsla(Color32::from_rgb(56, 189, 248)),
                    BorderStyle::Solid,
                ));
            }

            if let Some(ann) = scene
                .selected_id
                .and_then(|sel_id| scene.annotations.iter().find(|a| a.id == sel_id))
            {
                let bbox = ann.bounding_box().expand(3.0 / scale.max(0.1));
                let sel_bounds = Bounds::from_corners(to_screen(bbox.min), to_screen(bbox.max));
                window.paint_quad(quad(
                    sel_bounds,
                    Corners::default(),
                    transparent_black(),
                    Edges::all(px(1.5)),
                    color32_to_hsla(Color32::from_rgb(56, 189, 248)),
                    BorderStyle::Dashed,
                ));
            }
        });
    });
}

fn paint_annotation(
    ann: &Annotation,
    scene: &OverlayScene,
    scale: f32,
    to_screen: &impl Fn(Pt) -> Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    match &ann.kind {
        AnnotationKind::Freehand {
            points,
            is_highlighter,
        } => {
            if points.is_empty() {
                return;
            }
            let color = if *is_highlighter {
                Color32::from_rgba_unmultiplied(ann.color.r(), ann.color.g(), ann.color.b(), 96)
            } else {
                ann.color
            };
            let stroke = if *is_highlighter {
                (ann.stroke_width * 2.8).max(12.0) * scale
            } else {
                ann.stroke_width.max(1.0) * scale
            };
            let hsla = color32_to_hsla(color);
            if points.len() == 1 {
                let c = to_screen(points[0]);
                let r = (stroke * 0.5).max(1.0);
                let dot_bounds = Bounds::new(
                    point(c.x - px(r), c.y - px(r)),
                    gpui::size(px(r * 2.0), px(r * 2.0)),
                );
                window.paint_quad(quad(
                    dot_bounds,
                    Corners::all(px(r)),
                    hsla,
                    Edges::default(),
                    transparent_black(),
                    BorderStyle::Solid,
                ));
                return;
            }

            let mut builder = PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
                line_width: stroke.max(1.0),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            }));
            builder.move_to(to_screen(points[0]));
            for &pt in &points[1..] {
                builder.line_to(to_screen(pt));
            }
            if let Ok(path) = builder.build() {
                window.paint_path(path, hsla);
            }
        }
        AnnotationKind::Line { start, end } => {
            let mut builder = PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
                line_width: (ann.stroke_width.max(1.0) * scale).max(1.0),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            }));
            builder.move_to(to_screen(*start));
            builder.line_to(to_screen(*end));
            if let Ok(path) = builder.build() {
                window.paint_path(path, color32_to_hsla(ann.color));
            }
        }
        AnnotationKind::Arrow { start, end } => {
            let hsla = color32_to_hsla(ann.color);
            let (tip, left, right, shaft_end) =
                compute_arrow_geometry(*start, *end, ann.stroke_width);

            let mut shaft = PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
                line_width: (ann.stroke_width.max(1.0) * scale).max(1.0),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            }));
            shaft.move_to(to_screen(*start));
            shaft.line_to(to_screen(shaft_end));
            if let Ok(path) = shaft.build() {
                window.paint_path(path, hsla);
            }

            let mut head = PathBuilder::fill();
            head.move_to(to_screen(tip));
            head.line_to(to_screen(left));
            head.line_to(to_screen(right));
            head.close();
            if let Ok(path) = head.build() {
                window.paint_path(path, hsla);
            }
        }
        AnnotationKind::Rectangle { min, max, filled } => {
            let bbox = BBox::from_points(*min, *max);
            let rect_bounds = Bounds::from_corners(to_screen(bbox.min), to_screen(bbox.max));
            let hsla = color32_to_hsla(ann.color);
            if *filled {
                window.paint_quad(fill(rect_bounds, hsla));
            } else {
                window.paint_quad(quad(
                    rect_bounds,
                    Corners::default(),
                    transparent_black(),
                    Edges::all(px((ann.stroke_width.max(1.0) * scale).max(1.0))),
                    hsla,
                    BorderStyle::Solid,
                ));
            }
        }
        AnnotationKind::Ellipse { min, max, filled } => {
            let bbox = BBox::from_points(*min, *max);
            let tl = to_screen(bbox.min);
            let br = to_screen(bbox.max);
            let cx_s = (f32::from(tl.x) + f32::from(br.x)) * 0.5;
            let cy_s = (f32::from(tl.y) + f32::from(br.y)) * 0.5;
            let rx = (f32::from(br.x) - f32::from(tl.x)) * 0.5;
            let ry = (f32::from(br.y) - f32::from(tl.y)) * 0.5;
            if rx < 0.5 || ry < 0.5 {
                return;
            }
            const SEGMENTS: usize = 48;
            let pts: Vec<Point<Pixels>> = (0..SEGMENTS)
                .map(|i| {
                    let angle = (i as f32 / SEGMENTS as f32) * TAU;
                    point(px(cx_s + rx * angle.cos()), px(cy_s + ry * angle.sin()))
                })
                .collect();
            let mut builder = if *filled {
                PathBuilder::fill()
            } else {
                PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
                    line_width: (ann.stroke_width.max(1.0) * scale).max(1.0),
                    line_join: LineJoin::Round,
                    ..Default::default()
                }))
            };
            builder.add_polygon(&pts, true);
            if let Ok(path) = builder.build() {
                window.paint_path(path, color32_to_hsla(ann.color));
            }
        }
        AnnotationKind::Redact {
            min,
            max,
            block_size,
            style,
        } => {
            let bbox = BBox::from_points(*min, *max);
            match style {
                RedactStyle::Blackout => {
                    let rect_bounds =
                        Bounds::from_corners(to_screen(bbox.min), to_screen(bbox.max));
                    window.paint_quad(fill(rect_bounds, color32_to_hsla(ann.color)));
                }
                RedactStyle::Pixelate => {
                    let Some(rect) = pixelate_rect_u32(scene.image_size, bbox) else {
                        return;
                    };
                    if let Some(patch) = scene.pixelate_patches.get(&(rect, (*block_size).max(4))) {
                        let patch_bounds = Bounds::from_corners(
                            to_screen(Pt::new(rect[0] as f32, rect[1] as f32)),
                            to_screen(Pt::new(rect[2] as f32, rect[3] as f32)),
                        );
                        let _ = window.paint_image(
                            patch_bounds,
                            patch_bounds,
                            Corners::default(),
                            patch.clone(),
                            0,
                            false,
                        );
                    }
                }
            }
        }
        AnnotationKind::NumberStamp {
            center,
            number,
            radius,
        } => {
            let c = to_screen(*center);
            let r = radius.max(10.0) * scale;
            let halo_r = r + 2.0 * scale;

            let halo_bounds = Bounds::new(
                point(c.x - px(halo_r), c.y - px(halo_r)),
                gpui::size(px(halo_r * 2.0), px(halo_r * 2.0)),
            );
            window.paint_quad(quad(
                halo_bounds,
                Corners::all(px(halo_r)),
                color32_to_hsla(Color32::from_rgba_unmultiplied(255, 255, 255, 235)),
                Edges::default(),
                transparent_black(),
                BorderStyle::Solid,
            ));

            let circle_bounds = Bounds::new(
                point(c.x - px(r), c.y - px(r)),
                gpui::size(px(r * 2.0), px(r * 2.0)),
            );
            window.paint_quad(quad(
                circle_bounds,
                Corners::all(px(r)),
                color32_to_hsla(ann.color),
                Edges::default(),
                transparent_black(),
                BorderStyle::Solid,
            ));

            let label = number.to_string();
            let font_size = px(if label.len() >= 2 { r * 1.15 } else { r * 1.35 }.max(6.0));
            let text_color = if luminance(ann.color) > 0.62 {
                color32_to_hsla(Color32::from_rgb(15, 23, 42))
            } else {
                color32_to_hsla(Color32::WHITE)
            };
            let run = TextRun {
                len: label.len(),
                font: window.text_style().font(),
                color: text_color,
                ..Default::default()
            };
            let shaped = window
                .text_system()
                .shape_line(label.into(), font_size, &[run], None);
            let origin = point(c.x - shaped.width * 0.5, c.y - font_size * 0.5);
            let _ = shaped.paint(origin, font_size, TextAlign::Left, None, window, cx);
        }
        AnnotationKind::Text {
            pos,
            text,
            font_size,
            bg_box,
        } => {
            paint_text(
                *pos,
                text,
                *font_size,
                ann.color,
                *bg_box,
                scale,
                to_screen,
                window,
                cx,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_text(
    pos: Pt,
    text: &str,
    font_size: f32,
    color: Color32,
    bg_box: bool,
    scale: f32,
    to_screen: &impl Fn(Pt) -> Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    if text.is_empty() {
        return;
    }

    let font_px = px((font_size * scale).max(6.0));
    let pad = (font_size * 0.25).max(4.0) * scale;
    let line_height = px((font_size * 1.25 * scale).max(8.0));
    let font = window.text_style().font();
    let hsla = color32_to_hsla(color);

    let mut shaped_lines = Vec::new();
    let mut max_w = Pixels::ZERO;
    let mut line_count = 0usize;
    for raw_line in text.split('\n') {
        line_count += 1;
        if raw_line.is_empty() {
            shaped_lines.push(None);
            continue;
        }
        let run = TextRun {
            len: raw_line.len(),
            font: font.clone(),
            color: hsla,
            ..Default::default()
        };
        let shaped = window
            .text_system()
            .shape_line(raw_line.to_string().into(), font_px, &[run], None);
        if shaped.width > max_w {
            max_w = shaped.width;
        }
        shaped_lines.push(Some(shaped));
    }

    let origin = to_screen(pos);
    if bg_box {
        let total_w = max_w + px(pad * 2.0);
        let total_h = line_height * (line_count as f32) + px(pad * 2.0);
        let bg = if luminance(color) > 0.55 {
            color32_to_hsla(Color32::from_rgba_unmultiplied(15, 23, 42, 215))
        } else {
            color32_to_hsla(Color32::from_rgba_unmultiplied(248, 250, 252, 225))
        };
        window.paint_quad(quad(
            Bounds::new(origin, gpui::size(total_w, total_h)),
            Corners::default(),
            bg,
            Edges::all(px((1.5 * scale).max(1.0))),
            hsla,
            BorderStyle::Solid,
        ));
    }

    for (idx, line) in shaped_lines.into_iter().enumerate() {
        if let Some(shaped) = line {
            let line_origin = point(
                origin.x + px(pad),
                origin.y + px(pad) + line_height * (idx as f32),
            );
            let _ = shaped.paint(line_origin, line_height, TextAlign::Left, None, window, cx);
        }
    }
}

fn luminance(c: Color32) -> f32 {
    (0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32) / 255.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba as ImgRgba;

    #[test]
    fn rgba_to_render_image_swaps_red_and_blue_channels() {
        let img = RgbaImage::from_pixel(3, 2, ImgRgba([10, 20, 30, 200]));
        let render_img = rgba_to_render_image(&img);
        assert_eq!(render_img.frame_count(), 1);
        let size = render_img.size(0);
        assert_eq!((size.width.0, size.height.0), (3, 2));
        let bytes = render_img.as_bytes(0).expect("frame bytes");
        assert_eq!(&bytes[0..4], &[30, 20, 10, 200]);
    }
}
