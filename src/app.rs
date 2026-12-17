//! GPUI editor UI. Toolkit-independent annotation/history/export modules are reused.
//! The base image is uploaded synchronously once as a `gpui::RenderImage` (BGRA),
//! while annotations and live drawing previews are painted directly on the GPU.
use crate::annotations::{Annotation, AnnotationKind, BBox, Pt, RedactStyle, Tool, PALETTE_COLORS};
use crate::canvas::{compute_image_bounds, Drag, Viewport};
use crate::color::Color32;
use crate::desktop;
use crate::history::{
    apply_crop, apply_expand_canvas, apply_flip_horizontal, apply_flip_vertical,
    apply_rotate_ccw, apply_rotate_cw, CanvasState, History,
};
use crate::io;
use crate::overlay::{
    paint_overlay, pixelate_rect_u32, rgba_to_render_image, OverlayScene, PixelatePatchMap,
};
use crate::render::{render_annotation, render_final_image, render_pixelate_patch};
use gpui::{
    canvas, div, px, rgb, App, Context, CursorStyle, FocusHandle, InteractiveElement,
    IntoElement, KeyDownEvent, ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Render, RenderImage, ScrollDelta, ScrollEvent, ScrollHandle,
    StatefulInteractiveElement, Styled, Window,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct ImgToolGpuiApp {
    state: CanvasState,
    history: History,
    viewport: Viewport,
    focus: FocusHandle,
    current_path: Option<PathBuf>,
    sibling_files: Vec<PathBuf>,
    sibling_index: Option<usize>,
    tool: Tool,
    color: Color32,
    stroke_width: f32,
    font_size: f32,
    fill_shapes: bool,
    blackout: bool,
    status: String,
    base_texture: Option<(Arc<image::RgbaImage>, Arc<RenderImage>)>,
    base_texture_gen: u64,
    pixelate_cache: HashMap<(u64, [u32; 4], u32), Arc<RenderImage>>,
    text_entry: Option<(Pt, String)>,
    toolbar_scroll: ScrollHandle,
    shift_held: bool,
}

#[derive(Clone, Copy)]
pub enum Action {
    Open,
    Save,
    SaveAs,
    Copy,
    Paste,
    Undo,
    Redo,
    Delete,
    RotateCw,
    RotateCcw,
    FlipHorizontal,
    FlipVertical,
    Expand,
    Fit,
    ActualSize,
    ZoomIn,
    ZoomOut,
    Previous,
    Next,
    ToggleFill,
    ToggleBlackout,
    StrokeUp,
    StrokeDown,
    CommitCrop,
    RegisterDesktop,
}

impl ImgToolGpuiApp {
    pub fn new(initial_path: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let mut app = Self {
            state: CanvasState::new(io::create_blank_canvas(1280, 800)),
            history: History::default(),
            viewport: Viewport::default(),
            focus: cx.focus_handle(),
            current_path: None,
            sibling_files: Vec::new(),
            sibling_index: None,
            tool: Tool::Arrow,
            color: PALETTE_COLORS[0].0,
            stroke_width: 4.0,
            font_size: 24.0,
            fill_shapes: false,
            blackout: false,
            status: "Open an image or paste from the clipboard".into(),
            base_texture: None,
            base_texture_gen: 0,
            pixelate_cache: HashMap::new(),
            text_entry: None,
            toolbar_scroll: ScrollHandle::new(),
            shift_held: false,
        };
        if let Some(path) = initial_path {
            app.open_file(&path, true);
        }
        app
    }

    fn report(&mut self, result: Result<String, String>) {
        self.status = match result {
            Ok(message) => message,
            Err(message) => format!("Error: {message}"),
        };
    }

    fn open_file(&mut self, path: &Path, rescan: bool) {
        match io::load_image_from_path(path) {
            Ok(image) => {
                let dims = image.dimensions();
                self.state = CanvasState::new(image);
                self.current_path = Some(path.to_path_buf());
                self.history.clear();
                self.viewport.reset();
                self.text_entry = None;
                if rescan {
                    (self.sibling_files, self.sibling_index) = io::list_sibling_images(path);
                }
                self.status = format!("{} · {} x {}", path.display(), dims.0, dims.1);
            }
            Err(error) => self.status = error,
        }
    }

    fn load_clipboard(&mut self) {
        match io::paste_image_from_clipboard() {
            Ok(image) => {
                let dims = image.dimensions();
                self.state = CanvasState::new(image);
                self.current_path = None;
                self.sibling_files.clear();
                self.sibling_index = None;
                self.history.clear();
                self.viewport.reset();
                self.status = format!("Pasted clipboard image · {} x {}", dims.0, dims.1);
            }
            Err(error) => self.status = error,
        }
    }

    fn scroll_toolbar_by(&mut self, delta_x: f32, cx: &mut Context<Self>) {
        let mut offset = self.toolbar_scroll.offset();
        let max_x = self.toolbar_scroll.max_offset().x;
        offset.x = (offset.x + px(delta_x)).clamp(-max_x, px(0.));
        self.toolbar_scroll.set_offset(offset);
        cx.notify();
    }

    fn navigate(&mut self, delta: isize) {
        if self.sibling_files.is_empty() { return; }
        let current = self.sibling_index.unwrap_or(0) as isize;
        let len = self.sibling_files.len() as isize;
        let next = (current + delta).rem_euclid(len) as usize;
        let path = self.sibling_files[next].clone();
        self.open_file(&path, false);
        self.sibling_index = Some(next);
    }

    fn composed_image(&self) -> image::RgbaImage {
        let mut image = render_final_image(&self.state.base_image, &self.state.annotations);
        if let Some(ann) = self.pending_annotation() {
            render_annotation(&mut image, &ann);
        }
        if let Some(Drag::Crop { start, current }) = &self.viewport.drag {
            render_annotation(&mut image, &Annotation {
                id: 0,
                color: Color32::from_rgb(56, 189, 248),
                stroke_width: 2.0 / self.viewport.zoom.max(0.1),
                kind: AnnotationKind::Rectangle {
                    min: *start, max: *current, filled: false,
                },
            });
        }
        if let Some((pos, text)) = &self.text_entry {
            render_annotation(&mut image, &Annotation {
                id: 0, color: self.color, stroke_width: self.stroke_width,
                kind: AnnotationKind::Text {
                    pos: *pos, text: text.clone(), font_size: self.font_size, bg_box: true,
                },
            });
        }
        image
    }

    fn sync_textures(&mut self, window: &mut Window) -> (Arc<RenderImage>, PixelatePatchMap) {
        let needs_upload = match &self.base_texture {
            Some((src, _)) => !Arc::ptr_eq(src, &self.state.base_image),
            None => true,
        };
        if needs_upload {
            let new_tex = rgba_to_render_image(&self.state.base_image);
            if let Some((_, old_tex)) = self
                .base_texture
                .replace((Arc::clone(&self.state.base_image), new_tex))
            {
                let _ = window.drop_image(old_tex);
            }
            self.base_texture_gen += 1;
        }

        let gen = self.base_texture_gen;
        let dims = self.state.dimensions();
        let mut active_keys = HashSet::new();
        let mut active_map = HashMap::new();
        let pending = self.pending_annotation();

        for ann in self.state.annotations.iter().chain(pending.iter()) {
            if let AnnotationKind::Redact {
                min,
                max,
                block_size,
                style: RedactStyle::Pixelate,
            } = &ann.kind
            {
                let bbox = BBox::from_points(*min, *max);
                let Some(rect) = pixelate_rect_u32(dims, bbox) else {
                    continue;
                };
                let block = (*block_size).max(4);
                let key = (gen, rect, block);
                active_keys.insert(key);
                let patch_tex = self
                    .pixelate_cache
                    .entry(key)
                    .or_insert_with(|| {
                        let (_, patch) = render_pixelate_patch(&self.state.base_image, bbox, block)
                            .expect("non-empty pixelate rect");
                        rgba_to_render_image(&patch)
                    })
                    .clone();
                active_map.insert((rect, block), patch_tex);
            }
        }

        let stale: Vec<_> = self
            .pixelate_cache
            .keys()
            .filter(|k| !active_keys.contains(k))
            .copied()
            .collect();
        for key in stale {
            if let Some(old_patch) = self.pixelate_cache.remove(&key) {
                let _ = window.drop_image(old_patch);
            }
        }

        let base_tex = self
            .base_texture
            .as_ref()
            .expect("base_texture initialized")
            .1
            .clone();
        (base_tex, active_map)
    }

    fn pending_annotation(&self) -> Option<Annotation> {
        let Drag::Draw { start, current, points } = self.viewport.drag.as_ref()? else {
            return None;
        };
        let kind = match self.tool {
            Tool::Pen | Tool::Highlighter => AnnotationKind::Freehand {
                points: points.clone(), is_highlighter: self.tool == Tool::Highlighter,
            },
            Tool::Arrow => AnnotationKind::Arrow { start: *start, end: *current },
            Tool::Line => AnnotationKind::Line { start: *start, end: *current },
            Tool::Rectangle => AnnotationKind::Rectangle {
                min: *start, max: *current, filled: self.fill_shapes,
            },
            Tool::Ellipse => AnnotationKind::Ellipse {
                min: *start, max: *current, filled: self.fill_shapes,
            },
            Tool::Redact => AnnotationKind::Redact {
                min: *start, max: *current, block_size: 14,
                style: if self.blackout { RedactStyle::Blackout } else { RedactStyle::Pixelate },
            },
            _ => return None,
        };
        Some(Annotation {
            id: self.state.next_id,
            color: if self.tool == Tool::Redact && self.blackout {
                Color32::from_rgb(0, 0, 0)
            } else { self.color },
            stroke_width: self.stroke_width,
            kind,
        })
    }

    fn add_annotation(&mut self, ann: Annotation) {
        self.history.record(&self.state);
        self.state.annotations.push(ann);
        self.state.next_id += 1;
    }

    fn commit_text(&mut self) {
        if let Some((pos, text)) = self.text_entry.take() {
            if !text.trim().is_empty() {
                self.add_annotation(Annotation {
                    id: self.state.next_id,
                    color: self.color,
                    stroke_width: self.stroke_width,
                    kind: AnnotationKind::Text {
                        pos, text, font_size: self.font_size, bg_box: true,
                    },
                });
            }
        }
    }

    fn commit_crop(&mut self) {
        let drag = self.viewport.drag.take();
        if let Some(Drag::Crop { start, current }) = drag {
            let bbox = BBox::from_points(start, current);
            if bbox.width() >= 2.0 && bbox.height() >= 2.0 {
                self.history.record(&self.state);
                if apply_crop(&mut self.state, bbox) {
                    self.viewport.reset();
                    self.status = "Cropped image".into();
                }
            }
        }
    }

    pub fn dispatch(&mut self, action: Action, cx: &mut Context<Self>) {
        match action {
            Action::Open => {
                if let Some(path) = io::pick_open_image_file(self.current_path.as_deref()) {
                    self.open_file(&path, true);
                }
            }
            Action::Save | Action::SaveAs => {
                let path = if matches!(action, Action::Save) {
                    Some(io::build_quick_save_path(self.current_path.as_deref()))
                } else {
                    io::pick_save_image_file(self.current_path.as_deref())
                };
                if let Some(path) = path {
                    let result = io::save_image_to_path(&self.composed_image(), &path)
                        .map(|()| format!("Saved: {}", path.display()));
                    self.report(result);
                }
            }
            Action::Copy => {
                self.report(io::copy_image_to_clipboard(&self.composed_image())
                    .map(|()| "Copied to clipboard".into()));
            }
            Action::Paste => self.load_clipboard(),
            Action::Undo => {
                if self.history.undo(&mut self.state) { self.viewport.selected = None; }
            }
            Action::Redo => {
                if self.history.redo(&mut self.state) { self.viewport.selected = None; }
            }
            Action::Delete => {
                if let Some(id) = self.viewport.selected.take() {
                    if self.state.annotations.iter().any(|a| a.id == id) {
                        self.history.record(&self.state);
                        self.state.annotations.retain(|a| a.id != id);
                    }
                }
            }
            Action::RotateCw => { self.history.record(&self.state); apply_rotate_cw(&mut self.state); self.viewport.reset(); }
            Action::RotateCcw => { self.history.record(&self.state); apply_rotate_ccw(&mut self.state); self.viewport.reset(); }
            Action::FlipHorizontal => { self.history.record(&self.state); apply_flip_horizontal(&mut self.state); }
            Action::FlipVertical => { self.history.record(&self.state); apply_flip_vertical(&mut self.state); }
            Action::Expand => {
                self.history.record(&self.state);
                apply_expand_canvas(&mut self.state, 64, Color32::WHITE);
                self.viewport.reset();
            }
            Action::Fit => { self.viewport.needs_fit = true; self.viewport.pan = (0., 0.); }
            Action::ActualSize => { self.viewport.zoom = 1.0; self.viewport.pan = (0., 0.); self.viewport.needs_fit = false; }
            Action::ZoomIn => self.viewport.zoom_by(1.25),
            Action::ZoomOut => self.viewport.zoom_by(0.8),
            Action::Previous => self.navigate(-1),
            Action::Next => self.navigate(1),
            Action::ToggleFill => self.fill_shapes = !self.fill_shapes,
            Action::ToggleBlackout => self.blackout = !self.blackout,
            Action::StrokeUp => self.stroke_width = (self.stroke_width + 1.).min(32.),
            Action::StrokeDown => self.stroke_width = (self.stroke_width - 1.).max(1.),
            Action::CommitCrop => self.commit_crop(),
            Action::RegisterDesktop => {
                self.report(desktop::install_desktop());
            }
        }
        cx.notify();
    }

    fn on_down(&mut self, event: &MouseDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.shift_held = event.modifiers.shift;
        if event.button == MouseButton::Middle
            || (event.button == MouseButton::Left && event.modifiers.shift)
        {
            self.viewport.drag = Some(Drag::Pan { previous: event.position });
            cx.notify();
            return;
        }
        if event.button != MouseButton::Left { return; }
        let Some(pt) = self.viewport.image_point(event.position) else { return; };
        let (w, h) = self.state.dimensions();
        if pt.x < 0. || pt.y < 0. || pt.x > w as f32 || pt.y > h as f32 { return; }
        match self.tool {
            Tool::Select => {
                let hit = self.state.annotations.iter().rev()
                    .find(|ann| ann.bounding_box().expand(4. / self.viewport.zoom).contains(pt))
                    .map(|ann| ann.id);
                self.viewport.selected = hit;
                if let Some(id) = hit {
                    self.history.record(&self.state);
                    self.viewport.drag = Some(Drag::Move { id, previous: pt });
                }
            }
            Tool::Crop => self.viewport.drag = Some(Drag::Crop { start: pt, current: pt }),
            Tool::Text => {
                self.commit_text();
                self.text_entry = Some((pt, String::new()));
                self.status =
                    "Type or Ctrl+V paste text, Enter to place, Shift+Enter newline, Esc to cancel"
                        .into();
            }
            Tool::NumberStamp => {
                let number = self.state.next_number;
                self.add_annotation(Annotation {
                    id: self.state.next_id, color: self.color,
                    stroke_width: self.stroke_width,
                    kind: AnnotationKind::NumberStamp { center: pt, number, radius: 16. },
                });
                self.state.next_number += 1;
            }
            _ => self.viewport.drag = Some(Drag::Draw {
                start: pt, current: pt, points: vec![pt],
            }),
        }
        cx.notify();
    }

    fn on_move(&mut self, event: &MouseMoveEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let pos = event.position;
        let pt = self.viewport.image_point(pos);
        let mut changed = false;
        if self.shift_held != event.modifiers.shift {
            self.shift_held = event.modifiers.shift;
            changed = true;
        }
        if matches!(self.viewport.drag.as_ref(), Some(Drag::Pan { .. }))
            && event.pressed_button.is_none()
        {
            self.viewport.drag = None;
            cx.notify();
            return;
        }
        match self.viewport.drag.as_mut() {
            Some(Drag::Pan { previous }) => {
                self.viewport.pan.0 += f32::from(pos.x - previous.x);
                self.viewport.pan.1 += f32::from(pos.y - previous.y);
                *previous = pos;
                changed = true;
            }
            Some(Drag::Move { id, previous }) => {
                if let Some(pt) = pt {
                    if let Some(ann) = self.state.annotations.iter_mut().find(|ann| ann.id == *id) {
                        ann.translate(pt.x - previous.x, pt.y - previous.y);
                        *previous = pt;
                        changed = true;
                    }
                }
            }
            Some(Drag::Draw { current, points, .. }) => {
                if let Some(pt) = pt {
                    *current = pt;
                    if points.last().is_none_or(|p| p.distance_sq(pt) > 0.3) { points.push(pt); }
                    changed = true;
                }
            }
            Some(Drag::Crop { current, .. }) => {
                if let Some(pt) = pt { *current = pt; changed = true; }
            }
            None => {}
        }
        if changed {
            cx.notify();
        }
    }

    fn on_up(&mut self, event: &MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if matches!(event.button, MouseButton::Middle | MouseButton::Left)
            && matches!(self.viewport.drag.as_ref(), Some(Drag::Pan { .. }))
        {
            self.viewport.drag = None;
            cx.notify();
            return;
        }
        if event.button != MouseButton::Left { return; }
        if matches!(self.viewport.drag.as_ref(), Some(Drag::Crop { .. })) {
            self.status = "Press Enter to apply crop, Esc to cancel".into();
        } else {
            if matches!(self.viewport.drag.as_ref(), Some(Drag::Draw { .. })) {
                if let Some(ann) = self.pending_annotation() { self.add_annotation(ann); }
            }
            self.viewport.drag = None;
        }
        cx.notify();
    }

    fn on_wheel(&mut self, ev: &ScrollEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let movement = match ev.delta {
            ScrollDelta::Lines(delta) => delta.y,
            ScrollDelta::Pixels(delta) => f32::from(delta.y) / 30.,
        };
        if movement.abs() < 0.001 { return; }
        self.viewport.zoom_at(if movement > 0. { 1.1 } else { 0.9 }, ev.position);
        cx.notify();
    }

    fn on_modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shift_held != event.modifiers.shift {
            self.shift_held = event.modifiers.shift;
            cx.notify();
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let k = event.keystroke.key.to_ascii_lowercase();
        let m = event.keystroke.modifiers;
        let cmd = m.control || m.platform;
        if self.text_entry.is_some() {
            let is_paste = (cmd && k == "v") || (!cmd && m.shift && k == "insert");
            if is_paste {
                let pasted = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .filter(|s| !s.is_empty())
                    .or_else(io::paste_text_from_clipboard);
                if let Some(raw) = pasted {
                    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
                    if let Some((_, text)) = &mut self.text_entry {
                        text.push_str(&normalized);
                    }
                }
                cx.notify();
                return;
            }
            match (k.as_str(), m.shift) {
                ("enter" | "return", true) => {
                    if let Some((_, text)) = &mut self.text_entry {
                        text.push('\n');
                    }
                }
                ("enter" | "return", false) => self.commit_text(),
                ("escape", _) => self.text_entry = None,
                ("backspace", _) => {
                    if let Some((_, text)) = &mut self.text_entry {
                        text.pop();
                    }
                }
                _ if !cmd => {
                    if let Some(ch) = &event.keystroke.key_char {
                        if let Some((_, text)) = &mut self.text_entry {
                            text.push_str(ch);
                        }
                    }
                }
                _ => {}
            }
            cx.notify();
            return;
        }
        if cmd {
            let action = match (k.as_str(), m.shift) {
                ("o", _) => Some(Action::Open),
                ("s", false) => Some(Action::Save),
                ("s", true) => Some(Action::SaveAs),
                ("c", _) => Some(Action::Copy),
                ("v", _) => Some(Action::Paste),
                ("z", false) => Some(Action::Undo),
                ("z", true) | ("y", _) => Some(Action::Redo),
                _ => None,
            };
            if let Some(action) = action { self.dispatch(action, cx); }
            return;
        }
        match k.as_str() {
            "v" => self.tool = Tool::Select,
            "p" => self.tool = Tool::Pen,
            "h" => self.tool = Tool::Highlighter,
            "a" => self.tool = Tool::Arrow,
            "l" => self.tool = Tool::Line,
            "r" => self.tool = Tool::Rectangle,
            "e" => self.tool = Tool::Ellipse,
            "t" => self.tool = Tool::Text,
            "n" => self.tool = Tool::NumberStamp,
            "b" => { self.tool = Tool::Redact; self.blackout = false; },
            "x" => { self.tool = Tool::Redact; self.blackout = true; },
            "c" => self.tool = Tool::Crop,
            "delete" | "backspace" => self.dispatch(Action::Delete, cx),
            "enter" | "return" => self.dispatch(Action::CommitCrop, cx),
            "escape" => {
                self.viewport.drag = None; self.viewport.selected = None; self.tool = Tool::Select;
            }
            "f" => self.dispatch(Action::Fit, cx),
            "1" => self.dispatch(Action::ActualSize, cx),
            "left" => self.dispatch(Action::Previous, cx),
            "right" => self.dispatch(Action::Next, cx),
            _ => {}
        }
        cx.notify();
    }
}

fn button(
    id: String,
    label: String,
    selected: bool,
    cx: &mut Context<ImgToolGpuiApp>,
    handler: impl Fn(&mut ImgToolGpuiApp, &mut Context<ImgToolGpuiApp>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_shrink_0()
        .whitespace_nowrap()
        .px_2()
        .py_0p5()
        .text_xs()
        .rounded_sm()
        .border_1()
        .border_color(if selected { rgb(0x38bdf8) } else { rgb(0x334155) })
        .bg(if selected { rgb(0x075985) } else { rgb(0x1e293b) })
        .text_color(rgb(0xe2e8f0))
        .cursor_pointer()
        .hover(|this| this.bg(rgb(0x334155)))
        .on_click(cx.listener(move |app, _, _, cx| handler(app, cx)))
        .child(label)
}

fn toolbar_divider() -> impl IntoElement {
    div()
        .flex_shrink_0()
        .w(px(1.))
        .h(px(16.))
        .mx_1()
        .bg(rgb(0x334155))
}

fn window_control_button(
    id: &'static str,
    label: &'static str,
    hover_bg: u32,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_shrink_0()
        .whitespace_nowrap()
        .px_2()
        .py_0p5()
        .text_xs()
        .rounded_sm()
        .border_1()
        .border_color(rgb(0x334155))
        .bg(rgb(0x1e293b))
        .text_color(rgb(0xe2e8f0))
        .cursor_pointer()
        .hover(move |this| this.bg(rgb(hover_bg)))
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(label)
}

fn command_button(
    label: &'static str,
    action: Action,
    cx: &mut Context<ImgToolGpuiApp>,
) -> impl IntoElement {
    button(
        format!("cmd-{}", label), label.to_string(), false, cx,
        move |app, cx| app.dispatch(action, cx),
    )
}

impl Render for ImgToolGpuiApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (iw, ih) = self.state.dimensions();
        let viewport = window.viewport_size();
        if self.viewport.needs_fit {
            let (avail_w, avail_h) = self
                .viewport
                .stage_bounds
                .lock()
                .ok()
                .and_then(|g| *g)
                .map(|s| {
                    (
                        (f32::from(s.size.width) - 24.).max(100.),
                        (f32::from(s.size.height) - 24.).max(100.),
                    )
                })
                .unwrap_or_else(|| {
                    (
                        (f32::from(viewport.width) - 36.).max(100.),
                        (f32::from(viewport.height) - 84.).max(100.),
                    )
                });
            let x = avail_w / iw.max(1) as f32;
            let y = avail_h / ih.max(1) as f32;
            self.viewport.zoom = x.min(y).min(1.).clamp(0.05, 32.);
            self.viewport.needs_fit = false;
        }
        let (base_image, pixelate_patches) = self.sync_textures(window);
        let zoom = self.viewport.zoom;
        let (panx, pany) = self.viewport.pan;
        let scene = OverlayScene {
            base_image,
            image_size: (iw, ih),
            zoom,
            annotations: self.state.annotations.clone(),
            pending: self.pending_annotation(),
            crop_rect: match self.viewport.drag {
                Some(Drag::Crop { start, current }) => Some((start, current)),
                _ => None,
            },
            text_preview: self
                .text_entry
                .as_ref()
                .map(|(pos, text)| (*pos, text.clone(), self.color, self.font_size)),
            selected_id: self.viewport.selected,
            pixelate_patches,
        };
        let stage_cursor = if matches!(self.viewport.drag.as_ref(), Some(Drag::Pan { .. })) {
            CursorStyle::ClosedHand
        } else if self.shift_held {
            CursorStyle::OpenHand
        } else {
            match self.tool {
                Tool::Text => CursorStyle::IBeam,
                Tool::Select => CursorStyle::Arrow,
                _ => CursorStyle::Crosshair,
            }
        };
        let stage = {
            let stage_bounds = self.viewport.stage_bounds.clone();
            let image_bounds = self.viewport.bounds.clone();
            div()
                .id("canvas-stage")
                .flex_1()
                .w_full()
                .min_h_0()
                .overflow_hidden()
                .bg(rgb(0x0b1120))
                .cursor(stage_cursor)
                .child(
                    canvas(
                        move |stage_rect, _, _| {
                            *stage_bounds.lock().unwrap() = Some(stage_rect);
                            let img_rect =
                                compute_image_bounds(stage_rect, (iw, ih), zoom, (panx, pany));
                            *image_bounds.lock().unwrap() = Some(img_rect);
                            (stage_rect, img_rect)
                        },
                        move |_, (stage_rect, img_rect), window, cx| {
                            paint_overlay(stage_rect, img_rect, &scene, window, cx);
                        },
                    )
                    .size_full(),
                )
                .on_mouse_down(MouseButton::Left, cx.listener(Self::on_down))
                .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_down))
                .on_mouse_move(cx.listener(Self::on_move))
                .on_mouse_up(MouseButton::Left, cx.listener(Self::on_up))
                .on_mouse_up(MouseButton::Middle, cx.listener(Self::on_up))
                .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_up))
                .on_mouse_up_out(MouseButton::Middle, cx.listener(Self::on_up))
                .on_scroll(cx.listener(Self::on_wheel))
        };

        let mut toolbar_strip = div()
            .id("toolbar-scroll")
            .flex_1()
            .min_w_0()
            .flex()
            .flex_row()
            .flex_nowrap()
            .items_center()
            .gap_1()
            .overflow_x_scroll()
            .track_scroll(&self.toolbar_scroll);
        let commands = [
            ("Open", Action::Open),
            ("Save", Action::Save),
            ("Save as", Action::SaveAs),
            ("Copy", Action::Copy),
            ("Paste", Action::Paste),
            ("Undo", Action::Undo),
            ("Redo", Action::Redo),
            ("Delete", Action::Delete),
            ("Prev", Action::Previous),
            ("Next", Action::Next),
            ("Rotate ↻", Action::RotateCw),
            ("Rotate ↺", Action::RotateCcw),
            ("Flip H", Action::FlipHorizontal),
            ("Flip V", Action::FlipVertical),
            ("Padding", Action::Expand),
        ];
        for (label, action) in commands {
            toolbar_strip = toolbar_strip.child(command_button(label, action, cx));
        }
        toolbar_strip = toolbar_strip.child(toolbar_divider());
        for tool in Tool::ALL {
            let active = self.tool == tool;
            toolbar_strip = toolbar_strip.child(button(
                format!("tool-{tool:?}"),
                format!("{} ({})", tool.label(), tool.shortcut_label()),
                active, cx,
                move |app, cx| {
                    app.tool = tool;
                    app.viewport.drag = None;
                    cx.notify();
                },
            ));
        }
        toolbar_strip = toolbar_strip
            .child(toolbar_divider())
            .child(command_button("Width -", Action::StrokeDown, cx))
            .child(div().flex_shrink_0().whitespace_nowrap().text_xs().text_color(rgb(0xcbd5e1)).px_1().py_0p5()
                .child(format!("{} px", self.stroke_width)))
            .child(command_button("Width +", Action::StrokeUp, cx))
            .child(button("toggle-fill".into(),
                if self.fill_shapes { "Filled ✓" } else { "Outline" }.into(),
                self.fill_shapes, cx,
                |app, cx| app.dispatch(Action::ToggleFill, cx)))
            .child(button("toggle-redact".into(),
                if self.blackout { "Blackout" } else { "Pixelate" }.into(),
                self.blackout, cx,
                |app, cx| app.dispatch(Action::ToggleBlackout, cx)))
            .child(toolbar_divider());
        for (i, (color, name)) in PALETTE_COLORS.into_iter().enumerate() {
            toolbar_strip = toolbar_strip.child(button(
                format!("palette-{i}"), name.into(), color == self.color, cx,
                move |app, cx| { app.color = color; cx.notify(); },
            ));
        }
        let top_bar = div()
            .id("toolbar-bar")
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px_1()
            .py_1()
            .bg(rgb(0x111827))
            .border_b_1()
            .border_color(rgb(0x1e293b))
            .child(button(
                "toolbar-scroll-left".into(),
                "‹".into(),
                false,
                cx,
                |app, cx| app.scroll_toolbar_by(240., cx),
            ))
            .child(toolbar_strip)
            .child(button(
                "toolbar-scroll-right".into(),
                "›".into(),
                false,
                cx,
                |app, cx| app.scroll_toolbar_by(-240., cx),
            ));

        let status = format!(
            "{}   |   {}x{} px   |   {:.0}%   |   {} objects{}",
            self.status, iw, ih, zoom * 100., self.state.annotations.len(),
            if let Some((_, text)) = &self.text_entry { format!("   |   Typing: {text}") }
            else { String::new() },
        );
        let window_controls = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .child(window_control_button("win-minimize", "−", 0x334155, |window, _| {
                window.minimize_window();
            }))
            .child(window_control_button(
                "win-maximize",
                if window.is_maximized() { "❐" } else { "□" },
                0x334155,
                |window, _| {
                    window.zoom_window();
                },
            ))
            .child(window_control_button("win-close", "✕", 0xdc2626, |window, _| {
                window.remove_window();
            }));

        let bottom = div()
            .id("status")
            .w_full()
            .flex()
            .flex_row()
            .gap_1()
            .items_center()
            .px_1()
            .py_1()
            .bg(rgb(0x111827))
            .border_t_1()
            .border_color(rgb(0x1e293b))
            .child(command_button("-", Action::ZoomOut, cx))
            .child(command_button("Fit", Action::Fit, cx))
            .child(command_button("100%", Action::ActualSize, cx))
            .child(command_button("+", Action::ZoomIn, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_xs()
                    .px_1()
                    .text_color(rgb(0xcbd5e1))
                    .child(status),
            )
            .child(toolbar_divider())
            .child(window_controls);

        div()
            .id("root")
            .track_focus(&self.focus)
            .on_modifiers_changed(cx.listener(Self::on_modifiers_changed))
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x0b1120))
            .text_color(rgb(0xe2e8f0))
            .child(top_bar)
            .child(stage)
            .child(bottom)
    }
}

impl ImgToolGpuiApp {
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus.focus(window, cx);
    }
}
