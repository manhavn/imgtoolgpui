//! GPUI viewport interaction state, independent from image rasterization.
//! The canvas viewport computes exact mathematical image bounds (`zoom` + `pan`)
//! centered in `stage_bounds` so aspect ratio is never distorted by CSS Flexbox.
use crate::annotations::Pt;
use gpui::{point, px, size, Bounds, Pixels, Point};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub enum Drag {
    Draw { start: Pt, current: Pt, points: Vec<Pt> },
    Move { id: u64, previous: Pt },
    Crop { start: Pt, current: Pt },
    Pan { previous: Point<Pixels> },
}

pub struct Viewport {
    pub zoom: f32,
    pub pan: (f32, f32),
    pub needs_fit: bool,
    pub selected: Option<u64>,
    pub drag: Option<Drag>,
    pub stage_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    pub bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: (0., 0.),
            needs_fit: true,
            selected: None,
            drag: None,
            stage_bounds: Arc::new(Mutex::new(None)),
            bounds: Arc::new(Mutex::new(None)),
        }
    }
}

pub fn compute_image_bounds(
    stage: Bounds<Pixels>,
    image_size: (u32, u32),
    zoom: f32,
    pan: (f32, f32),
) -> Bounds<Pixels> {
    let img_w = image_size.0 as f32 * zoom;
    let img_h = image_size.1 as f32 * zoom;
    let origin_x = f32::from(stage.origin.x)
        + (f32::from(stage.size.width) - img_w) * 0.5
        + pan.0;
    let origin_y = f32::from(stage.origin.y)
        + (f32::from(stage.size.height) - img_h) * 0.5
        + pan.1;
    Bounds::new(point(px(origin_x), px(origin_y)), size(px(img_w), px(img_h)))
}

impl Viewport {
    pub fn reset(&mut self) {
        self.needs_fit = true;
        self.zoom = 1.0;
        self.pan = (0., 0.);
        self.selected = None;
        self.drag = None;
        *self.bounds.lock().unwrap() = None;
    }

    pub fn image_point(&self, position: Point<Pixels>) -> Option<Pt> {
        let bounds = self.bounds.lock().ok()?.as_ref().copied()?;
        let x = (f32::from(position.x) - f32::from(bounds.origin.x)) / self.zoom;
        let y = (f32::from(position.y) - f32::from(bounds.origin.y)) / self.zoom;
        Some(Pt::new(x, y))
    }

    pub fn zoom_by(&mut self, factor: f32) {
        let old_zoom = self.zoom;
        let new_zoom = (old_zoom * factor).clamp(0.05, 32.0);
        let ratio = new_zoom / old_zoom;
        self.pan.0 *= ratio;
        self.pan.1 *= ratio;
        self.zoom = new_zoom;
        self.needs_fit = false;
    }

    pub fn zoom_at(&mut self, factor: f32, cursor: Point<Pixels>) {
        let old_zoom = self.zoom;
        let new_zoom = (old_zoom * factor).clamp(0.05, 32.0);
        let ratio = new_zoom / old_zoom;
        if let Some(stage) = self.stage_bounds.lock().ok().and_then(|g| *g) {
            let cx = f32::from(stage.origin.x) + f32::from(stage.size.width) * 0.5;
            let cy = f32::from(stage.origin.y) + f32::from(stage.size.height) * 0.5;
            self.pan.0 = (f32::from(cursor.x) - cx) * (1.0 - ratio) + self.pan.0 * ratio;
            self.pan.1 = (f32::from(cursor.y) - cy) * (1.0 - ratio) + self.pan.1 * ratio;
        } else {
            self.pan.0 *= ratio;
            self.pan.1 *= ratio;
        }
        self.zoom = new_zoom;
        self.needs_fit = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_image_bounds_preserves_exact_aspect_ratio_when_zoomed_in() {
        let stage = Bounds::new(point(px(0.), px(40.)), size(px(800.), px(600.)));
        let img_size = (1600, 900);
        let bounds = compute_image_bounds(stage, img_size, 10.0, (120., -50.));
        let w = f32::from(bounds.size.width);
        let h = f32::from(bounds.size.height);
        assert!((w - 16000.0).abs() < 1e-3);
        assert!((h - 9000.0).abs() < 1e-3);
        assert!((w / h - (1600.0 / 900.0)).abs() < 1e-5);
    }

    #[test]
    fn zoom_at_keeps_cursor_image_point_anchored() {
        let stage = Bounds::new(point(px(0.), px(40.)), size(px(1000.), px(700.)));
        let img_size = (800, 600);
        let mut vp = Viewport {
            zoom: 1.0,
            pan: (30., -20.),
            needs_fit: false,
            ..Default::default()
        };
        *vp.stage_bounds.lock().unwrap() = Some(stage);
        *vp.bounds.lock().unwrap() = Some(compute_image_bounds(stage, img_size, vp.zoom, vp.pan));

        let cursor = point(px(680.), px(420.));
        let before = vp.image_point(cursor).expect("before");

        vp.zoom_at(1.25, cursor);
        *vp.bounds.lock().unwrap() = Some(compute_image_bounds(stage, img_size, vp.zoom, vp.pan));
        let after_in = vp.image_point(cursor).expect("after zoom in");
        assert!((before.x - after_in.x).abs() < 1e-3);
        assert!((before.y - after_in.y).abs() < 1e-3);

        vp.zoom_at(0.8, cursor);
        *vp.bounds.lock().unwrap() = Some(compute_image_bounds(stage, img_size, vp.zoom, vp.pan));
        let after_out = vp.image_point(cursor).expect("after zoom out");
        assert!((before.x - after_out.x).abs() < 1e-3);
        assert!((before.y - after_out.y).abs() < 1e-3);
    }
}
