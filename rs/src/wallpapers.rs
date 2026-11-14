use std::path::{Path, PathBuf};

use tiny_skia::{IntSize, Pixmap};

use crate::config;

pub const THUMB_WIDTH: u32 = 424;
pub const THUMB_HEIGHT: u32 = 238;

const EXTENSIONS: [&str; 5] = ["jpg", "jpeg", "png", "webp", "bmp"];

#[derive(Clone)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub thumb: PathBuf,
    pub category: usize,
    pub classified: bool,
}

fn is_wallpaper(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    let ext = ext.to_ascii_lowercase();
    EXTENSIONS.contains(&ext.as_str())
}

fn modified_secs(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn thumb_path(path: &Path) -> PathBuf {
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("wallpaper");
    let safe: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '.' || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let stamp = modified_secs(path);

    config::cache_dir()
        .join("wallpaper-picker/thumbs-rs")
        .join(format!("{safe}-{stamp}.jpg"))
}

pub fn scan(dir: &Path) -> Vec<Item> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut items: Vec<Item> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && is_wallpaper(path))
        .map(|path| Item {
            name: path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .to_string(),
            thumb: thumb_path(&path),
            path,
            category: 9,
            classified: false,
        })
        .collect();

    items.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    items
}

pub fn ensure_thumb(item: &Item) -> bool {
    if item.thumb.is_file() {
        return true;
    }

    let Some(parent) = item.thumb.parent() else {
        return false;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return false;
    }

    let Ok(image) = image::open(&item.path) else {
        return false;
    };
    let resized = image
        .resize_exact(THUMB_WIDTH, THUMB_HEIGHT, image::imageops::FilterType::Triangle)
        .to_rgb8();

    resized
        .save_with_format(&item.thumb, image::ImageFormat::Jpeg)
        .is_ok()
}

pub fn load_thumb(item: &mut Item) -> Option<Pixmap> {    let image = image::open(&item.thumb).ok()?.into_rgba8();

    if !item.classified {
        item.category = classify(&image);
        item.classified = true;
    }

    let (width, height) = image.dimensions();
    let size = IntSize::from_wh(width, height)?;
    Pixmap::from_vec(image.into_raw(), size)
}

pub const FULL_WIDTH: u32 = 1600;
pub const FULL_HEIGHT: u32 = 900;

pub fn load_full(path: &std::path::Path) -> Option<Pixmap> {
    let image = image::open(path).ok()?;
    let (width, height) = (image.width(), image.height());
    if width == 0 || height == 0 {
        return None;
    }

    let scale = (FULL_WIDTH as f32 / width as f32).max(FULL_HEIGHT as f32 / height as f32);
    let scaled_w = (width as f32 * scale).ceil() as u32;
    let scaled_h = (height as f32 * scale).ceil() as u32;
    let resized = image.resize_exact(scaled_w, scaled_h, image::imageops::FilterType::Triangle);
    let x = (scaled_w.saturating_sub(FULL_WIDTH)) / 2;
    let y = (scaled_h.saturating_sub(FULL_HEIGHT)) / 2;
    let cropped = resized.crop_imm(x, y, FULL_WIDTH, FULL_HEIGHT).to_rgba8();

    Pixmap::from_vec(
        cropped.into_raw(),
        IntSize::from_wh(FULL_WIDTH, FULL_HEIGHT)?,
    )
}

fn classify(image: &image::RgbaImage) -> usize {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return 9;
    }

    let mut best_score = -1.0;
    let mut best = (0.0, 0.0, 0.0);

    // Average 4x4 blocks to keep JPEG noise from picking the category.
    let mut y = 0;
    while y + 4 <= height {
        let mut x = 0;
        while x + 4 <= width {
            let mut sum = [0u32; 3];
            for by in 0..4 {
                for bx in 0..4 {
                    let pixel = image.get_pixel(x + bx, y + by);
                    sum[0] += pixel[0] as u32;
                    sum[1] += pixel[1] as u32;
                    sum[2] += pixel[2] as u32;
                }
            }

            let r = sum[0] as f32 / 16.0 / 255.0;
            let g = sum[1] as f32 / 16.0 / 255.0;
            let b = sum[2] as f32 / 16.0 / 255.0;
            let (_, saturation, value) = rgb_to_hsv(r, g, b);
            let score = saturation * (0.35 + 0.65 * value);
            if score > best_score {
                best_score = score;
                best = (r, g, b);
            }

            x += 4;
        }
        y += 4;
    }

    let (hue, saturation, value) = rgb_to_hsv(best.0, best.1, best.2);
    crate::theme::category_for_hsv(hue * 360.0, saturation, value)
}

fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;

    let hue = if delta <= f32::EPSILON {
        0.0
    } else if max == r {
        ((g - b) / delta).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / delta + 2.0) / 6.0
    } else {
        ((r - g) / delta + 4.0) / 6.0
    };

    let saturation = if max <= f32::EPSILON { 0.0 } else { delta / max };
    (hue, saturation, max)
}
