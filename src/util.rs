// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use eframe::egui::ColorImage;
use image::{imageops, ImageFormat, RgbaImage};
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

#[derive(Default, Clone)]
pub struct Info {
    pub file_size: u64,
    pub modified: Option<SystemTime>,
    pub format: String,
    pub exif: Vec<(String, String)>,
}

pub struct Decoded {
    pub color: Arc<ColorImage>,
    pub full: [u32; 2],
    pub info: Info,
}

pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let (mut ia, mut ib) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ia.peek().copied(), ib.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                let mut nb = String::new();
                while let Some(c) = ia.peek().copied().filter(|c| c.is_ascii_digit()) {
                    na.push(c);
                    ia.next();
                }
                while let Some(c) = ib.peek().copied().filter(|c| c.is_ascii_digit()) {
                    nb.push(c);
                    ib.next();
                }
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let o = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(&y);
                }
                ia.next();
                ib.next();
            }
        }
    }
}

pub fn is_image(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| crate::EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn list_images(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_file() && is_image(p)).collect())
        .unwrap_or_default();
    v.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
    v
}

pub fn decode_full(path: &Path) -> Result<RgbaImage, String> {
    let mut reader = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    reader.no_limits();
    let mut dec = image::ImageReader::into_decoder(reader).map_err(|e| e.to_string())?;
    let orient = image::ImageDecoder::orientation(&mut dec).unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(dec).map_err(|e| e.to_string())?;
    img.apply_orientation(orient);
    Ok(img.into_rgba8())
}

pub fn to_color(img: &RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
}

pub fn decode_for_view(path: &Path) -> Result<Decoded, String> {
    let meta = std::fs::metadata(path).ok();
    let rgba = decode_full(path)?;
    let full = [rgba.width(), rgba.height()];
    let longest = full[0].max(full[1]);
    let color = if longest > 8192 {
        let s = 8192.0 / longest as f32;
        let (nw, nh) = (((full[0] as f32 * s) as u32).max(1), ((full[1] as f32 * s) as u32).max(1));
        to_color(&imageops::resize(&rgba, nw, nh, imageops::FilterType::Triangle))
    } else {
        to_color(&rgba)
    };
    let info = Info {
        file_size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
        modified: meta.and_then(|m| m.modified().ok()),
        format: path.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default(),
        exif: read_exif(path),
    };
    Ok(Decoded { color: Arc::new(color), full, info })
}

pub fn make_thumb(path: &Path) -> Option<ColorImage> {
    let img = decode_full(path).ok()?;
    let (w, h) = (img.width(), img.height());
    let s = 144.0 / w.max(h) as f32;
    let (nw, nh) = (((w as f32 * s) as u32).max(1), ((h as f32 * s) as u32).max(1));
    Some(to_color(&imageops::thumbnail(&img, nw, nh)))
}

fn read_exif(path: &Path) -> Vec<(String, String)> {
    use exif::{In, Tag};
    let mut out = vec![];
    let Ok(f) = std::fs::File::open(path) else { return out };
    let Ok(ex) = exif::Reader::new().read_from_container(&mut std::io::BufReader::new(f)) else { return out };
    let items = [
        (Tag::Make, "Hersteller"),
        (Tag::Model, "Kamera"),
        (Tag::LensModel, "Objektiv"),
        (Tag::DateTimeOriginal, "Aufgenommen"),
        (Tag::ExposureTime, "Belichtungszeit"),
        (Tag::FNumber, "Blende"),
        (Tag::PhotographicSensitivity, "ISO"),
        (Tag::FocalLength, "Brennweite"),
    ];
    for (tag, label) in items {
        if let Some(fld) = ex.get_field(tag, In::PRIMARY) {
            let v = fld.display_value().with_unit(&ex).to_string().replace('"', "");
            if !v.trim().is_empty() {
                out.push((label.to_string(), v));
            }
        }
    }
    out
}

pub fn human_size(b: u64) -> String {
    let b = b as f64;
    if b < 1024.0 {
        format!("{} B", b as u64)
    } else if b < 1024.0 * 1024.0 {
        format!("{:.0} KB", b / 1024.0)
    } else {
        format!("{:.1} MB", b / 1024.0 / 1024.0).replace('.', ",")
    }
}

pub fn elide(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let head: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

pub fn save_image(img: &RgbaImage, path: &Path) -> Result<(), String> {
    use image::codecs::jpeg::JpegEncoder;
    use image::ExtendedColorType;
    use std::io::BufWriter;
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let tmp = path.with_extension(format!("fvtmp.{ext}"));
    let res: Result<(), String> = match ext.as_str() {
        "jpg" | "jpeg" | "jfif" => (|| {
            let rgb = image::DynamicImage::ImageRgba8(img.clone()).to_rgb8();
            let f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
            let mut w = BufWriter::new(f);
            JpegEncoder::new_with_quality(&mut w, 95)
                .encode(rgb.as_raw(), rgb.width(), rgb.height(), ExtendedColorType::Rgb8)
                .map_err(|e| e.to_string())
        })(),
        _ => {
            let fmt = ImageFormat::from_extension(&ext).ok_or_else(|| format!("Unbekanntes Format: .{ext}"));
            fmt.and_then(|f| img.save_with_format(&tmp, f).map_err(|e| e.to_string()))
        }
    };
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

#[cfg(windows)]
fn spawn_hidden(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    let _ = cmd.creation_flags(0x0800_0000).spawn();
}
#[cfg(not(windows))]
fn spawn_hidden(cmd: &mut std::process::Command) {
    let _ = cmd.spawn();
}

pub fn open_default_apps_settings() {
    #[cfg(windows)]
    spawn_hidden(std::process::Command::new("cmd").args(["/C", "start", "", "ms-settings:defaultapps"]));
}

pub fn show_in_folder(path: &Path) {
    #[cfg(windows)]
    {
        spawn_hidden(std::process::Command::new("explorer").arg(format!("/select,{}", path.display())));
    }
    #[cfg(not(windows))]
    {
        if let Some(p) = path.parent() {
            spawn_hidden(std::process::Command::new("xdg-open").arg(p));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn natural_sort() {
        let mut v = vec!["img10.jpg", "img2.jpg", "IMG1.jpg"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["IMG1.jpg", "img2.jpg", "img10.jpg"]);
    }
    #[test]
    fn save_roundtrip() {
        let img = RgbaImage::from_fn(97, 61, |x, y| image::Rgba([(x * 2) as u8, (y * 3) as u8, 120, 255]));
        let dir = std::env::temp_dir().join("fv_test");
        let _ = std::fs::create_dir_all(&dir);
        for ext in ["jpg", "png", "webp", "bmp", "tiff", "gif"] {
            let p = dir.join(format!("t.{ext}"));
            save_image(&img, &p).unwrap_or_else(|e| panic!("{ext}: {e}"));
            let back = decode_full(&p).unwrap_or_else(|e| panic!("{ext}: {e}"));
            assert_eq!(back.dimensions(), (97, 61), "{ext}");
        }
    }
}
