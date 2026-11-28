// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Bearbeitungsmodus: Anpassen, Filter, Zuschneiden, Drehen, Zensieren, Zeichnen, Formen, Text.

use crate::edit::{self, Adjust, CensorMode, Filter, ShapeKind};
use crate::util::{save_image, to_color};
use crate::{alloc_tex, free_tex, zoom_pan, Pal, View};
use ab_glyph::FontArc;
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, Context, CornerRadius, CursorIcon, FontId, Frame, ImageData, Key, Layout,
    Margin, Modifiers, PointerButton, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, TextureId, TopBottomPanel,
    Ui, Vec2,
};
use image::{imageops, RgbaImage};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Quick {
    RotL,
    RotR,
}

pub enum Action {
    None,
    Close { saved_path: Option<PathBuf> },
    Toast(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Adjust,
    Filter,
    Crop,
    Rotate,
    Censor,
    Draw,
    Shapes,
    Text,
}

const TOOLS: [(Tool, &str); 8] = [
    (Tool::Adjust, "Anpassen"),
    (Tool::Filter, "Filter"),
    (Tool::Crop, "Zuschneiden"),
    (Tool::Rotate, "Drehen"),
    (Tool::Censor, "Zensieren"),
    (Tool::Draw, "Zeichnen"),
    (Tool::Shapes, "Formen"),
    (Tool::Text, "Text"),
];

#[derive(Clone, Copy)]
enum CropDrag {
    Move,
    Resize(bool, bool, bool, bool), // links, rechts, oben, unten
}

const SWATCHES: [Color32; 9] = [
    Color32::from_rgb(255, 255, 255),
    Color32::from_rgb(0, 0, 0),
    Color32::from_rgb(255, 59, 48),
    Color32::from_rgb(255, 149, 0),
    Color32::from_rgb(255, 204, 0),
    Color32::from_rgb(52, 199, 89),
    Color32::from_rgb(0, 122, 255),
    Color32::from_rgb(175, 82, 222),
    Color32::from_rgb(255, 45, 135),
];

pub struct Editor {
    path: PathBuf,
    base: RgbaImage,
    undo: Vec<RgbaImage>,
    redo: Vec<RgbaImage>,
    proxy: RgbaImage,
    small: RgbaImage,
    tex: Option<TextureId>,
    need_refresh: bool,
    tool: Tool,
    pending_tool: Option<Tool>,
    adj: Adjust,
    dirty: bool,
    view: View,
    want_done: bool,
    want_cancel: bool,
    // Zuschneiden
    crop: Rect,
    crop_ratio: Option<f32>,
    crop_drag: Option<CropDrag>,
    // Zensieren
    censor_mode: CensorMode,
    censor_strength: f32,
    // Zeichnen / Formen
    color: Color32,
    thick: f32,
    shape: ShapeKind,
    stroke: Vec<Pos2>,
    drag0: Option<Pos2>,
    drag1: Option<Pos2>,
    // Text
    text: String,
    text_size: f32,
    text_pos: Option<Pos2>,
    text_shadow: bool,
    text_layer: Option<(RgbaImage, TextureId)>,
    text_dirty: bool,
    font: Option<FontArc>,
    filter_thumbs: Vec<(Filter, TextureId)>,
}

impl Editor {
    pub fn new(ctx: &Context, path: PathBuf, base: RgbaImage) -> Self {
        let (w, h) = (base.width() as f32, base.height() as f32);
        let proxy = edit::make_proxy(&base, 3000);
        let small = edit::make_proxy(&base, 1800);
        let mut ed = Editor {
            path,
            proxy,
            small,
            undo: vec![],
            redo: vec![],
            tex: None,
            need_refresh: false,
            tool: Tool::Adjust,
            pending_tool: None,
            adj: Adjust::default(),
            dirty: false,
            view: View::default(),
            want_done: false,
            want_cancel: false,
            crop: Rect::from_min_size(Pos2::ZERO, vec2(w, h)),
            crop_ratio: None,
            crop_drag: None,
            censor_mode: CensorMode::Pixelate,
            censor_strength: 0.5,
            color: SWATCHES[2],
            thick: 0.3,
            shape: ShapeKind::Arrow,
            stroke: vec![],
            drag0: None,
            drag1: None,
            text: String::new(),
            text_size: (h / 14.0).max(24.0),
            text_pos: None,
            text_shadow: true,
            text_layer: None,
            text_dirty: false,
            font: edit::load_font(),
            filter_thumbs: vec![],
            base,
        };
        ed.refresh(ctx);
        ed
    }

    pub fn dirty(&self) -> bool {
        self.dirty || !self.adj.is_default()
    }

    pub fn release(&mut self, ctx: &Context) {
        if let Some(t) = self.tex.take() {
            free_tex(ctx, t);
        }
        if let Some((_, t)) = self.text_layer.take() {
            free_tex(ctx, t);
        }
        for (_, t) in self.filter_thumbs.drain(..) {
            free_tex(ctx, t);
        }
    }

    pub fn quick(&mut self, ctx: &Context, q: Quick) {
        self.push_undo();
        self.base = match q {
            Quick::RotL => imageops::rotate270(&self.base),
            Quick::RotR => imageops::rotate90(&self.base),
        };
        self.changed(ctx);
    }

    // ───────────── Zustand ─────────────

    fn push_undo(&mut self) {
        self.undo.push(self.base.clone());
        self.redo.clear();
        let per = (self.base.width() as usize * self.base.height() as usize * 4).max(1);
        while self.undo.len() > 2 && self.undo.len() * per > 900 * 1024 * 1024 {
            self.undo.remove(1);
        }
    }

    fn changed(&mut self, ctx: &Context) {
        self.dirty = true;
        self.proxy = edit::make_proxy(&self.base, 3000);
        self.small = edit::make_proxy(&self.base, 1800);
        let (w, h) = (self.base.width() as f32, self.base.height() as f32);
        self.crop = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
        for (_, t) in self.filter_thumbs.drain(..) {
            free_tex(ctx, t);
        }
        self.refresh(ctx);
    }

    fn refresh(&mut self, ctx: &Context) {
        let live = matches!(self.tool, Tool::Adjust | Tool::Filter) && !self.adj.is_default();
        let ci = if live {
            let mut s = self.small.clone();
            edit::apply_adjust(&mut s, &self.adj);
            to_color(&s)
        } else {
            to_color(&self.proxy)
        };
        match self.tex {
            Some(id) => ctx.tex_manager().write().set(id, egui::epaint::ImageDelta::full(ImageData::Color(std::sync::Arc::new(ci)), crate::tex_opts())),
            None => self.tex = Some(alloc_tex(ctx, "edit", ci)),
        }
        self.need_refresh = false;
    }

    fn commit_adjust(&mut self, ctx: &Context) {
        if self.adj.is_default() {
            return;
        }
        self.push_undo();
        let adj = std::mem::take(&mut self.adj);
        edit::apply_adjust(&mut self.base, &adj);
        self.changed(ctx);
    }

    fn set_tool(&mut self, ctx: &Context, t: Tool) {
        if t == self.tool {
            return;
        }
        if matches!(self.tool, Tool::Adjust | Tool::Filter) && !matches!(t, Tool::Adjust | Tool::Filter) {
            self.commit_adjust(ctx);
        }
        self.tool = t;
        self.stroke.clear();
        self.drag0 = None;
        self.drag1 = None;
        if t == Tool::Crop {
            self.crop = Rect::from_min_size(Pos2::ZERO, vec2(self.base.width() as f32, self.base.height() as f32));
        }
        if t == Tool::Text {
            self.text_dirty = true;
        }
        self.refresh(ctx);
    }

    fn undo_step(&mut self, ctx: &Context) {
        if !self.adj.is_default() {
            self.adj = Adjust::default();
            self.refresh(ctx);
            return;
        }
        if let Some(prev) = self.undo.pop() {
            let cur = std::mem::replace(&mut self.base, prev);
            self.redo.push(cur);
            self.after_history(ctx);
        }
    }

    fn redo_step(&mut self, ctx: &Context) {
        if let Some(next) = self.redo.pop() {
            let cur = std::mem::replace(&mut self.base, next);
            self.undo.push(cur);
            self.after_history(ctx);
        }
    }

    fn after_history(&mut self, ctx: &Context) {
        let d = self.dirty;
        self.changed(ctx);
        self.dirty = d || !self.undo.is_empty();
    }

    fn revert_all(&mut self, ctx: &Context) {
        self.adj = Adjust::default();
        if !self.undo.is_empty() {
            let first = self.undo.remove(0);
            let cur = std::mem::replace(&mut self.base, first);
            self.redo.push(cur);
            self.undo.clear();
            self.changed(ctx);
            self.dirty = false;
        } else {
            self.refresh(ctx);
        }
    }

    fn do_censor(&mut self, ctx: &Context, a: Pos2, b: Pos2) {
        if let Some(r) = edit::clamp_rect(&self.base, a.x, a.y, b.x, b.y) {
            self.push_undo();
            edit::censor(&mut self.base, r, self.censor_mode, self.censor_strength);
            self.changed(ctx);
        }
    }

    fn line_px(&self) -> f32 {
        let longest = self.base.width().max(self.base.height()) as f32;
        (0.002 + self.thick * 0.028) * longest
    }

    fn col(&self) -> [u8; 4] {
        [self.color.r(), self.color.g(), self.color.b(), 255]
    }

    fn do_shape(&mut self, ctx: &Context, a: Pos2, b: Pos2) {
        if a.distance(b) < 3.0 {
            return;
        }
        self.push_undo();
        let (th, col, kind) = (self.line_px(), self.col(), self.shape);
        edit::draw_shape(&mut self.base, kind, (a.x, a.y), (b.x, b.y), th, col);
        self.changed(ctx);
    }

    fn do_stroke(&mut self, ctx: &Context) {
        if self.stroke.is_empty() {
            return;
        }
        self.push_undo();
        let pts: Vec<(f32, f32)> = self.stroke.iter().map(|p| (p.x, p.y)).collect();
        let (th, col) = (self.line_px(), self.col());
        edit::draw_polyline(&mut self.base, &pts, th, col);
        self.stroke.clear();
        self.changed(ctx);
    }

    fn do_text(&mut self, ctx: &Context) {
        if let (Some((layer, _)), Some(pos)) = (&self.text_layer, self.text_pos) {
            let layer = layer.clone();
            self.push_undo();
            edit::composite(&mut self.base, &layer, pos.x.round() as i32, pos.y.round() as i32);
            self.text.clear();
            self.text_pos = None;
            self.text_dirty = true;
            self.changed(ctx);
        }
    }

    fn do_crop(&mut self, ctx: &Context) {
        let r = self.crop;
        let (x, y) = (r.min.x.round().max(0.0) as u32, r.min.y.round().max(0.0) as u32);
        let w = (r.width().round() as u32).min(self.base.width().saturating_sub(x));
        let h = (r.height().round() as u32).min(self.base.height().saturating_sub(y));
        if w < 4 || h < 4 || (w == self.base.width() && h == self.base.height()) {
            return;
        }
        self.push_undo();
        self.base = imageops::crop_imm(&self.base, x, y, w, h).to_image();
        self.changed(ctx);
    }

    fn rotate(&mut self, ctx: &Context, op: u8) {
        self.push_undo();
        self.base = match op {
            0 => imageops::rotate270(&self.base),
            1 => imageops::rotate90(&self.base),
            2 => imageops::flip_horizontal(&self.base),
            _ => imageops::flip_vertical(&self.base),
        };
        self.changed(ctx);
    }

    fn rebuild_text_layer(&mut self, ctx: &Context) {
        if let Some((_, t)) = self.text_layer.take() {
            free_tex(ctx, t);
        }
        if self.text.trim().is_empty() {
            return;
        }
        if let Some(font) = &self.font {
            let c = [self.color.r(), self.color.g(), self.color.b(), 255];
            let layer = edit::render_text(font, &self.text, self.text_size, c, self.text_shadow);
            let t = alloc_tex(ctx, "textlayer", to_color(&layer));
            self.text_layer = Some((layer, t));
        }
    }

    fn save_to(&mut self, ctx: &Context, path: &PathBuf) -> Result<(), String> {
        self.commit_adjust(ctx);
        save_image(&self.base, path)
    }

    // ───────────── Titelleiste ─────────────

    pub fn tool_tabs(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.x = 2.0;
        let accent = ui.visuals().selection.bg_fill;
        let text_col = ui.visuals().text_color();
        let hover_bg = ui.visuals().widgets.hovered.weak_bg_fill;
        for (t, name) in TOOLS {
            let sel = self.tool == t;
            let col = if sel { Color32::WHITE } else { text_col };
            let galley = ui.painter().layout_no_wrap(name.to_string(), FontId::proportional(14.0), col);
            let (r, resp) = ui.allocate_exact_size(vec2(galley.size().x + 22.0, 28.0), Sense::click());
            if sel {
                ui.painter().rect_filled(r, CornerRadius::same(7), accent);
            } else if resp.hovered() {
                ui.painter().rect_filled(r, CornerRadius::same(7), hover_bg);
            }
            ui.painter().galley(pos2(r.center().x - galley.size().x * 0.5, r.center().y - galley.size().y * 0.5), galley, col);
            if resp.clicked() {
                self.pending_tool = Some(t);
            }
        }
    }

    pub fn title_buttons(&mut self, ui: &mut Ui) {
        let accent = ui.visuals().selection.bg_fill;
        if ui.add(egui::Button::new(RichText::new("Fertig").color(Color32::WHITE)).fill(accent)).clicked() {
            self.want_done = true;
        }
        if ui.button("Abbrechen").clicked() {
            self.want_cancel = true;
        }
    }

    // ───────────── Haupt-UI ─────────────

    pub fn ui(&mut self, ctx: &Context, p: &Pal, _fullscreen: bool, overwrite_ok: &mut bool) -> Action {
        let mut action = Action::None;
        if let Some(t) = self.pending_tool.take() {
            self.set_tool(ctx, t);
        }
        let typing = ctx.wants_keyboard_input();

        // Kürzel
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)) {
            self.redo_step(ctx);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
            self.undo_step(ctx);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Y)) {
            self.redo_step(ctx);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S)) {
            self.want_done = true;
        }
        if !typing {
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.want_cancel = true;
            }
            if ctx.input(|i| i.key_pressed(Key::Enter)) {
                match self.tool {
                    Tool::Crop => self.do_crop(ctx),
                    Tool::Adjust | Tool::Filter => self.commit_adjust(ctx),
                    Tool::Text => self.do_text(ctx),
                    _ => {}
                }
            }
        }

        // Fertig / Abbrechen
        if self.want_cancel {
            self.want_cancel = false;
            let ok = !self.dirty()
                || rfd::MessageDialog::new()
                    .set_title("Änderungen verwerfen?")
                    .set_description("Du hast ungespeicherte Änderungen. Wirklich verwerfen?")
                    .set_buttons(rfd::MessageButtons::YesNo)
                    .show()
                    == rfd::MessageDialogResult::Yes;
            if ok {
                return Action::Close { saved_path: None };
            }
        }
        if self.want_done {
            self.want_done = false;
            if !self.dirty() {
                return Action::Close { saved_path: None };
            }
            let mut go = *overwrite_ok;
            if !go {
                let r = rfd::MessageDialog::new()
                    .set_title("Foto speichern")
                    .set_description("Soll das Original mit den Änderungen überschrieben werden?\n\nJa = Original überschreiben\nNein = als neue Datei speichern")
                    .set_buttons(rfd::MessageButtons::YesNoCancel)
                    .show();
                match r {
                    rfd::MessageDialogResult::Yes => {
                        go = true;
                        *overwrite_ok = true;
                    }
                    rfd::MessageDialogResult::No => {
                        if let Some(a) = self.save_as_dialog(ctx) {
                            return a;
                        }
                    }
                    _ => {}
                }
            }
            if go {
                let path = self.path.clone();
                match self.save_to(ctx, &path) {
                    Ok(_) => return Action::Close { saved_path: Some(path) },
                    Err(e) => action = Action::Toast(format!("Speichern fehlgeschlagen: {e}")),
                }
            }
        }

        if self.need_refresh {
            self.refresh(ctx);
        }

        // ── untere Leiste
        TopBottomPanel::bottom("edit_bottom")
            .exact_height(42.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.bar))
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                ui.painter().line_segment([rect.left_top(), rect.right_top()], Stroke::new(1.0, p.line));
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(12.0, 0.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
                    if ui.add_enabled(!self.undo.is_empty() || !self.adj.is_default(), egui::Button::new("Rückgängig")).on_hover_text("Strg+Z").clicked() {
                        self.undo_step(ctx);
                    }
                    if ui.add_enabled(!self.redo.is_empty(), egui::Button::new("Wiederholen")).on_hover_text("Strg+Y").clicked() {
                        self.redo_step(ctx);
                    }
                    if ui.add_enabled(self.dirty(), egui::Button::new("Auf Original zurücksetzen")).clicked() {
                        self.revert_all(ctx);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Speichern unter …").clicked() {
                            if let Some(a) = self.save_as_dialog(ctx) {
                                action = a;
                            }
                        }
                        if ui.button("1:1").clicked() {
                            let ppp = ctx.pixels_per_point();
                            let avail = ctx.content_rect();
                            self.view.zoom_to(avail, vec2(self.base.width() as f32, self.base.height() as f32), ppp, 1.0 / ppp, avail.center());
                        }
                        if ui.button("Einpassen").clicked() {
                            self.view = View::default();
                        }
                        ui.label(RichText::new(format!("{} × {}", self.base.width(), self.base.height())).color(p.sub));
                    });
                });
            });

        // ── rechte Werkzeug-Leiste
        egui::SidePanel::right("tool_panel")
            .exact_width(272.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.panel).inner_margin(Margin::same(14)))
            .show(ctx, |ui| {
                let r = ui.max_rect();
                ui.painter().line_segment([r.left_top() - vec2(14.0, 14.0), r.left_bottom() + vec2(-14.0, 14.0)], Stroke::new(1.0, p.line));
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    self.tool_panel(ui, ctx, p);
                });
            });

        // ── Zeichenfläche
        egui::CentralPanel::default().frame(Frame::new().fill(p.bg)).show(ctx, |ui| {
            self.canvas(ui, ctx, p);
        });
        action
    }

    fn save_as_dialog(&mut self, ctx: &Context) -> Option<Action> {
        let stem = self.path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Foto".into());
        let ext = self.path.extension().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "jpg".into());
        let dir = self.path.parent().map(|p| p.to_path_buf());
        let mut dlg = rfd::FileDialog::new()
            .set_file_name(format!("{stem} (bearbeitet).{ext}"))
            .add_filter("JPEG", &["jpg", "jpeg"])
            .add_filter("PNG", &["png"])
            .add_filter("WebP", &["webp"])
            .add_filter("BMP", &["bmp"])
            .add_filter("TIFF", &["tif", "tiff"]);
        if let Some(d) = dir {
            dlg = dlg.set_directory(d);
        }
        let mut path = dlg.save_file()?;
        if path.extension().is_none() {
            path.set_extension(&ext);
        }
        match self.save_to(ctx, &path) {
            Ok(_) => Some(Action::Close { saved_path: Some(path) }),
            Err(e) => Some(Action::Toast(format!("Speichern fehlgeschlagen: {e}"))),
        }
    }

    // ───────────── Werkzeug-Optionen ─────────────

    fn slider(ui: &mut Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, scale: f32) -> bool {
        ui.horizontal(|ui| {
            ui.label(label);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{:+.0}", *v * scale)).weak());
            });
        });
        ui.spacing_mut().slider_width = ui.available_width() - 6.0;
        let r = ui.add(egui::Slider::new(v, range).show_value(false));
        let mut ch = r.changed();
        if r.double_clicked() {
            *v = 0.0;
            ch = true;
        }
        ch
    }

    fn swatches(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for c in SWATCHES {
                let (r, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                ui.painter().circle_filled(r.center(), 10.5, c);
                ui.painter().circle_stroke(r.center(), 10.5, Stroke::new(1.0, Color32::from_gray(128)));
                if self.color == c {
                    ui.painter().circle_stroke(r.center(), 13.0, Stroke::new(2.0, ui.visuals().selection.bg_fill));
                }
                if resp.clicked() {
                    self.color = c;
                    changed = true;
                }
            }
            let mut c = self.color;
            if egui::color_picker::color_edit_button_srgba(ui, &mut c, egui::color_picker::Alpha::Opaque).changed() {
                self.color = c;
                changed = true;
            }
        });
        changed
    }

    fn tool_panel(&mut self, ui: &mut Ui, ctx: &Context, p: &Pal) {
        let title = TOOLS.iter().find(|(t, _)| *t == self.tool).map(|(_, n)| *n).unwrap_or("");
        ui.label(RichText::new(title).size(17.0).strong());
        ui.add_space(6.0);
        match self.tool {
            Tool::Adjust => {
                let mut ch = false;
                let a = &mut self.adj;
                ch |= Self::slider(ui, "Belichtung", &mut a.exposure, -2.0..=2.0, 50.0);
                ch |= Self::slider(ui, "Kontrast", &mut a.contrast, -1.0..=1.0, 100.0);
                ch |= Self::slider(ui, "Lichter", &mut a.highlights, -1.0..=1.0, 100.0);
                ch |= Self::slider(ui, "Schatten", &mut a.shadows, -1.0..=1.0, 100.0);
                ch |= Self::slider(ui, "Sättigung", &mut a.saturation, -1.0..=1.0, 100.0);
                ch |= Self::slider(ui, "Wärme", &mut a.warmth, -1.0..=1.0, 100.0);
                ch |= Self::slider(ui, "Tönung", &mut a.tint, -1.0..=1.0, 100.0);
                ch |= Self::slider(ui, "Schärfe", &mut a.sharpness, 0.0..=1.0, 100.0);
                if ch {
                    self.need_refresh = true;
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.adj.is_default(), egui::Button::new("Zurücksetzen")).clicked() {
                        self.adj = Adjust::default();
                        self.need_refresh = true;
                    }
                    if ui.add_enabled(!self.adj.is_default(), egui::Button::new(RichText::new("Anwenden").color(Color32::WHITE)).fill(p.accent)).clicked() {
                        self.commit_adjust(ctx);
                    }
                });
                ui.add_space(6.0);
                ui.label(RichText::new("Doppelklick auf einen Regler setzt ihn zurück.").small().color(p.sub));
            }
            Tool::Filter => {
                if self.filter_thumbs.is_empty() {
                    let th = edit::make_proxy(&self.base, 150);
                    for f in Filter::ALL {
                        let mut t = th.clone();
                        edit::apply_adjust(&mut t, &Adjust { filter: f, ..Default::default() });
                        self.filter_thumbs.push((f, alloc_tex(ctx, "filter", to_color(&t))));
                    }
                }
                let (tw, th) = (self.base.width() as f32, self.base.height() as f32);
                let cell = vec2(114.0, 92.0);
                let mut chosen = None;
                ui.horizontal_wrapped(|ui| {
                    for (f, tex) in &self.filter_thumbs {
                        let (r, resp) = ui.allocate_exact_size(vec2(cell.x, cell.y + 20.0), Sense::click());
                        let ir = Rect::from_min_size(r.min, cell);
                        let s = (ir.width() / tw).min(ir.height() / th);
                        let img = Rect::from_center_size(ir.center(), vec2(tw * s, th * s));
                        ui.painter().rect_filled(ir, CornerRadius::same(7), Color32::from_black_alpha(40));
                        ui.painter().image(*tex, img, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                        if self.adj.filter == *f {
                            ui.painter().rect_stroke(ir.expand(1.5), CornerRadius::same(8), Stroke::new(2.5, p.accent), StrokeKind::Outside);
                        }
                        ui.painter().text(pos2(r.center().x, r.bottom() - 8.0), Align2::CENTER_CENTER, f.name(), FontId::proportional(13.0), p.text);
                        if resp.clicked() {
                            chosen = Some(*f);
                        }
                    }
                });
                if let Some(f) = chosen {
                    self.adj.filter = f;
                    self.need_refresh = true;
                }
                ui.add_space(8.0);
                if ui.add_enabled(!self.adj.is_default(), egui::Button::new(RichText::new("Anwenden").color(Color32::WHITE)).fill(p.accent)).clicked() {
                    self.commit_adjust(ctx);
                }
            }
            Tool::Crop => {
                ui.label("Seitenverhältnis");
                let (w, h) = (self.base.width() as f32, self.base.height() as f32);
                let presets: [(&str, Option<f32>); 7] = [
                    ("Frei", None),
                    ("Original", Some(w / h)),
                    ("Quadrat", Some(1.0)),
                    ("4:3", Some(4.0 / 3.0)),
                    ("3:2", Some(3.0 / 2.0)),
                    ("16:9", Some(16.0 / 9.0)),
                    ("9:16", Some(9.0 / 16.0)),
                ];
                ui.horizontal_wrapped(|ui| {
                    for (name, ratio) in presets {
                        let sel = match (self.crop_ratio, ratio) {
                            (None, None) => true,
                            (Some(a), Some(b)) => (a - b).abs() < 1e-3,
                            _ => false,
                        };
                        if ui.add(egui::Button::new(name).selected(sel)).clicked() {
                            self.crop_ratio = ratio;
                            if let Some(r) = ratio {
                                // aktuellen Ausschnitt auf das Verhältnis bringen
                                let c = self.crop.center();
                                let (mut cw, mut ch) = (self.crop.width(), self.crop.height());
                                if cw / ch > r {
                                    cw = ch * r;
                                } else {
                                    ch = cw / r;
                                }
                                self.crop = Rect::from_center_size(c, vec2(cw, ch));
                            }
                        }
                    }
                });
                if ui.button("Hoch-/Querformat tauschen").clicked() {
                    if let Some(r) = self.crop_ratio {
                        self.crop_ratio = Some(1.0 / r);
                    }
                    let c = self.crop.center();
                    let (cw, ch) = (self.crop.height().min(w), self.crop.width().min(h));
                    self.crop = Rect::from_center_size(c, vec2(cw, ch));
                    let (mx, my) = (self.crop.min.x.max(0.0), self.crop.min.y.max(0.0));
                    self.crop = Rect::from_min_size(pos2(mx.min(w - cw), my.min(h - ch)), vec2(cw, ch));
                }
                ui.add_space(8.0);
                ui.label(RichText::new(format!("Ausschnitt: {} × {} px", self.crop.width().round(), self.crop.height().round())).color(p.sub));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Zurücksetzen").clicked() {
                        self.crop = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
                    }
                    if ui.add(egui::Button::new(RichText::new("Zuschneiden").color(Color32::WHITE)).fill(p.accent)).clicked() {
                        self.do_crop(ctx);
                    }
                });
                ui.add_space(6.0);
                ui.label(RichText::new("Ziehe die Ecken und Kanten des Rahmens, um den Ausschnitt zu ändern.").small().color(p.sub));
            }
            Tool::Rotate => {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("90° links").clicked() {
                        self.rotate(ctx, 0);
                    }
                    if ui.button("90° rechts").clicked() {
                        self.rotate(ctx, 1);
                    }
                    if ui.button("Horizontal spiegeln").clicked() {
                        self.rotate(ctx, 2);
                    }
                    if ui.button("Vertikal spiegeln").clicked() {
                        self.rotate(ctx, 3);
                    }
                });
            }
            Tool::Censor => {
                ui.label("Methode");
                ui.horizontal_wrapped(|ui| {
                    for (m, n) in [(CensorMode::Pixelate, "Verpixeln"), (CensorMode::Blur, "Weichzeichnen"), (CensorMode::Black, "Schwarzer Balken")] {
                        if ui.add(egui::Button::new(n).selected(self.censor_mode == m)).clicked() {
                            self.censor_mode = m;
                        }
                    }
                });
                if self.censor_mode != CensorMode::Black {
                    ui.add_space(6.0);
                    ui.label("Stärke");
                    ui.spacing_mut().slider_width = ui.available_width() - 6.0;
                    ui.add(egui::Slider::new(&mut self.censor_strength, 0.0..=1.0).show_value(false));
                }
                ui.add_space(8.0);
                ui.label(RichText::new("Ziehe im Bild einen Rahmen über die Stelle, die unkenntlich gemacht werden soll.").small().color(p.sub));
            }
            Tool::Draw => {
                ui.label("Farbe");
                self.swatches(ui);
                ui.add_space(6.0);
                ui.label("Strichstärke");
                ui.spacing_mut().slider_width = ui.available_width() - 6.0;
                ui.add(egui::Slider::new(&mut self.thick, 0.0..=1.0).show_value(false));
                ui.add_space(6.0);
                ui.label(RichText::new("Mit gedrückter Maustaste im Bild zeichnen.").small().color(p.sub));
            }
            Tool::Shapes => {
                ui.label("Form");
                ui.horizontal_wrapped(|ui| {
                    for (k, n) in [(ShapeKind::Arrow, "Pfeil"), (ShapeKind::Line, "Linie"), (ShapeKind::Rect, "Rechteck"), (ShapeKind::Oval, "Oval")] {
                        if ui.add(egui::Button::new(n).selected(self.shape == k)).clicked() {
                            self.shape = k;
                        }
                    }
                });
                ui.add_space(6.0);
                ui.label("Farbe");
                self.swatches(ui);
                ui.add_space(6.0);
                ui.label("Strichstärke");
                ui.spacing_mut().slider_width = ui.available_width() - 6.0;
                ui.add(egui::Slider::new(&mut self.thick, 0.0..=1.0).show_value(false));
                ui.add_space(6.0);
                ui.label(RichText::new("Im Bild ziehen, um die Form aufzuspannen.").small().color(p.sub));
            }
            Tool::Text => {
                ui.label("Text");
                let r = ui.add(egui::TextEdit::multiline(&mut self.text).desired_rows(3).desired_width(f32::INFINITY).hint_text("Text eingeben …"));
                if r.changed() {
                    self.text_dirty = true;
                }
                ui.add_space(6.0);
                ui.label("Größe");
                ui.spacing_mut().slider_width = ui.available_width() - 6.0;
                let maxs = (self.base.height() as f32 / 3.0).max(40.0);
                if ui.add(egui::Slider::new(&mut self.text_size, 10.0..=maxs).logarithmic(true).show_value(false)).changed() {
                    self.text_dirty = true;
                }
                ui.add_space(6.0);
                ui.label("Farbe");
                if self.swatches(ui) {
                    self.text_dirty = true;
                }
                if ui.checkbox(&mut self.text_shadow, "Schatten").changed() {
                    self.text_dirty = true;
                }
                ui.add_space(8.0);
                if self.text_pos.is_none() && self.text_layer.is_some() {
                    self.text_pos = Some(pos2(self.base.width() as f32 * 0.1, self.base.height() as f32 * 0.1));
                }
                if ui.add_enabled(self.text_layer.is_some(), egui::Button::new(RichText::new("Text einfügen").color(Color32::WHITE)).fill(p.accent)).clicked() {
                    self.do_text(ctx);
                }
                ui.add_space(6.0);
                ui.label(RichText::new("Klicke oder ziehe im Bild, um den Text zu platzieren.").small().color(p.sub));
            }
        }
    }

    // ───────────── Zeichenfläche ─────────────

    fn canvas(&mut self, ui: &mut Ui, ctx: &Context, p: &Pal) {
        let avail = ui.max_rect();
        let resp = ui.allocate_rect(avail, Sense::click_and_drag());
        let size = vec2(self.base.width() as f32, self.base.height() as f32);
        let pan_primary = matches!(self.tool, Tool::Adjust | Tool::Filter | Tool::Rotate);
        zoom_pan(ctx, &resp, &mut self.view, avail, size, pan_primary);
        let ppp = ctx.pixels_per_point();
        let rect = self.view.rect(avail, size, ppp);
        let s = rect.width() / size.x;
        let painter = ui.painter_at(avail);
        painter.rect_filled(rect.expand(1.0), CornerRadius::same(2), Color32::from_black_alpha(if p.dark { 90 } else { 40 }));
        if let Some(t) = self.tex {
            painter.image(t, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        let to_screen = |q: Pos2| rect.min + q.to_vec2() * s;
        let to_img = |q: Pos2| pos2((q.x - rect.min.x) / s, (q.y - rect.min.y) / s);
        let primary_drag = resp.dragged_by(PointerButton::Primary);
        let hover = resp.hover_pos();

        match self.tool {
            Tool::Crop => {
                // Ausschnitt-Overlay
                let cr = Rect::from_min_max(to_screen(self.crop.min), to_screen(self.crop.max));
                let dim = Color32::from_black_alpha(150);
                painter.rect_filled(Rect::from_min_max(rect.min, pos2(rect.max.x, cr.min.y)), 0.0, dim);
                painter.rect_filled(Rect::from_min_max(pos2(rect.min.x, cr.max.y), rect.max), 0.0, dim);
                painter.rect_filled(Rect::from_min_max(pos2(rect.min.x, cr.min.y), pos2(cr.min.x, cr.max.y)), 0.0, dim);
                painter.rect_filled(Rect::from_min_max(pos2(cr.max.x, cr.min.y), pos2(rect.max.x, cr.max.y)), 0.0, dim);
                painter.rect_stroke(cr, 0.0, Stroke::new(1.5, Color32::WHITE), StrokeKind::Outside);
                let thin = Stroke::new(1.0, Color32::from_white_alpha(110));
                for k in 1..3 {
                    let f = k as f32 / 3.0;
                    painter.line_segment([pos2(cr.min.x + cr.width() * f, cr.min.y), pos2(cr.min.x + cr.width() * f, cr.max.y)], thin);
                    painter.line_segment([pos2(cr.min.x, cr.min.y + cr.height() * f), pos2(cr.max.x, cr.min.y + cr.height() * f)], thin);
                }
                for x in [cr.min.x, cr.center().x, cr.max.x] {
                    for y in [cr.min.y, cr.center().y, cr.max.y] {
                        if x == cr.center().x && y == cr.center().y {
                            continue;
                        }
                        painter.rect_filled(Rect::from_center_size(pos2(x, y), vec2(9.0, 9.0)), CornerRadius::same(2), Color32::WHITE);
                    }
                }
                // Hit-Test
                let tol = 12.0;
                let hit = |q: Pos2| -> Option<CropDrag> {
                    let near = |a: f32, b: f32| (a - b).abs() < tol;
                    let in_y = q.y > cr.min.y - tol && q.y < cr.max.y + tol;
                    let in_x = q.x > cr.min.x - tol && q.x < cr.max.x + tol;
                    let (l, r, t, b) = (near(q.x, cr.min.x) && in_y, near(q.x, cr.max.x) && in_y, near(q.y, cr.min.y) && in_x, near(q.y, cr.max.y) && in_x);
                    if l || r || t || b {
                        Some(CropDrag::Resize(l, r, t, b))
                    } else if cr.contains(q) {
                        Some(CropDrag::Move)
                    } else {
                        None
                    }
                };
                if let Some(h) = hover {
                    ctx.set_cursor_icon(match hit(h) {
                        Some(CropDrag::Move) => CursorIcon::Move,
                        Some(CropDrag::Resize(l, r, t, b)) => match (l || r, t || b) {
                            (true, true) => if (l && t) || (r && b) { CursorIcon::ResizeNwSe } else { CursorIcon::ResizeNeSw },
                            (true, false) => CursorIcon::ResizeHorizontal,
                            _ => CursorIcon::ResizeVertical,
                        },
                        None => CursorIcon::Default,
                    });
                }
                if resp.drag_started_by(PointerButton::Primary) {
                    let origin = ctx.input(|i| i.pointer.press_origin()).or(hover);
                    self.crop_drag = origin.and_then(hit);
                }
                if primary_drag {
                    if let Some(mode) = self.crop_drag {
                        let d = resp.drag_delta() / s;
                        let (w, h) = (size.x, size.y);
                        let old = self.crop;
                        let mut r = old;
                        match mode {
                            CropDrag::Move => {
                                let mut n = old.translate(d);
                                if n.min.x < 0.0 { n = n.translate(vec2(-n.min.x, 0.0)); }
                                if n.min.y < 0.0 { n = n.translate(vec2(0.0, -n.min.y)); }
                                if n.max.x > w { n = n.translate(vec2(w - n.max.x, 0.0)); }
                                if n.max.y > h { n = n.translate(vec2(0.0, h - n.max.y)); }
                                r = n;
                            }
                            CropDrag::Resize(l, rr, t, b) => {
                                if l { r.min.x = (r.min.x + d.x).clamp(0.0, r.max.x - 16.0); }
                                if rr { r.max.x = (r.max.x + d.x).clamp(r.min.x + 16.0, w); }
                                if t { r.min.y = (r.min.y + d.y).clamp(0.0, r.max.y - 16.0); }
                                if b { r.max.y = (r.max.y + d.y).clamp(r.min.y + 16.0, h); }
                                if let Some(ar) = self.crop_ratio {
                                    if l || rr {
                                        let nh = r.width() / ar;
                                        if t { r.min.y = r.max.y - nh; } else { r.max.y = r.min.y + nh; }
                                    } else {
                                        let nw = r.height() * ar;
                                        r.max.x = r.min.x + nw;
                                    }
                                    if r.min.x < 0.0 || r.min.y < 0.0 || r.max.x > w || r.max.y > h {
                                        r = old;
                                    }
                                }
                            }
                        }
                        self.crop = r;
                    }
                }
            }
            Tool::Censor | Tool::Shapes | Tool::Draw => {
                if resp.hovered() {
                    ctx.set_cursor_icon(CursorIcon::Crosshair);
                }
                if resp.drag_started_by(PointerButton::Primary) {
                    let origin = ctx.input(|i| i.pointer.press_origin()).or(hover).map(to_img);
                    self.drag0 = origin;
                    self.drag1 = origin;
                    self.stroke.clear();
                    if self.tool == Tool::Draw {
                        if let Some(o) = origin {
                            self.stroke.push(o);
                        }
                    }
                }
                if primary_drag {
                    if let Some(pp) = resp.interact_pointer_pos() {
                        let q = to_img(pp);
                        self.drag1 = Some(q);
                        if self.tool == Tool::Draw && self.stroke.last().map(|l| l.distance(q) * s > 1.0).unwrap_or(true) {
                            self.stroke.push(q);
                        }
                    }
                }
                // Vorschau
                let th = self.line_px() * s;
                let stroke = Stroke::new(th.max(1.0), self.color);
                if let (Some(a), Some(b)) = (self.drag0, self.drag1) {
                    let (sa, sb) = (to_screen(a), to_screen(b));
                    match self.tool {
                        Tool::Censor => {
                            let r = Rect::from_two_pos(sa, sb).intersect(rect);
                            painter.rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(0, 122, 255, 60));
                            painter.rect_stroke(r, 0.0, Stroke::new(1.5, Color32::WHITE), StrokeKind::Inside);
                        }
                        Tool::Shapes => match self.shape {
                            ShapeKind::Line => {
                                painter.line_segment([sa, sb], stroke);
                            }
                            ShapeKind::Arrow => {
                                painter.line_segment([sa, sb], stroke);
                                let ang = (sb.y - sa.y).atan2(sb.x - sa.x);
                                let len = (th * 5.0).max(18.0 * s.max(0.3));
                                for k in [-1.0f32, 1.0] {
                                    let t = ang + std::f32::consts::PI + k * 0.5;
                                    painter.line_segment([sb, sb + vec2(len * t.cos(), len * t.sin())], stroke);
                                }
                            }
                            ShapeKind::Rect => {
                                painter.rect_stroke(Rect::from_two_pos(sa, sb), 0.0, stroke, StrokeKind::Middle);
                            }
                            ShapeKind::Oval => {
                                let r = Rect::from_two_pos(sa, sb);
                                painter.add(Shape::ellipse_stroke(r.center(), r.size() * 0.5, stroke));
                            }
                        },
                        _ => {}
                    }
                }
                if self.tool == Tool::Draw && !self.stroke.is_empty() {
                    let pts: Vec<Pos2> = self.stroke.iter().map(|q| to_screen(*q)).collect();
                    if pts.len() == 1 {
                        painter.circle_filled(pts[0], th * 0.5, self.color);
                    } else {
                        painter.add(Shape::line(pts, stroke));
                    }
                }
                if resp.drag_stopped_by(PointerButton::Primary) {
                    if let (Some(a), Some(b)) = (self.drag0.take(), self.drag1.take()) {
                        match self.tool {
                            Tool::Censor => self.do_censor(ctx, a, b),
                            Tool::Shapes => self.do_shape(ctx, a, b),
                            Tool::Draw => self.do_stroke(ctx),
                            _ => {}
                        }
                    }
                    self.stroke.clear();
                } else if resp.clicked_by(PointerButton::Primary) && self.tool == Tool::Draw {
                    if let Some(h) = hover {
                        self.stroke = vec![to_img(h)];
                        self.do_stroke(ctx);
                    }
                }
            }
            Tool::Text => {
                if resp.hovered() {
                    ctx.set_cursor_icon(CursorIcon::Text);
                }
                if self.text_dirty {
                    self.text_dirty = false;
                    self.rebuild_text_layer(ctx);
                    if self.text_layer.is_some() && self.text_pos.is_none() {
                        self.text_pos = Some(pos2(size.x * 0.1, size.y * 0.1));
                    }
                }
                if resp.clicked_by(PointerButton::Primary) || primary_drag {
                    if let Some(pp) = resp.interact_pointer_pos() {
                        let q = to_img(pp);
                        let lsz = self.text_layer.as_ref().map(|(l, _)| vec2(l.width() as f32, l.height() as f32)).unwrap_or(Vec2::ZERO);
                        self.text_pos = Some(pos2(q.x - lsz.x * 0.5, q.y - lsz.y * 0.5));
                    }
                }
                if let (Some((layer, tex)), Some(pos)) = (&self.text_layer, self.text_pos) {
                    let r = Rect::from_min_size(to_screen(pos), vec2(layer.width() as f32, layer.height() as f32) * s);
                    painter.image(*tex, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    painter.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::from_white_alpha(140)), StrokeKind::Outside);
                }
            }
            Tool::Adjust | Tool::Filter | Tool::Rotate => {}
        }
        if self.tool != Tool::Crop && resp.double_clicked() {
            self.view = View::default();
        }
    }
}
