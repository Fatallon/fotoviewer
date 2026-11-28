// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Reine Bildoperationen für den Bearbeitungsmodus (ohne GUI-Abhängigkeit).

use ab_glyph::{point, Font, FontArc, PxScale, ScaleFont};
use image::{imageops, Rgba, RgbaImage};
use rayon::prelude::*;

// ───────────────────────── Anpassungen & Filter ─────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    None,
    Mono,
    Noir,
    Sepia,
    Vivid,
    Fade,
    Chrome,
    Invert,
}

impl Filter {
    pub const ALL: [Filter; 8] = [
        Filter::None,
        Filter::Vivid,
        Filter::Chrome,
        Filter::Fade,
        Filter::Mono,
        Filter::Noir,
        Filter::Sepia,
        Filter::Invert,
    ];
    pub fn name(&self) -> &'static str {
        match self {
            Filter::None => "Original",
            Filter::Mono => "Mono",
            Filter::Noir => "Noir",
            Filter::Sepia => "Sepia",
            Filter::Vivid => "Lebendig",
            Filter::Fade => "Verblasst",
            Filter::Chrome => "Chrom",
            Filter::Invert => "Negativ",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Adjust {
    pub exposure: f32,   // -2 .. 2 (EV)
    pub contrast: f32,   // -1 .. 1
    pub highlights: f32, // -1 .. 1
    pub shadows: f32,    // -1 .. 1
    pub saturation: f32, // -1 .. 1
    pub warmth: f32,     // -1 .. 1
    pub tint: f32,       // -1 .. 1
    pub sharpness: f32,  // 0 .. 1
    pub filter: Filter,
}

impl Default for Adjust {
    fn default() -> Self {
        Adjust {
            exposure: 0.0,
            contrast: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            saturation: 0.0,
            warmth: 0.0,
            tint: 0.0,
            sharpness: 0.0,
            filter: Filter::None,
        }
    }
}

impl Adjust {
    pub fn is_default(&self) -> bool {
        *self == Adjust::default()
    }
}

#[inline]
fn lum(r: f32, g: f32, b: f32) -> f32 {
    0.299 * r + 0.587 * g + 0.114 * b
}

pub fn apply_adjust(img: &mut RgbaImage, a: &Adjust) {
    if a.is_default() {
        return;
    }
    let (w, _h) = img.dimensions();
    let ev = 2f32.powf(a.exposure);
    let a2 = a.clone();
    let buf: &mut [u8] = &mut *img;
    buf.par_chunks_mut(4 * w as usize).for_each(|row| {
        for px in row.chunks_exact_mut(4) {
            let mut r = px[0] as f32 / 255.0;
            let mut g = px[1] as f32 / 255.0;
            let mut b = px[2] as f32 / 255.0;
            r *= ev;
            g *= ev;
            b *= ev;
            // Schatten / Lichter
            let l = lum(r, g, b).clamp(0.0, 1.0);
            let lift = a2.shadows * (1.0 - l).powi(2) * 0.5 + a2.highlights * l.powi(2) * 0.5;
            r += lift;
            g += lift;
            b += lift;
            // Kontrast
            let k = 1.0 + a2.contrast;
            r = (r - 0.5) * k + 0.5;
            g = (g - 0.5) * k + 0.5;
            b = (b - 0.5) * k + 0.5;
            // Sättigung
            let l = lum(r, g, b);
            let s = 1.0 + a2.saturation;
            r = l + (r - l) * s;
            g = l + (g - l) * s;
            b = l + (b - l) * s;
            // Wärme / Tönung
            r += a2.warmth * 0.09 + a2.tint * 0.035;
            b += -a2.warmth * 0.09 + a2.tint * 0.035;
            g += -a2.tint * 0.07;
            // Filter
            match a2.filter {
                Filter::None => {}
                Filter::Mono => {
                    let l = lum(r, g, b);
                    r = l;
                    g = l;
                    b = l;
                }
                Filter::Noir => {
                    let l = lum(r, g, b);
                    let l = ((l - 0.5) * 1.35 + 0.48).clamp(0.0, 1.0);
                    r = l;
                    g = l;
                    b = l;
                }
                Filter::Sepia => {
                    let (r0, g0, b0) = (r, g, b);
                    r = 0.393 * r0 + 0.769 * g0 + 0.189 * b0;
                    g = 0.349 * r0 + 0.686 * g0 + 0.168 * b0;
                    b = 0.272 * r0 + 0.534 * g0 + 0.131 * b0;
                }
                Filter::Vivid => {
                    let l = lum(r, g, b);
                    r = (l + (r - l) * 1.35 - 0.5) * 1.08 + 0.5;
                    g = (l + (g - l) * 1.35 - 0.5) * 1.08 + 0.5;
                    b = (l + (b - l) * 1.35 - 0.5) * 1.08 + 0.5;
                }
                Filter::Fade => {
                    let l = lum(r, g, b);
                    r = (l + (r - l) * 0.8) * 0.86 + 0.11;
                    g = (l + (g - l) * 0.8) * 0.86 + 0.11;
                    b = (l + (b - l) * 0.8) * 0.88 + 0.13;
                }
                Filter::Chrome => {
                    let l = lum(r, g, b);
                    r = (l + (r - l) * 1.2 - 0.5) * 1.2 + 0.5 - 0.02;
                    g = (l + (g - l) * 1.2 - 0.5) * 1.2 + 0.5;
                    b = (l + (b - l) * 1.2 - 0.5) * 1.2 + 0.5 + 0.03;
                }
                Filter::Invert => {
                    r = 1.0 - r;
                    g = 1.0 - g;
                    b = 1.0 - b;
                }
            }
            px[0] = (r.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            px[1] = (g.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            px[2] = (b.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    });
    if a.sharpness > 0.0 {
        let (w, h) = img.dimensions();
        let radius = ((w.max(h) as f32 / 900.0).round() as usize).max(1);
        let blurred = box_blur(img, radius, 2);
        let amount = a.sharpness * 1.6;
        let src: &[u8] = blurred.as_raw();
        let buf: &mut [u8] = &mut *img;
        buf.par_chunks_mut(4 * w as usize)
            .zip(src.par_chunks(4 * w as usize))
            .for_each(|(row, brow)| {
                for (px, bp) in row.chunks_exact_mut(4).zip(brow.chunks_exact(4)) {
                    for c in 0..3 {
                        let v = px[c] as f32;
                        let d = v - bp[c] as f32;
                        px[c] = (v + d * amount).clamp(0.0, 255.0) as u8;
                    }
                }
            });
    }
}

// ───────────────────────── Weichzeichner ─────────────────────────

fn blur_pass_h(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let n = (2 * r + 1) as i32;
    dst.par_chunks_mut(w * 4)
        .zip(src.par_chunks(w * 4))
        .take(h)
        .for_each(|(drow, srow)| {
            for c in 0..4 {
                let mut sum: i32 = 0;
                for i in -(r as i32)..=(r as i32) {
                    let x = i.clamp(0, w as i32 - 1) as usize;
                    sum += srow[x * 4 + c] as i32;
                }
                for x in 0..w {
                    drow[x * 4 + c] = (sum / n) as u8;
                    let add = (x + r + 1).min(w - 1);
                    let sub = (x as i32 - r as i32).max(0) as usize;
                    sum += srow[add * 4 + c] as i32 - srow[sub * 4 + c] as i32;
                }
            }
        });
}

fn blur_pass_v(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let n = (2 * r + 1) as i32;
    let stride = w * 4;
    let mut sums = vec![0i32; stride];
    for i in -(r as i32)..=(r as i32) {
        let y = i.clamp(0, h as i32 - 1) as usize;
        let row = &src[y * stride..(y + 1) * stride];
        for (s, v) in sums.iter_mut().zip(row) {
            *s += *v as i32;
        }
    }
    for y in 0..h {
        let drow = &mut dst[y * stride..(y + 1) * stride];
        for (d, s) in drow.iter_mut().zip(&sums) {
            *d = (*s / n) as u8;
        }
        let add = (y + r + 1).min(h - 1);
        let sub = (y as i32 - r as i32).max(0) as usize;
        let arow = &src[add * stride..(add + 1) * stride];
        let srow = &src[sub * stride..(sub + 1) * stride];
        for i in 0..stride {
            sums[i] += arow[i] as i32 - srow[i] as i32;
        }
    }
}

/// Näherung eines Gauß-Weichzeichners durch mehrfachen Box-Blur.
pub fn box_blur(img: &RgbaImage, radius: usize, passes: usize) -> RgbaImage {
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w == 0 || h == 0 || radius == 0 {
        return img.clone();
    }
    let r = radius.min((w.min(h)).saturating_sub(1) / 2).max(1);
    let mut a = img.as_raw().clone();
    let mut b = vec![0u8; a.len()];
    for _ in 0..passes.max(1) {
        blur_pass_h(&a, &mut b, w, h, r);
        blur_pass_v(&b, &mut a, w, h, r);
    }
    RgbaImage::from_raw(w as u32, h as u32, a).unwrap()
}

// ───────────────────────── Zensieren ─────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CensorMode {
    Pixelate,
    Blur,
    Black,
}

pub type IRect = (u32, u32, u32, u32); // x, y, w, h

pub fn clamp_rect(img: &RgbaImage, x0: f32, y0: f32, x1: f32, y1: f32) -> Option<IRect> {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let (lx, hx) = (x0.min(x1).clamp(0.0, w), x0.max(x1).clamp(0.0, w));
    let (ly, hy) = (y0.min(y1).clamp(0.0, h), y0.max(y1).clamp(0.0, h));
    let (rw, rh) = ((hx - lx) as u32, (hy - ly) as u32);
    if rw < 2 || rh < 2 {
        None
    } else {
        Some((lx as u32, ly as u32, rw, rh))
    }
}

pub fn censor(img: &mut RgbaImage, rect: IRect, mode: CensorMode, strength: f32) {
    let (x, y, w, h) = rect;
    match mode {
        CensorMode::Black => {
            for yy in y..y + h {
                for xx in x..x + w {
                    img.put_pixel(xx, yy, Rgba([0, 0, 0, 255]));
                }
            }
        }
        CensorMode::Pixelate => {
            let longest = img.width().max(img.height()) as f32;
            let block = ((0.004 + strength * 0.03) * longest).max(3.0) as u32;
            let mut by = y;
            while by < y + h {
                let bh = block.min(y + h - by);
                let mut bx = x;
                while bx < x + w {
                    let bw = block.min(x + w - bx);
                    let (mut sr, mut sg, mut sb, mut sa) = (0u64, 0u64, 0u64, 0u64);
                    for yy in by..by + bh {
                        for xx in bx..bx + bw {
                            let p = img.get_pixel(xx, yy).0;
                            sr += p[0] as u64;
                            sg += p[1] as u64;
                            sb += p[2] as u64;
                            sa += p[3] as u64;
                        }
                    }
                    let n = (bw * bh) as u64;
                    let avg = Rgba([(sr / n) as u8, (sg / n) as u8, (sb / n) as u8, (sa / n) as u8]);
                    for yy in by..by + bh {
                        for xx in bx..bx + bw {
                            img.put_pixel(xx, yy, avg);
                        }
                    }
                    bx += bw;
                }
                by += bh;
            }
        }
        CensorMode::Blur => {
            let longest = img.width().max(img.height()) as f32;
            let radius = (((0.004 + strength * 0.05) * longest) as usize).max(3);
            // Rand mitnehmen, damit die Kanten nicht hart auslaufen
            let pad = (radius * 2) as u32;
            let px0 = x.saturating_sub(pad);
            let py0 = y.saturating_sub(pad);
            let px1 = (x + w + pad).min(img.width());
            let py1 = (y + h + pad).min(img.height());
            let sub = imageops::crop_imm(img, px0, py0, px1 - px0, py1 - py0).to_image();
            let blurred = box_blur(&sub, radius, 3);
            for yy in y..y + h {
                for xx in x..x + w {
                    img.put_pixel(xx, yy, *blurred.get_pixel(xx - px0, yy - py0));
                }
            }
        }
    }
}

// ───────────────────────── Zeichnen ─────────────────────────

#[inline]
fn blend(dst: &mut Rgba<u8>, col: [u8; 4], cov: f32) {
    let a = cov * col[3] as f32 / 255.0;
    if a <= 0.0 {
        return;
    }
    for c in 0..3 {
        dst.0[c] = (dst.0[c] as f32 * (1.0 - a) + col[c] as f32 * a + 0.5) as u8;
    }
    dst.0[3] = ((dst.0[3] as f32) + (255.0 - dst.0[3] as f32) * a) as u8;
}

pub fn draw_line(img: &mut RgbaImage, p0: (f32, f32), p1: (f32, f32), thickness: f32, col: [u8; 4]) {
    let r = (thickness * 0.5).max(0.5);
    let (w, h) = (img.width() as i32, img.height() as i32);
    let minx = ((p0.0.min(p1.0) - r - 1.0).floor() as i32).max(0);
    let maxx = ((p0.0.max(p1.0) + r + 1.0).ceil() as i32).min(w - 1);
    let miny = ((p0.1.min(p1.1) - r - 1.0).floor() as i32).max(0);
    let maxy = ((p0.1.max(p1.1) + r + 1.0).ceil() as i32).min(h - 1);
    let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
    let len2 = dx * dx + dy * dy;
    for y in miny..=maxy {
        for x in minx..=maxx {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let t = if len2 > 0.0 {
                (((px - p0.0) * dx + (py - p0.1) * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (cx, cy) = (p0.0 + dx * t, p0.1 + dy * t);
            let d = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
            let cov = (r + 0.5 - d).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend(img.get_pixel_mut(x as u32, y as u32), col, cov);
            }
        }
    }
}

pub fn draw_polyline(img: &mut RgbaImage, pts: &[(f32, f32)], thickness: f32, col: [u8; 4]) {
    if pts.len() == 1 {
        draw_line(img, pts[0], pts[0], thickness, col);
    }
    for w in pts.windows(2) {
        draw_line(img, w[0], w[1], thickness, col);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ShapeKind {
    Line,
    Arrow,
    Rect,
    Oval,
}

pub fn draw_shape(img: &mut RgbaImage, kind: ShapeKind, a: (f32, f32), b: (f32, f32), th: f32, col: [u8; 4]) {
    match kind {
        ShapeKind::Line => draw_line(img, a, b, th, col),
        ShapeKind::Arrow => {
            draw_line(img, a, b, th, col);
            let ang = (b.1 - a.1).atan2(b.0 - a.0);
            let len = (th * 5.0).max(18.0);
            for s in [-1.0f32, 1.0] {
                let t = ang + std::f32::consts::PI + s * 0.5;
                draw_line(img, b, (b.0 + len * t.cos(), b.1 + len * t.sin()), th, col);
            }
        }
        ShapeKind::Rect => {
            let (x0, y0, x1, y1) = (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1));
            draw_line(img, (x0, y0), (x1, y0), th, col);
            draw_line(img, (x1, y0), (x1, y1), th, col);
            draw_line(img, (x1, y1), (x0, y1), th, col);
            draw_line(img, (x0, y1), (x0, y0), th, col);
        }
        ShapeKind::Oval => {
            let (cx, cy) = ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
            let (rx, ry) = ((b.0 - a.0).abs() * 0.5, (b.1 - a.1).abs() * 0.5);
            let n = (((rx + ry) * 0.8) as usize).clamp(48, 720);
            let mut prev = (cx + rx, cy);
            for i in 1..=n {
                let t = i as f32 / n as f32 * std::f32::consts::TAU;
                let p = (cx + rx * t.cos(), cy + ry * t.sin());
                draw_line(img, prev, p, th, col);
                prev = p;
            }
        }
    }
}

// ───────────────────────── Text ─────────────────────────

pub fn load_font() -> Option<FontArc> {
    let candidates = [
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "C:\\Windows\\Fonts\\arial.ttf",
        "C:\\Windows\\Fonts\\tahoma.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    ];
    for c in candidates {
        if let Ok(bytes) = std::fs::read(c) {
            if let Ok(f) = FontArc::try_from_vec(bytes) {
                return Some(f);
            }
        }
    }
    FontArc::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT).ok()
}

/// Rendert Text in eine transparente Ebene (inkl. optionalem Schatten).
pub fn render_text(font: &FontArc, text: &str, px: f32, color: [u8; 4], shadow: bool) -> RgbaImage {
    let scaled = font.as_scaled(PxScale::from(px));
    let line_h = (scaled.ascent() - scaled.descent() + scaled.line_gap()).ceil().max(1.0);
    let lines: Vec<&str> = text.split('\n').collect();
    let mut widths = Vec::new();
    for line in &lines {
        let mut x = 0.0f32;
        let mut prev = None;
        for ch in line.chars() {
            let id = scaled.glyph_id(ch);
            if let Some(p) = prev {
                x += scaled.kern(p, id);
            }
            x += scaled.h_advance(id);
            prev = Some(id);
        }
        widths.push(x);
    }
    let pad = (px * 0.12).ceil() + 2.0;
    let wmax = widths.iter().cloned().fold(1.0f32, f32::max);
    let (iw, ih) = ((wmax + pad * 2.0).ceil() as u32, (line_h * lines.len() as f32 + pad * 2.0).ceil() as u32);
    let mut out = RgbaImage::from_pixel(iw.max(1), ih.max(1), Rgba([color[0], color[1], color[2], 0]));
    let mut cover = vec![0f32; (iw.max(1) * ih.max(1)) as usize];
    for (li, line) in lines.iter().enumerate() {
        let mut x = pad;
        let base_y = pad + li as f32 * line_h + scaled.ascent();
        let mut prev = None;
        for ch in line.chars() {
            let id = scaled.glyph_id(ch);
            if let Some(p) = prev {
                x += scaled.kern(p, id);
            }
            let glyph = id.with_scale_and_position(PxScale::from(px), point(x, base_y));
            x += scaled.h_advance(id);
            prev = Some(id);
            if let Some(og) = font.outline_glyph(glyph) {
                let b = og.px_bounds();
                og.draw(|gx, gy, c| {
                    let xx = b.min.x as i32 + gx as i32;
                    let yy = b.min.y as i32 + gy as i32;
                    if xx >= 0 && yy >= 0 && (xx as u32) < iw && (yy as u32) < ih {
                        let i = (yy as u32 * iw + xx as u32) as usize;
                        cover[i] = cover[i].max(c);
                    }
                });
            }
        }
    }
    if shadow {
        let off = (px / 18.0).round().max(1.0) as i32;
        let sh = box_blur(
            &RgbaImage::from_fn(iw, ih, |x, y| {
                let a = (cover[(y * iw + x) as usize] * 255.0) as u8;
                Rgba([0, 0, 0, a])
            }),
            ((px / 24.0) as usize).max(1),
            2,
        );
        for y in 0..ih {
            for x in 0..iw {
                let (sx, sy) = (x as i32 - off, y as i32 - off);
                if sx >= 0 && sy >= 0 && (sx as u32) < iw && (sy as u32) < ih {
                    let a = (sh.get_pixel(sx as u32, sy as u32).0[3] as f32 * 0.75) as u8;
                    out.put_pixel(x, y, Rgba([0, 0, 0, a]));
                }
            }
        }
    }
    for y in 0..ih {
        for x in 0..iw {
            let c = cover[(y * iw + x) as usize];
            if c > 0.0 {
                let mut p = *out.get_pixel(x, y);
                let a = c * color[3] as f32 / 255.0;
                let pa = p.0[3] as f32 / 255.0;
                let oa = a + pa * (1.0 - a);
                if oa > 0.0 {
                    for k in 0..3 {
                        p.0[k] = ((color[k] as f32 * a + p.0[k] as f32 * pa * (1.0 - a)) / oa) as u8;
                    }
                }
                p.0[3] = (oa * 255.0) as u8;
                out.put_pixel(x, y, p);
            }
        }
    }
    out
}

/// Legt eine Ebene mit Alphakanal an Position (x, y) über das Bild.
pub fn composite(img: &mut RgbaImage, layer: &RgbaImage, x: i32, y: i32) {
    for ly in 0..layer.height() {
        let iy = y + ly as i32;
        if iy < 0 || iy >= img.height() as i32 {
            continue;
        }
        for lx in 0..layer.width() {
            let ix = x + lx as i32;
            if ix < 0 || ix >= img.width() as i32 {
                continue;
            }
            let s = layer.get_pixel(lx, ly).0;
            if s[3] == 0 {
                continue;
            }
            let d = img.get_pixel_mut(ix as u32, iy as u32);
            let a = s[3] as f32 / 255.0;
            for k in 0..3 {
                d.0[k] = (d.0[k] as f32 * (1.0 - a) + s[k] as f32 * a + 0.5) as u8;
            }
            d.0[3] = ((d.0[3] as f32) + (255.0 - d.0[3] as f32) * a) as u8;
        }
    }
}

// ───────────────────────── Sonstiges ─────────────────────────

pub fn make_proxy(img: &RgbaImage, max_side: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    let longest = w.max(h);
    if longest <= max_side {
        return img.clone();
    }
    let s = max_side as f32 / longest as f32;
    let (nw, nh) = (((w as f32 * s).round() as u32).max(1), ((h as f32 * s).round() as u32).max(1));
    imageops::thumbnail(img, nw, nh)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adjust_and_censor_run() {
        let mut img = RgbaImage::from_pixel(64, 48, Rgba([120, 80, 200, 255]));
        let a = Adjust { exposure: 0.5, sharpness: 0.5, filter: Filter::Sepia, ..Default::default() };
        apply_adjust(&mut img, &a);
        censor(&mut img, (4, 4, 30, 20), CensorMode::Pixelate, 0.5);
        censor(&mut img, (4, 4, 30, 20), CensorMode::Blur, 0.5);
        draw_shape(&mut img, ShapeKind::Arrow, (3.0, 3.0), (50.0, 40.0), 4.0, [255, 0, 0, 255]);
        draw_shape(&mut img, ShapeKind::Oval, (3.0, 3.0), (50.0, 40.0), 4.0, [255, 0, 0, 255]);
        if let Some(f) = load_font() {
            let l = render_text(&f, "Hallo\nWelt", 20.0, [255, 255, 255, 255], true);
            composite(&mut img, &l, 5, 5);
            assert!(l.width() > 10);
        }
        assert_eq!(img.dimensions(), (64, 48));
    }
}
