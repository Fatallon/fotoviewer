#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.


mod edit;
mod editor;
mod util;

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, ColorImage, Context, CornerRadius, CursorIcon, FontId, Frame, Id,
    ImageData, Key, Layout, Margin, Modifiers, PointerButton, Rect, Response, RichText, Sense, Stroke, StrokeKind,
    TextureId, TopBottomPanel, Ui, UiBuilder, Vec2, ViewportCommand,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use util::*;

pub const EXTS: &[&str] = &["jpg", "jpeg", "jfif", "png", "gif", "bmp", "webp", "tif", "tiff", "ico", "tga", "qoi"];

// ───────────────────────── Nachrichten der Hintergrund-Threads ─────────────────────────

pub enum Msg {
    Loaded(PathBuf, Result<Decoded, String>),
    Thumb(PathBuf, Option<ColorImage>),
    EditorReady(PathBuf, Result<image::RgbaImage, String>),
    Toast(String),
}

struct Entry {
    tex: Option<TextureId>,
    full: [u32; 2],
    info: Info,
    err: Option<String>,
}

#[derive(Clone)]
struct Shown {
    tex: TextureId,
    full: [u32; 2],
}

// ───────────────────────── Ansicht (Zoom / Pan) ─────────────────────────

#[derive(Clone, Copy)]
pub struct View {
    pub fit: bool,
    pub zoom: f32,
    pub off: Vec2,
}

impl Default for View {
    fn default() -> Self {
        View { fit: true, zoom: 1.0, off: Vec2::ZERO }
    }
}

impl View {
    pub fn scale(&self, avail: Rect, size: Vec2, ppp: f32) -> f32 {
        if self.fit {
            let pad = 44.0;
            ((avail.width() - pad) / size.x).min((avail.height() - pad) / size.y).min(1.0 / ppp).max(0.001)
        } else {
            self.zoom
        }
    }
    pub fn rect(&self, avail: Rect, size: Vec2, ppp: f32) -> Rect {
        let s = self.scale(avail, size, ppp);
        let off = if self.fit { Vec2::ZERO } else { self.off };
        Rect::from_center_size(avail.center() + off, size * s)
    }
    pub fn zoom_to(&mut self, avail: Rect, size: Vec2, ppp: f32, new_scale: f32, anchor: Pos2Ext) {
        let old = self.scale(avail, size, ppp);
        let ns = new_scale.clamp(0.01, 64.0);
        let center = avail.center();
        let off_old = if self.fit { Vec2::ZERO } else { self.off };
        let a = anchor - center;
        self.off = a - (a - off_old) * (ns / old);
        self.zoom = ns;
        self.fit = false;
    }
}
pub type Pos2Ext = egui::Pos2;

/// Gemeinsame Zoom-/Pan-Behandlung für Viewer und Editor.
pub fn zoom_pan(ctx: &Context, resp: &Response, view: &mut View, avail: Rect, size: Vec2, pan_primary: bool) {
    let ppp = ctx.pixels_per_point();
    let old = view.scale(avail, size, ppp);
    let mut factor = 1.0f32;
    if resp.hovered() {
        let (sc, zd) = ctx.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        if zd != 1.0 {
            factor *= zd;
        }
        if sc != 0.0 {
            factor *= (sc * 0.0025).exp();
        }
    }
    if factor != 1.0 {
        let cursor = resp.hover_pos().unwrap_or(avail.center());
        view.zoom_to(avail, size, ppp, old * factor, cursor);
    }
    let pan = (pan_primary && resp.dragged_by(PointerButton::Primary))
        || resp.dragged_by(PointerButton::Middle)
        || resp.dragged_by(PointerButton::Secondary);
    if pan && !view.fit {
        view.off += resp.drag_delta();
        ctx.set_cursor_icon(CursorIcon::Grabbing);
    }
}

// ───────────────────────── Farben ─────────────────────────

#[derive(Clone, Copy)]
pub struct Pal {
    pub dark: bool,
    pub bg: Color32,
    pub bar: Color32,
    pub panel: Color32,
    pub text: Color32,
    pub sub: Color32,
    pub line: Color32,
    pub accent: Color32,
}

pub fn pal(dark: bool) -> Pal {
    if dark {
        Pal {
            dark,
            bg: Color32::from_rgb(30, 30, 32),
            bar: Color32::from_rgb(44, 44, 47),
            panel: Color32::from_rgb(38, 38, 41),
            text: Color32::from_rgb(235, 235, 240),
            sub: Color32::from_rgb(150, 150, 158),
            line: Color32::from_rgb(70, 70, 75),
            accent: Color32::from_rgb(10, 132, 255),
        }
    } else {
        Pal {
            dark,
            bg: Color32::from_rgb(236, 236, 238),
            bar: Color32::from_rgb(246, 246, 247),
            panel: Color32::from_rgb(242, 242, 244),
            text: Color32::from_rgb(30, 30, 34),
            sub: Color32::from_rgb(120, 120, 128),
            line: Color32::from_rgb(208, 208, 212),
            accent: Color32::from_rgb(0, 122, 255),
        }
    }
}

fn setup_style(ctx: &Context) {
    // Schrift: Segoe UI (kommt dem San-Francisco-Look am nächsten)
    let mut fonts = egui::FontDefinitions::default();
    for p in [
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "C:\\Windows\\Fonts\\SegUIVar.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
    ] {
        if let Ok(bytes) = std::fs::read(p) {
            fonts.font_data.insert("ui".into(), Arc::new(egui::FontData::from_owned(bytes)));
            fonts.families.get_mut(&egui::FontFamily::Proportional).unwrap().insert(0, "ui".into());
            break;
        }
    }
    ctx.set_fonts(fonts);
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        let p = pal(theme == egui::Theme::Dark);
        ctx.style_mut_of(theme, |s| {
            use egui::TextStyle::*;
            s.text_styles.insert(Body, FontId::proportional(14.0));
            s.text_styles.insert(Button, FontId::proportional(14.0));
            s.text_styles.insert(Small, FontId::proportional(12.0));
            s.text_styles.insert(Heading, FontId::proportional(17.0));
            s.spacing.item_spacing = vec2(8.0, 7.0);
            s.spacing.button_padding = vec2(11.0, 5.0);
            s.spacing.slider_width = 200.0;
            s.spacing.interact_size.y = 26.0;
            let r = CornerRadius::same(7);
            let v = &mut s.visuals;
            v.widgets.noninteractive.corner_radius = r;
            v.widgets.inactive.corner_radius = r;
            v.widgets.hovered.corner_radius = r;
            v.widgets.active.corner_radius = r;
            v.widgets.open.corner_radius = r;
            v.window_corner_radius = CornerRadius::same(10);
            v.menu_corner_radius = CornerRadius::same(9);
            v.selection.bg_fill = p.accent;
            v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
            v.hyperlink_color = p.accent;
            v.panel_fill = p.panel;
            v.window_fill = p.bar;
            v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
            v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
            v.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text);
            v.widgets.active.fg_stroke = Stroke::new(1.0, p.text);
            if theme == egui::Theme::Dark {
                v.widgets.inactive.weak_bg_fill = Color32::from_rgb(66, 66, 70);
                v.widgets.inactive.bg_fill = Color32::from_rgb(66, 66, 70);
                v.widgets.hovered.weak_bg_fill = Color32::from_rgb(80, 80, 85);
                v.widgets.hovered.bg_fill = Color32::from_rgb(80, 80, 85);
            } else {
                v.widgets.inactive.weak_bg_fill = Color32::from_rgb(226, 226, 230);
                v.widgets.inactive.bg_fill = Color32::from_rgb(226, 226, 230);
                v.widgets.hovered.weak_bg_fill = Color32::from_rgb(214, 214, 219);
                v.widgets.hovered.bg_fill = Color32::from_rgb(214, 214, 219);
            }
            v.widgets.inactive.bg_stroke = Stroke::NONE;
            v.widgets.hovered.bg_stroke = Stroke::NONE;
        });
    }
}

// ───────────────────────── Hilfen für Texturen ─────────────────────────

pub fn tex_opts() -> egui::TextureOptions {
    egui::TextureOptions {
        magnification: egui::TextureFilter::Linear,
        minification: egui::TextureFilter::Linear,
        wrap_mode: egui::TextureWrapMode::ClampToEdge,
        mipmap_mode: Some(egui::TextureFilter::Linear),
    }
}
pub fn alloc_tex(ctx: &Context, name: &str, img: ColorImage) -> TextureId {
    ctx.tex_manager().write().alloc(name.to_owned(), ImageData::Color(Arc::new(img)), tex_opts())
}
pub fn free_tex(ctx: &Context, id: TextureId) {
    ctx.tex_manager().write().free(id);
}

// ───────────────────────── App ─────────────────────────

pub struct App {
    files: Vec<PathBuf>,
    idx: usize,
    cur: Option<PathBuf>,
    cache: HashMap<PathBuf, Entry>,
    pending: HashSet<PathBuf>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    shown: Option<Shown>,
    view: View,
    show_info: bool,
    show_strip: bool,
    slideshow: Option<Instant>,
    thumbs: HashMap<PathBuf, Option<TextureId>>,
    thumb_pending: HashSet<PathBuf>,
    editor: Option<editor::Editor>,
    edit_loading: Option<(PathBuf, Option<editor::Quick>)>,
    toast: Option<(String, Instant)>,
    fullscreen: bool,
    overwrite_ok: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, arg: Option<PathBuf>) -> Self {
        setup_style(&cc.egui_ctx);
        let (tx, rx) = channel();
        let mut app = App {
            files: vec![],
            idx: 0,
            cur: None,
            cache: HashMap::new(),
            pending: HashSet::new(),
            tx,
            rx,
            shown: None,
            view: View::default(),
            show_info: false,
            show_strip: false,
            slideshow: None,
            thumbs: HashMap::new(),
            thumb_pending: HashSet::new(),
            editor: None,
            edit_loading: None,
            toast: None,
            fullscreen: false,
            overwrite_ok: false,
        };
        if let Some(p) = arg {
            app.open_path(&cc.egui_ctx, p);
        }
        app
    }

    pub fn toast(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now()));
    }

    fn open_path(&mut self, ctx: &Context, path: PathBuf) {
        let path = if path.is_dir() {
            let list = list_images(&path);
            match list.first() {
                Some(p) => p.clone(),
                None => {
                    self.toast("Keine Bilder in diesem Ordner");
                    return;
                }
            }
        } else {
            path
        };
        let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let mut files = list_images(&dir);
        if !files.iter().any(|p| p == &path) {
            files.push(path.clone());
            files.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
        }
        self.idx = files.iter().position(|p| p == &path).unwrap_or(0);
        self.files = files;
        self.thumbs.clear();
        self.thumb_pending.clear();
        self.goto(ctx, self.idx);
    }

    fn request(&mut self, ctx: &Context, path: &Path) {
        if self.cache.contains_key(path) || self.pending.contains(path) {
            return;
        }
        self.pending.insert(path.to_path_buf());
        let (tx, ctx2, p) = (self.tx.clone(), ctx.clone(), path.to_path_buf());
        rayon::spawn_fifo(move || {
            let r = decode_for_view(&p);
            let _ = tx.send(Msg::Loaded(p, r));
            ctx2.request_repaint();
        });
    }

    fn goto(&mut self, ctx: &Context, idx: usize) {
        if self.files.is_empty() {
            self.cur = None;
            return;
        }
        let idx = idx.min(self.files.len() - 1);
        self.idx = idx;
        let cur = self.files[idx].clone();
        self.cur = Some(cur.clone());
        self.view = View::default();
        self.request(ctx, &cur);
        let n = self.files.len();
        if n > 1 {
            let next = self.files[(idx + 1) % n].clone();
            let prev = self.files[(idx + n - 1) % n].clone();
            self.request(ctx, &next);
            self.request(ctx, &prev);
        }
        self.evict(ctx);
        self.sync_shown();
    }

    fn evict(&mut self, ctx: &Context) {
        let n = self.files.len();
        let mut keep: HashSet<PathBuf> = HashSet::new();
        for d in [-2i64, -1, 0, 1, 2] {
            if n > 0 {
                let i = (self.idx as i64 + d).rem_euclid(n as i64) as usize;
                keep.insert(self.files[i].clone());
            }
        }
        let shown_tex = self.shown.as_ref().map(|s| s.tex);
        let remove: Vec<PathBuf> = self
            .cache
            .iter()
            .filter(|(p, e)| !keep.contains(*p) && e.tex != shown_tex)
            .map(|(p, _)| p.clone())
            .collect();
        for p in remove {
            if let Some(e) = self.cache.remove(&p) {
                if let Some(t) = e.tex {
                    free_tex(ctx, t);
                }
            }
        }
    }

    fn sync_shown(&mut self) {
        if let Some(p) = &self.cur {
            if let Some(e) = self.cache.get(p) {
                if let Some(t) = e.tex {
                    self.shown = Some(Shown { tex: t, full: e.full });
                }
            }
        }
    }

    fn pump(&mut self, ctx: &Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Loaded(path, res) => {
                    self.pending.remove(&path);
                    // wurde die Datei inzwischen schon entfernt / ist weit weg? Dann verwerfen.
                    let entry = match res {
                        Ok(d) => {
                            let t = ctx.tex_manager().write().alloc(path.to_string_lossy().to_string(), ImageData::Color(d.color.clone()), tex_opts());
                            Entry { tex: Some(t), full: d.full, info: d.info, err: None }
                        }
                        Err(e) => Entry { tex: None, full: [0, 0], info: Info::default(), err: Some(e) },
                    };
                    if let Some(old) = self.cache.insert(path, entry) {
                        if let Some(t) = old.tex {
                            free_tex(ctx, t);
                        }
                    }
                    self.sync_shown();
                    self.evict(ctx);
                }
                Msg::Thumb(path, img) => {
                    self.thumb_pending.remove(&path);
                    let t = img.map(|i| alloc_tex(ctx, "thumb", i));
                    self.thumbs.insert(path, t);
                }
                Msg::EditorReady(path, res) => {
                    let quick = self.edit_loading.take().and_then(|(_, q)| q);
                    match res {
                        Ok(img) => {
                            let mut ed = editor::Editor::new(ctx, path, img);
                            if let Some(q) = quick {
                                ed.quick(ctx, q);
                            }
                            self.editor = Some(ed);
                            self.view = View::default();
                            self.slideshow = None;
                        }
                        Err(e) => self.toast(format!("Bearbeiten nicht möglich: {e}")),
                    }
                }
                Msg::Toast(s) => self.toast(s),
            }
        }
    }

    fn step(&mut self, ctx: &Context, d: i64) {
        let n = self.files.len();
        if n < 2 {
            return;
        }
        let i = (self.idx as i64 + d).rem_euclid(n as i64) as usize;
        self.goto(ctx, i);
        if self.slideshow.is_some() {
            self.slideshow = Some(Instant::now());
        }
    }

    fn open_dialog(&mut self, ctx: &Context) {
        if let Some(p) = rfd::FileDialog::new().add_filter("Bilder", EXTS).add_filter("Alle Dateien", &["*"]).pick_file() {
            self.open_path(ctx, p);
        }
    }

    fn start_edit(&mut self, ctx: &Context, quick: Option<editor::Quick>) {
        let Some(path) = self.cur.clone() else { return };
        if self.edit_loading.is_some() || self.editor.is_some() {
            return;
        }
        if let Some(Entry { err: Some(_), .. }) = self.cache.get(&path) {
            return;
        }
        self.edit_loading = Some((path.clone(), quick));
        let (tx, ctx2) = (self.tx.clone(), ctx.clone());
        rayon::spawn(move || {
            let r = decode_full(&path);
            let _ = tx.send(Msg::EditorReady(path, r));
            ctx2.request_repaint();
        });
    }

    fn delete_current(&mut self, ctx: &Context) {
        let Some(p) = self.cur.clone() else { return };
        match trash::delete(&p) {
            Ok(_) => {
                self.files.retain(|f| f != &p);
                if let Some(e) = self.cache.remove(&p) {
                    if let Some(t) = e.tex {
                        if self.shown.as_ref().map(|s| s.tex) == Some(t) {
                            self.shown = None;
                        }
                        free_tex(ctx, t);
                    }
                }
                self.toast("In den Papierkorb verschoben");
                if self.files.is_empty() {
                    self.cur = None;
                    self.shown = None;
                } else {
                    let i = self.idx.min(self.files.len() - 1);
                    self.goto(ctx, i);
                }
            }
            Err(e) => self.toast(format!("Löschen fehlgeschlagen: {e}")),
        }
    }

    fn copy_current(&mut self, ctx: &Context) {
        let Some(p) = self.cur.clone() else { return };
        let (tx, ctx2) = (self.tx.clone(), ctx.clone());
        rayon::spawn(move || {
            let msg = match decode_full(&p) {
                Ok(img) => match arboard::Clipboard::new().and_then(|mut c| {
                    c.set_image(arboard::ImageData {
                        width: img.width() as usize,
                        height: img.height() as usize,
                        bytes: std::borrow::Cow::Owned(img.into_raw()),
                    })
                }) {
                    Ok(_) => "Bild in die Zwischenablage kopiert".to_string(),
                    Err(e) => format!("Kopieren fehlgeschlagen: {e}"),
                },
                Err(e) => format!("Kopieren fehlgeschlagen: {e}"),
            };
            let _ = tx.send(Msg::Toast(msg));
            ctx2.request_repaint();
        });
    }

    fn toggle_fullscreen(&mut self, ctx: &Context) {
        self.fullscreen = !self.fullscreen;
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
    }

    // ───────────── Fenster-Ränder zum Skalieren ─────────────

    fn edge_resize(&mut self, ctx: &Context) {
        if self.fullscreen {
            return;
        }
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if maximized {
            return;
        }
        use egui::viewport::ResizeDirection as D;
        let rect = ctx.content_rect();
        let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else { return };
        let m = 5.0;
        let (l, r, t, b) = (p.x < rect.left() + m, p.x > rect.right() - m, p.y < rect.top() + m, p.y > rect.bottom() - m);
        let dir = match (l, r, t, b) {
            (true, _, true, _) => Some((D::NorthWest, CursorIcon::ResizeNwSe)),
            (_, true, true, _) => Some((D::NorthEast, CursorIcon::ResizeNeSw)),
            (true, _, _, true) => Some((D::SouthWest, CursorIcon::ResizeNeSw)),
            (_, true, _, true) => Some((D::SouthEast, CursorIcon::ResizeNwSe)),
            (true, ..) => Some((D::West, CursorIcon::ResizeHorizontal)),
            (_, true, ..) => Some((D::East, CursorIcon::ResizeHorizontal)),
            (_, _, true, _) => Some((D::North, CursorIcon::ResizeVertical)),
            (_, _, _, true) => Some((D::South, CursorIcon::ResizeVertical)),
            _ => None,
        };
        if let Some((d, icon)) = dir {
            ctx.set_cursor_icon(icon);
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(d));
            }
        }
    }

    // ───────────── Tastaturkürzel ─────────────

    fn shortcuts(&mut self, ctx: &Context) {
        // Datei per Drag & Drop
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if let Some(p) = dropped.into_iter().filter_map(|f| f.path).next() {
            if self.editor.is_none() {
                self.open_path(ctx, p);
            }
        }
        let typing = ctx.wants_keyboard_input();
        let cmd = |ctx: &Context, k: Key| ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, k));
        if cmd(ctx, Key::O) && self.editor.is_none() {
            self.open_dialog(ctx);
        }
        if self.editor.is_some() {
            return; // der Editor behandelt seine Kürzel selbst
        }
        if cmd(ctx, Key::C) {
            self.copy_current(ctx);
        }
        if typing {
            return;
        }
        let (pressed, shift) = ctx.input(|i| {
            let mut v = vec![];
            for k in [
                Key::ArrowRight, Key::ArrowLeft, Key::ArrowDown, Key::ArrowUp, Key::Space, Key::Backspace, Key::Home,
                Key::End, Key::Plus, Key::Equals, Key::Minus, Key::Num0, Key::Num1, Key::F, Key::F11, Key::Escape, Key::I,
                Key::T, Key::E, Key::R, Key::Delete, Key::S, Key::PageDown, Key::PageUp,
            ] {
                if i.key_pressed(k) {
                    v.push(k);
                }
            }
            (v, i.modifiers.shift)
        });
        for k in pressed {
            match k {
                Key::ArrowRight | Key::ArrowDown | Key::Space | Key::PageDown => self.step(ctx, 1),
                Key::ArrowLeft | Key::ArrowUp | Key::Backspace | Key::PageUp => self.step(ctx, -1),
                Key::Home => self.goto(ctx, 0),
                Key::End => self.goto(ctx, self.files.len().saturating_sub(1)),
                Key::Plus | Key::Equals => self.zoom_step(ctx, 1.25),
                Key::Minus => self.zoom_step(ctx, 0.8),
                Key::Num0 => self.view = View::default(),
                Key::Num1 => self.zoom_actual(ctx),
                Key::F | Key::F11 => self.toggle_fullscreen(ctx),
                Key::Escape => {
                    if self.fullscreen {
                        self.toggle_fullscreen(ctx);
                    }
                    self.slideshow = None;
                }
                Key::I => self.show_info = !self.show_info,
                Key::T => self.show_strip = !self.show_strip,
                Key::E => self.start_edit(ctx, None),
                Key::R => self.start_edit(ctx, Some(if shift { editor::Quick::RotL } else { editor::Quick::RotR })),
                Key::Delete => self.delete_current(ctx),
                Key::S => {
                    self.slideshow = if self.slideshow.is_some() { None } else { Some(Instant::now()) };
                    if self.slideshow.is_some() {
                        self.toast("Diashow gestartet – Esc oder S beendet sie");
                    }
                }
                _ => {}
            }
        }
    }

    fn zoom_step(&mut self, ctx: &Context, f: f32) {
        if let Some(s) = &self.shown {
            let avail = self.last_avail(ctx);
            let size = vec2(s.full[0] as f32, s.full[1] as f32);
            let ppp = ctx.pixels_per_point();
            let cur = self.view.scale(avail, size, ppp);
            self.view.zoom_to(avail, size, ppp, cur * f, avail.center());
        }
    }

    fn zoom_actual(&mut self, ctx: &Context) {
        if let Some(s) = &self.shown {
            let avail = self.last_avail(ctx);
            let size = vec2(s.full[0] as f32, s.full[1] as f32);
            let ppp = ctx.pixels_per_point();
            self.view.zoom_to(avail, size, ppp, 1.0 / ppp, avail.center());
        }
    }

    fn last_avail(&self, ctx: &Context) -> Rect {
        let r = ctx.content_rect();
        Rect::from_min_max(r.min + vec2(0.0, 46.0), r.max - vec2(if self.show_info { 280.0 } else { 0.0 }, 40.0))
    }
}

// ───────────────────────── Oberfläche ─────────────────────────

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.pump(ctx);
        {
            let t = self.cur.as_ref().and_then(|p| p.file_name()).map(|n| format!("{} – Fotoviewer", n.to_string_lossy())).unwrap_or_else(|| "Fotoviewer".into());
            ctx.send_viewport_cmd(ViewportCommand::Title(t));
        }
        self.shortcuts(ctx);

        if let Some(t) = self.slideshow {
            if self.editor.is_none() && t.elapsed() > Duration::from_millis(3500) {
                self.step(ctx, 1);
                self.slideshow = Some(Instant::now());
            }
            ctx.request_repaint_after(Duration::from_millis(400));
        }

        let dark = ctx.style().visuals.dark_mode;
        let p = pal(dark);

        if !self.fullscreen {
            self.title_bar(ctx, &p);
        }
        if self.editor.is_some() {
            let mut ed = self.editor.take().unwrap();
            let action = ed.ui(ctx, &p, self.fullscreen, &mut self.overwrite_ok);
            match action {
                editor::Action::None => self.editor = Some(ed),
                editor::Action::Close { saved_path } => {
                    ed.release(ctx);
                    if let Some(sp) = saved_path {
                        // Bild neu laden
                        if let Some(e) = self.cache.remove(&sp) {
                            if let Some(t) = e.tex {
                                if self.shown.as_ref().map(|s| s.tex) == Some(t) {
                                    self.shown = None;
                                }
                                free_tex(ctx, t);
                            }
                        }
                        self.pending.remove(&sp);
                        let dir_ok = sp.parent() == self.cur.as_ref().and_then(|c| c.parent());
                        if dir_ok && !self.files.contains(&sp) {
                            self.files.push(sp.clone());
                            self.files.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
                        }
                        if let Some(i) = self.files.iter().position(|f| f == &sp) {
                            self.thumbs.remove(&sp);
                            self.goto(ctx, i);
                        }
                        self.toast("Gespeichert");
                    }
                }
                editor::Action::Toast(s) => {
                    self.toast(s);
                    self.editor = Some(ed);
                }
            }
        } else {
            self.viewer_ui(ctx, &p);
        }

        if self.edit_loading.is_some() {
            egui::Area::new(Id::new("edit_loading")).anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
                Frame::new().fill(p.bar).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(16)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new());
                        ui.label("Bild wird für die Bearbeitung geladen …");
                    });
                });
            });
        }

        // Hinweis-Toast
        if let Some((s, t)) = &self.toast {
            if t.elapsed() < Duration::from_millis(2600) {
                let s = s.clone();
                egui::Area::new(Id::new("toast")).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -64.0)).interactable(false).show(ctx, |ui| {
                    Frame::new()
                        .fill(Color32::from_black_alpha(215))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(16, 9))
                        .show(ui, |ui| {
                            ui.label(RichText::new(s).color(Color32::WHITE));
                        });
                });
                ctx.request_repaint_after(Duration::from_millis(300));
            } else {
                self.toast = None;
            }
        }
    }
}

impl App {
    // ───────────── Titelleiste im macOS-Stil ─────────────

    fn title_bar(&mut self, ctx: &Context, p: &Pal) {
        let editing = self.editor.is_some();
        TopBottomPanel::top("titlebar")
            .exact_height(46.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.bar))
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                ui.painter().line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, p.line));
                // linke Seite: Menü
                let left = Rect::from_min_max(pos2(rect.left() + 12.0, rect.top()), pos2(rect.left() + 120.0, rect.bottom()));
                ui.scope_builder(UiBuilder::new().max_rect(left).layout(Layout::left_to_right(Align::Center)), |ui| {
                    ui.menu_button("Datei", |ui| {
                        if ui.button("Öffnen …    Strg+O").clicked() {
                            ui.close();
                            if !editing {
                                self.open_dialog(ctx);
                            }
                        }
                        if !editing && self.cur.is_some() {
                            if ui.button("In den Papierkorb    Entf").clicked() {
                                ui.close();
                                self.delete_current(ctx);
                            }
                            if ui.button("Im Ordner anzeigen").clicked() {
                                ui.close();
                                if let Some(c) = &self.cur {
                                    show_in_folder(c);
                                }
                            }
                            if ui.button("Bild kopieren    Strg+C").clicked() {
                                ui.close();
                                self.copy_current(ctx);
                            }
                        }
                        ui.separator();
                        if ui.button("Als Standard-Fotoviewer festlegen …").clicked() {
                            ui.close();
                            open_default_apps_settings();
                            self.toast("Wähle in den Windows-Einstellungen „Fotoviewer“ als Standard für Fotos");
                        }
                    });
                });

                // Mitte + rechts
                let right_w = if editing { 230.0 } else { 330.0 };
                let center = Rect::from_min_max(pos2(rect.left() + 130.0, rect.top()), pos2(rect.right() - right_w - 8.0, rect.bottom()));
                let right = Rect::from_min_max(pos2(rect.right() - right_w, rect.top()), pos2(rect.right() - 12.0, rect.bottom()));

                if editing {
                    // Tabs und Buttons werden vom Editor selbst gezeichnet
                    let mut ed = self.editor.take().unwrap();
                    ui.scope_builder(UiBuilder::new().max_rect(center).layout(Layout::left_to_right(Align::Center)), |ui| {
                        ed.tool_tabs(ui);
                    });
                    ui.scope_builder(UiBuilder::new().max_rect(right).layout(Layout::right_to_left(Align::Center)), |ui| {
                        ed.title_buttons(ui);
                    });
                    self.editor = Some(ed);
                } else {
                    // Titel in der Mitte
                    if let Some(path) = &self.cur {
                        let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                        let sub = self
                            .cache
                            .get(path)
                            .filter(|e| e.err.is_none())
                            .map(|e| format!("{} × {}  ·  {}", e.full[0], e.full[1], human_size(e.info.file_size)))
                            .unwrap_or_default();
                        let c = center.center();
                        let clip = ui.painter().with_clip_rect(center);
                        clip.text(c - vec2(0.0, 8.0), Align2::CENTER_CENTER, elide(&name, 46), FontId::proportional(14.0), p.text);
                        clip.text(c + vec2(0.0, 9.0), Align2::CENTER_CENTER, sub, FontId::proportional(11.5), p.sub);
                    } else {
                        ui.painter().text(center.center(), Align2::CENTER_CENTER, "Fotoviewer", FontId::proportional(14.0), p.text);
                    }
                    ui.scope_builder(UiBuilder::new().max_rect(right).layout(Layout::right_to_left(Align::Center)), |ui| {
                        let has = self.cur.is_some() && self.shown.is_some();
                        if ui.add_enabled(has, egui::Button::new(RichText::new("Bearbeiten").color(Color32::WHITE)).fill(p.accent)).clicked() {
                            self.start_edit(ctx, None);
                        }
                        if ui.add_enabled(has, egui::Button::new("Drehen")).on_hover_text("Nach rechts drehen (R)").clicked() {
                            self.start_edit(ctx, Some(editor::Quick::RotR));
                        }
                        if ui.add_enabled(has, egui::Button::new("1:1")).on_hover_text("Originalgröße (1)").clicked() {
                            self.zoom_actual(ctx);
                        }
                        if ui.add_enabled(has, egui::Button::new("Einpassen")).on_hover_text("Ins Fenster einpassen (0)").clicked() {
                            self.view = View::default();
                        }
                    });
                }
            });
    }

    pub fn confirm_discard(&self) -> bool {
        match &self.editor {
            Some(ed) if ed.dirty() => rfd::MessageDialog::new()
                .set_title("Änderungen verwerfen?")
                .set_description("Du hast ungespeicherte Änderungen. Wirklich verwerfen?")
                .set_buttons(rfd::MessageButtons::YesNo)
                .show()
                == rfd::MessageDialogResult::Yes,
            _ => true,
        }
    }

    // ───────────── Viewer ─────────────

    fn viewer_ui(&mut self, ctx: &Context, p: &Pal) {
        let n = self.files.len();
        if !self.fullscreen {
            // untere Leiste
            TopBottomPanel::bottom("navbar")
                .exact_height(40.0)
                .show_separator_line(false)
                .frame(Frame::new().fill(p.bar))
                .show(ctx, |ui| {
                    let rect = ui.max_rect();
                    ui.painter().line_segment([rect.left_top(), rect.right_top()], Stroke::new(1.0, p.line));
                    let has = n > 0;
                    ui.scope_builder(UiBuilder::new().max_rect(rect.shrink2(vec2(12.0, 0.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
                        if ui.add_enabled(has && n > 1, egui::Button::new("‹").min_size(vec2(32.0, 24.0))).on_hover_text("Vorheriges Bild (←)").clicked() {
                            self.step(ctx, -1);
                        }
                        if ui.add_enabled(has && n > 1, egui::Button::new("›").min_size(vec2(32.0, 24.0))).on_hover_text("Nächstes Bild (→)").clicked() {
                            self.step(ctx, 1);
                        }
                        if has {
                            ui.label(RichText::new(format!("{} von {}", self.idx + 1, n)).color(p.sub));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_enabled_ui(has, |ui| {
                                if ui.selectable_label(self.show_info, "Info").on_hover_text("Informationen (I)").clicked() {
                                    self.show_info = !self.show_info;
                                }
                                if ui.selectable_label(self.show_strip, "Filmstreifen").on_hover_text("Miniaturen (T)").clicked() {
                                    self.show_strip = !self.show_strip;
                                }
                                if ui.selectable_label(self.slideshow.is_some(), "Diashow").on_hover_text("Diashow (S)").clicked() {
                                    self.slideshow = if self.slideshow.is_some() { None } else { Some(Instant::now()) };
                                }
                                if ui.button("Vollbild").on_hover_text("Vollbild (F11)").clicked() {
                                    self.toggle_fullscreen(ctx);
                                }
                            });
                            if let Some(s) = &self.shown {
                                let avail = self.last_avail(ctx);
                                let sc = self.view.scale(avail, vec2(s.full[0] as f32, s.full[1] as f32), ctx.pixels_per_point()) * ctx.pixels_per_point();
                                ui.label(RichText::new(format!("{:.0} %", sc * 100.0)).color(p.sub));
                            }
                        });
                    });
                });

            if self.show_strip && n > 0 {
                self.filmstrip(ctx, p);
            }
            if self.show_info {
                egui::SidePanel::right("info")
                    .exact_width(270.0)
                    .show_separator_line(false)
                    .frame(Frame::new().fill(p.panel).inner_margin(Margin::same(14)))
                    .show(ctx, |ui| {
                        let r = ui.max_rect();
                        ui.painter().line_segment([r.left_top() - vec2(14.0, 14.0), r.left_bottom() + vec2(-14.0, 14.0)], Stroke::new(1.0, p.line));
                        self.info_panel(ui, p);
                    });
            }
        }

        egui::CentralPanel::default().frame(Frame::new().fill(if self.fullscreen { Color32::BLACK } else { p.bg })).show(ctx, |ui| {
            let avail = ui.max_rect();
            let resp = ui.allocate_rect(avail, Sense::click_and_drag());
            let shown_c = self.shown.clone();
            let cur_c = self.cur.clone();
            match (&shown_c, &cur_c) {
                (Some(s), Some(cur)) => {
                    let size = vec2(s.full[0] as f32, s.full[1] as f32);
                    zoom_pan(ctx, &resp, &mut self.view, avail, size, true);
                    let r = self.view.rect(avail, size, ctx.pixels_per_point());
                    let painter = ui.painter_at(avail);
                    // Schatten
                    if !self.fullscreen {
                        painter.rect_filled(r.expand(1.0), CornerRadius::same(2), Color32::from_black_alpha(if p.dark { 90 } else { 40 }));
                    }
                    painter.image(s.tex, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    if resp.double_clicked() {
                        if self.view.fit {
                            let pos = resp.hover_pos().unwrap_or(avail.center());
                            let ppp = ctx.pixels_per_point();
                            self.view.zoom_to(avail, size, ppp, 1.0 / ppp, pos);
                        } else {
                            self.view = View::default();
                            if self.fullscreen {
                                self.toggle_fullscreen(ctx);
                            }
                        }
                    }
                    if resp.hovered() && !self.view.fit {
                        ctx.set_cursor_icon(CursorIcon::Grab);
                    }
                    if self.cache.get(cur).map(|e| e.err.is_some()).unwrap_or(false) || self.pending.contains(cur) {
                        // Fehler/Laden wird unten behandelt
                    }
                    if self.pending.contains(cur) && !self.cache.contains_key(cur) {
                        let c = avail.right_top() + vec2(-24.0, 24.0);
                        ui.put(Rect::from_center_size(c, vec2(20.0, 20.0)), egui::Spinner::new());
                    }
                    if let Some(Entry { err: Some(e), .. }) = self.cache.get(cur) {
                        painter.text(avail.center(), Align2::CENTER_CENTER, format!("Datei konnte nicht geöffnet werden\n{e}"), FontId::proportional(15.0), p.sub);
                    }
                }
                (None, Some(cur)) => {
                    if let Some(Entry { err: Some(e), .. }) = self.cache.get(cur) {
                        ui.painter().text(
                            avail.center(),
                            Align2::CENTER_CENTER,
                            format!("Datei konnte nicht geöffnet werden\n{e}"),
                            FontId::proportional(15.0),
                            p.sub,
                        );
                    } else {
                        ui.put(Rect::from_center_size(avail.center(), vec2(32.0, 32.0)), egui::Spinner::new().size(28.0));
                    }
                }
                _ => self.welcome(ui, avail, p, ctx),
            }
            // Navigations-Pfeile beim Überfahren
            if !self.fullscreen && n > 1 {
                if let Some(h) = ctx.input(|i| i.pointer.hover_pos()) {
                    if avail.contains(h) {
                        for (dir, x) in [(-1i64, avail.left() + 36.0), (1, avail.right() - 36.0)] {
                            let c = pos2(x, avail.center().y);
                            if h.distance(c) < 90.0 || (h.x - c.x).abs() < 70.0 && (h.y - c.y).abs() < 110.0 {
                                let rr = Rect::from_center_size(c, vec2(40.0, 40.0));
                                let rs = ui.interact(rr, Id::new(("navarrow", dir)), Sense::click());
                                ui.painter().circle_filled(c, 20.0, Color32::from_black_alpha(if rs.hovered() { 170 } else { 110 }));
                                ui.painter().text(c, Align2::CENTER_CENTER, if dir < 0 { "‹" } else { "›" }, FontId::proportional(26.0), Color32::WHITE);
                                if rs.clicked() {
                                    self.step(ctx, dir);
                                }
                            }
                        }
                    }
                }
            }
        });
    }

    fn welcome(&mut self, ui: &mut Ui, avail: Rect, p: &Pal, ctx: &Context) {
        let c = avail.center();
        ui.painter().text(c - vec2(0.0, 70.0), Align2::CENTER_CENTER, "Fotoviewer", FontId::proportional(30.0), p.text);
        ui.painter().text(c - vec2(0.0, 36.0), Align2::CENTER_CENTER, "Ziehe ein Foto hierher oder öffne eines.", FontId::proportional(15.0), p.sub);
        let b = Rect::from_center_size(c + vec2(0.0, 8.0), vec2(150.0, 34.0));
        if ui.put(b, egui::Button::new(RichText::new("Foto öffnen …").color(Color32::WHITE)).fill(p.accent)).clicked() {
            self.open_dialog(ctx);
        }
        let b2 = Rect::from_center_size(c + vec2(0.0, 52.0), vec2(300.0, 30.0));
        if ui.put(b2, egui::Button::new("Als Standard-Fotoviewer festlegen …")).clicked() {
            open_default_apps_settings();
        }
    }

    fn info_panel(&mut self, ui: &mut Ui, p: &Pal) {
        let Some(path) = self.cur.clone() else { return };
        ui.label(RichText::new("Informationen").size(16.0).strong());
        ui.add_space(6.0);
        let row = |ui: &mut Ui, k: &str, v: String| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(k).color(p.sub));
            });
            ui.label(v);
            ui.add_space(2.0);
        };
        row(ui, "Name", path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
        row(ui, "Ordner", path.parent().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
        if let Some(e) = self.cache.get(&path) {
            if e.err.is_none() {
                row(ui, "Abmessungen", format!("{} × {} Pixel  ({:.1} MP)", e.full[0], e.full[1], e.full[0] as f64 * e.full[1] as f64 / 1e6));
                row(ui, "Dateigröße", human_size(e.info.file_size));
                row(ui, "Format", e.info.format.clone());
                if let Some(m) = e.info.modified {
                    let dt: chrono::DateTime<chrono::Local> = m.into();
                    row(ui, "Geändert", dt.format("%d.%m.%Y, %H:%M").to_string());
                }
                if !e.info.exif.is_empty() {
                    ui.add_space(6.0);
                    ui.separator();
                    ui.label(RichText::new("Aufnahme").strong());
                    for (k, v) in &e.info.exif {
                        row(ui, k, v.clone());
                    }
                }
            }
        }
    }

    fn filmstrip(&mut self, ctx: &Context, p: &Pal) {
        TopBottomPanel::bottom("strip")
            .exact_height(88.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.panel))
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                ui.painter().line_segment([rect.left_top(), rect.right_top()], Stroke::new(1.0, p.line));
                let cell = 74.0;
                let n = self.files.len();
                let visible = ((rect.width() / cell) as i64 / 2 + 2).max(2);
                let center_x = rect.center().x;
                let cy = rect.center().y;
                let mut request: Vec<PathBuf> = vec![];
                let mut clicked: Option<usize> = None;
                for d in -visible..=visible {
                    let i = self.idx as i64 + d;
                    if i < 0 || i >= n as i64 {
                        continue;
                    }
                    let path = &self.files[i as usize];
                    let r = Rect::from_center_size(pos2(center_x + d as f32 * cell, cy), vec2(cell - 8.0, cell - 8.0));
                    if !rect.contains_rect(r.shrink(1.0)) && !(rect.intersects(r)) {
                        continue;
                    }
                    let resp = ui.interact(r, Id::new(("thumb", i)), Sense::click());
                    let painter = ui.painter_at(rect);
                    painter.rect_filled(r, CornerRadius::same(6), if p.dark { Color32::from_rgb(55, 55, 60) } else { Color32::from_rgb(222, 222, 226) });
                    match self.thumbs.get(path) {
                        Some(Some(t)) => {
                            // Bild mittig einpassen (Seitenverhältnis über Texturgröße)
                            let sz = ctx.tex_manager().read().meta(*t).map(|m| m.size).unwrap_or([1, 1]);
                            let (tw, th) = (sz[0] as f32, sz[1] as f32);
                            let s = (r.width() / tw).min(r.height() / th);
                            let ir = Rect::from_center_size(r.center(), vec2(tw * s, th * s));
                            painter.image(*t, ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                        }
                        Some(None) => {}
                        None => request.push(path.clone()),
                    }
                    if d == 0 {
                        painter.rect_stroke(r.expand(2.0), CornerRadius::same(8), Stroke::new(2.5, p.accent), StrokeKind::Outside);
                    }
                    if resp.clicked() {
                        clicked = Some(i as usize);
                    }
                }
                for path in request {
                    if self.thumb_pending.len() < 6 && self.thumb_pending.insert(path.clone()) {
                        let (tx, ctx2) = (self.tx.clone(), ctx.clone());
                        rayon::spawn_fifo(move || {
                            let t = make_thumb(&path);
                            let _ = tx.send(Msg::Thumb(path, t));
                            ctx2.request_repaint();
                        });
                    }
                }
                if let Some(i) = clicked {
                    self.goto(ctx, i);
                }
            });
    }
}

// ───────────────────────── Start ─────────────────────────

fn main() -> eframe::Result<()> {
    let arg = std::env::args_os().nth(1).map(PathBuf::from).filter(|p| p.exists());
    let icon = image::load_from_memory(include_bytes!("../assets/icon256.png")).ok().map(|i| {
        let rgba = i.into_rgba8();
        egui::IconData { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw() }
    });
    let mut vp = egui::ViewportBuilder::default()
        .with_title("Fotoviewer")
        .with_inner_size([1180.0, 780.0])
        .with_min_inner_size([980.0, 560.0])
        .with_decorations(true)
        .with_drag_and_drop(true);
    if let Some(i) = icon {
        vp = vp.with_icon(Arc::new(i));
    }
    let opts = eframe::NativeOptions { viewport: vp, vsync: true, multisampling: 0, ..Default::default() };
    eframe::run_native(
        "Fotoviewer",
        opts,
        Box::new(move |cc| {
            cc.egui_ctx.set_theme(egui::ThemePreference::System);
            Ok(Box::new(App::new(cc, arg)))
        }),
    )
}
