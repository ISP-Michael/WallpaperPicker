use std::io::Write;
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageDecoder, ImageReader, Limits, RgbaImage};
use tiny_skia::{IntSize, Pixmap};

use crate::config;

pub const THUMB_WIDTH: u32 = 424;
pub const THUMB_HEIGHT: u32 = 238;
const THUMB_VERSION: u32 = 2;
const THUMB_QUALITY: u8 = 86;
const MAX_DIM: u32 = 16_384;
const MAX_PIXELS: u64 = 40_000_000;
const MAX_ALLOC: u64 = 256 * 1024 * 1024;

const EXTENSIONS: [&str; 5] = ["jpg", "jpeg", "png", "webp", "bmp"];

#[derive(Clone)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub sort_key: String,
    pub thumb: PathBuf,
    pub cache_key: u64,
    pub modified: u64,
    pub category: usize,
    pub classified: bool,
}

pub struct ScanOutcome {
    pub items: Vec<Item>,
    pub error: Option<String>,
}

pub fn is_wallpaper(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    EXTENSIONS
        .iter()
        .any(|candidate| ext.eq_ignore_ascii_case(candidate))
}

fn fnv1a64(seed: u64, bytes: &[u8]) -> u64 {
    let mut hash = seed;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn cache_key(path: &Path, meta: &std::fs::Metadata) -> u64 {
    use std::os::unix::ffi::OsStrExt;
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    hash = fnv1a64(hash, path.as_os_str().as_bytes());
    hash = fnv1a64(hash, &meta.len().to_le_bytes());
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok());
    let (secs, nanos) = match modified {
        Some(duration) => (duration.as_secs(), duration.subsec_nanos()),
        None => (u64::MAX, u32::MAX),
    };
    hash = fnv1a64(hash, &secs.to_le_bytes());
    hash = fnv1a64(hash, &nanos.to_le_bytes());
    hash = fnv1a64(hash, &u64::from(THUMB_VERSION).to_le_bytes());
    hash = fnv1a64(hash, &u64::from(THUMB_WIDTH).to_le_bytes());
    hash = fnv1a64(hash, &u64::from(THUMB_HEIGHT).to_le_bytes());
    hash
}

fn thumb_path_for(key: u64) -> PathBuf {
    config::cache_thumbs_dir().join(format!("{key:016x}.jpg"))
}

fn category_path(thumb: &Path) -> PathBuf {
    thumb.with_extension("cat")
}

pub fn scan(dir: &Path) -> ScanOutcome {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) => {
            return ScanOutcome {
                items: Vec::new(),
                error: Some(format!("{}: {err}", dir.display())),
            };
        }
    };
    let mut items = Vec::new();
    let mut warnings = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) => {
                warnings.push(err.to_string());
                continue;
            }
        };
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(err) => {
                warnings.push(err.to_string());
                continue;
            }
        };
        if !file_type.is_file() {
            continue;
        }
        let path = entry.path();
        if !is_wallpaper(&path) {
            continue;
        }
        let name_os = entry.file_name();
        use std::os::unix::ffi::OsStrExt;
        if name_os.as_bytes().first() == Some(&b'.') {
            continue;
        }
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(err) => {
                warnings.push(format!("{}: {err}", path.display()));
                continue;
            }
        };
        let name = name_os.to_string_lossy().into_owned();
        let sort_key = name.to_lowercase();
        let key = cache_key(&path, &meta);
        let modified = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        items.push(Item {
            path,
            name,
            sort_key,
            thumb: thumb_path_for(key),
            cache_key: key,
            modified,
            category: 9,
            classified: false,
        });
    }
    items.sort_by(|a, b| {
        a.sort_key
            .cmp(&b.sort_key)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.path.cmp(&b.path))
    });
    ScanOutcome {
        items,
        error: if warnings.is_empty() {
            None
        } else {
            Some(warnings.join("; "))
        },
    }
}

pub fn cached_category(item: &Item) -> Option<usize> {
    let text = std::fs::read_to_string(category_path(&item.thumb)).ok()?;
    let value: usize = text.trim().parse().ok()?;
    if value < 10 { Some(value) } else { None }
}

pub fn write_category(item: &Item, category: usize) -> Result<(), String> {
    let path = category_path(&item.thumb);
    let Some(parent) = path.parent() else {
        return Err("no cache dir".to_string());
    };
    if std::fs::create_dir_all(parent).is_err() {
        return Err("cannot create cache dir".to_string());
    }
    let tmp = parent.join(format!(
        ".cat-{}-{}.tmp",
        std::process::id(),
        item.cache_key
    ));
    std::fs::write(&tmp, format!("{category}\n")).map_err(|err| err.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|err| {
        let _ = std::fs::remove_file(&tmp);
        err.to_string()
    })
}

fn decode_image(path: &Path) -> Result<DynamicImage, String> {
    let mut reader = ImageReader::open(path).map_err(|err| err.to_string())?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIM);
    limits.max_image_height = Some(MAX_DIM);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let reader = reader
        .with_guessed_format()
        .map_err(|err| err.to_string())?;
    let mut decoder = reader.into_decoder().map_err(|err| err.to_string())?;
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 {
        return Err("empty image".to_string());
    }
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(format!("image too large: {width}x{height}"));
    }
    let orientation = decoder.orientation().map_err(|err| err.to_string())?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|err| err.to_string())?;
    image.apply_orientation(orientation);
    Ok(image)
}

fn flatten_in_place(image: &mut RgbaImage, background: [u8; 3]) {
    for pixel in image.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        if alpha == 255 {
            continue;
        }
        if alpha == 0 {
            pixel[0] = background[0];
            pixel[1] = background[1];
            pixel[2] = background[2];
        } else {
            let inverse = 255 - alpha;
            for channel in 0..3 {
                let src = u32::from(pixel[channel]);
                pixel[channel] =
                    ((src * alpha + u32::from(background[channel]) * inverse + 127) / 255) as u8;
            }
        }
        pixel[3] = 255;
    }
}

/// Integer area-average cover resize: crops the source to the target aspect
/// ratio and box-filters it without float intermediate buffers.
fn cover_resize(image: &RgbaImage, target_w: u32, target_h: u32) -> RgbaImage {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 || target_w == 0 || target_h == 0 {
        return RgbaImage::new(1, 1);
    }
    let (crop_w, crop_h) =
        if u64::from(width) * u64::from(target_h) >= u64::from(height) * u64::from(target_w) {
            let cw = (u64::from(height) * u64::from(target_w) / u64::from(target_h)).max(1);
            (cw.min(u64::from(width)) as u32, height)
        } else {
            let ch = (u64::from(width) * u64::from(target_h) / u64::from(target_w)).max(1);
            (width, ch.min(u64::from(height)) as u32)
        };
    let offset_x = (width - crop_w) / 2;
    let offset_y = (height - crop_h) / 2;
    let mut out = RgbaImage::new(target_w, target_h);
    for ty in 0..target_h {
        let sy0 = offset_y + ((u64::from(ty) * u64::from(crop_h)) / u64::from(target_h)) as u32;
        let sy1 = (offset_y
            + ((u64::from(ty + 1) * u64::from(crop_h)) / u64::from(target_h)) as u32)
            .max(sy0 + 1)
            .min(offset_y + crop_h);
        for tx in 0..target_w {
            let sx0 = offset_x + ((u64::from(tx) * u64::from(crop_w)) / u64::from(target_w)) as u32;
            let sx1 = (offset_x
                + ((u64::from(tx + 1) * u64::from(crop_w)) / u64::from(target_w)) as u32)
                .max(sx0 + 1)
                .min(offset_x + crop_w);
            let mut sums = [0u64; 4];
            let mut count = 0u64;
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let pixel = image.get_pixel(sx, sy);
                    sums[0] += u64::from(pixel[0]);
                    sums[1] += u64::from(pixel[1]);
                    sums[2] += u64::from(pixel[2]);
                    sums[3] += u64::from(pixel[3]);
                    count += 1;
                }
            }
            let count = count.max(1);
            out.put_pixel(
                tx,
                ty,
                image::Rgba([
                    (sums[0] / count) as u8,
                    (sums[1] / count) as u8,
                    (sums[2] / count) as u8,
                    (sums[3] / count) as u8,
                ]),
            );
        }
    }
    out
}

fn cover_resize_rgb(image: &image::RgbImage, target_w: u32, target_h: u32) -> RgbaImage {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 || target_w == 0 || target_h == 0 {
        return RgbaImage::new(1, 1);
    }
    let (crop_w, crop_h) =
        if u64::from(width) * u64::from(target_h) >= u64::from(height) * u64::from(target_w) {
            let cw = (u64::from(height) * u64::from(target_w) / u64::from(target_h)).max(1);
            (cw.min(u64::from(width)) as u32, height)
        } else {
            let ch = (u64::from(width) * u64::from(target_h) / u64::from(target_w)).max(1);
            (width, ch.min(u64::from(height)) as u32)
        };
    let offset_x = (width - crop_w) / 2;
    let offset_y = (height - crop_h) / 2;
    let mut out = RgbaImage::new(target_w, target_h);
    for ty in 0..target_h {
        let sy0 = offset_y + ((u64::from(ty) * u64::from(crop_h)) / u64::from(target_h)) as u32;
        let sy1 = (offset_y
            + ((u64::from(ty + 1) * u64::from(crop_h)) / u64::from(target_h)) as u32)
            .max(sy0 + 1)
            .min(offset_y + crop_h);
        for tx in 0..target_w {
            let sx0 = offset_x + ((u64::from(tx) * u64::from(crop_w)) / u64::from(target_w)) as u32;
            let sx1 = (offset_x
                + ((u64::from(tx + 1) * u64::from(crop_w)) / u64::from(target_w)) as u32)
                .max(sx0 + 1)
                .min(offset_x + crop_w);
            let mut sums = [0u64; 3];
            let mut count = 0u64;
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let pixel = image.get_pixel(sx, sy);
                    sums[0] += u64::from(pixel[0]);
                    sums[1] += u64::from(pixel[1]);
                    sums[2] += u64::from(pixel[2]);
                    count += 1;
                }
            }
            let count = count.max(1);
            out.put_pixel(
                tx,
                ty,
                image::Rgba([
                    (sums[0] / count) as u8,
                    (sums[1] / count) as u8,
                    (sums[2] / count) as u8,
                    255,
                ]),
            );
        }
    }
    out
}

fn prepare_cover(path: &Path, target_w: u32, target_h: u32) -> Result<RgbaImage, String> {
    let image = decode_image(path)?;
    if image.color().has_alpha() {
        let mut rgba = image.into_rgba8();
        flatten_in_place(&mut rgba, [16, 16, 20]);
        Ok(cover_resize(&rgba, target_w, target_h))
    } else {
        let rgb = image.into_rgb8();
        Ok(cover_resize_rgb(&rgb, target_w, target_h))
    }
}

fn valid_thumb(path: &Path) -> bool {
    image::image_dimensions(path)
        .map(|(w, h)| w == THUMB_WIDTH && h == THUMB_HEIGHT)
        .unwrap_or(false)
}

pub fn ensure_thumb(item: &Item) -> Result<(), String> {
    if item.thumb.is_file() && valid_thumb(&item.thumb) {
        return Ok(());
    }
    let Some(parent) = item.thumb.parent() else {
        return Err("no thumb cache dir".to_string());
    };
    std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    let resized = prepare_cover(&item.path, THUMB_WIDTH, THUMB_HEIGHT)?;
    let rgb = DynamicImage::ImageRgba8(resized).to_rgb8();
    let tmp = parent.join(format!(
        ".thumb-{}-{}.tmp",
        std::process::id(),
        item.cache_key
    ));
    let result = (|| -> Result<(), String> {
        let file = std::fs::File::create(&tmp).map_err(|err| err.to_string())?;
        let mut writer = std::io::BufWriter::new(file);
        let mut encoder = JpegEncoder::new_with_quality(&mut writer, THUMB_QUALITY);
        encoder.encode_image(&rgb).map_err(|err| err.to_string())?;
        writer.flush().map_err(|err| err.to_string())?;
        drop(writer);
        std::fs::rename(&tmp, &item.thumb).map_err(|err| err.to_string())?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn rgba_to_pixmap(image: RgbaImage) -> Option<Pixmap> {
    let (width, height) = image.dimensions();
    let size = IntSize::from_wh(width, height)?;
    Pixmap::from_vec(image.into_raw(), size)
}

pub fn load_thumb_file(thumb: &Path) -> Option<Pixmap> {
    let image = image::open(thumb).ok()?.to_rgba8();
    rgba_to_pixmap(image)
}

pub fn load_thumb(item: &Item) -> Result<(Pixmap, usize), String> {
    let mut rgba = match image::open(&item.thumb) {
        Ok(image) => image.to_rgba8(),
        Err(_) => {
            let _ = std::fs::remove_file(&item.thumb);
            ensure_thumb(item)?;
            image::open(&item.thumb)
                .map_err(|err| err.to_string())?
                .to_rgba8()
        }
    };
    let category = match cached_category(item) {
        Some(category) => category,
        None => {
            let category = classify_rgba(&rgba);
            let _ = write_category(item, category);
            category
        }
    };
    // JPEG thumbs are opaque.
    for pixel in rgba.pixels_mut() {
        pixel[3] = 255;
    }
    let pixmap = rgba_to_pixmap(rgba).ok_or_else(|| "invalid thumb size".to_string())?;
    Ok((pixmap, category))
}

pub fn load_full(path: &Path, target_w: u32, target_h: u32) -> Result<Pixmap, String> {
    if target_w == 0 || target_h == 0 || target_w > 8192 || target_h > 8192 {
        return Err(format!("invalid target size {target_w}x{target_h}"));
    }
    if u64::from(target_w) * u64::from(target_h) > MAX_PIXELS {
        return Err(format!("target too large {target_w}x{target_h}"));
    }
    let rgba = prepare_cover(path, target_w, target_h)?;
    rgba_to_pixmap(rgba).ok_or_else(|| "invalid full size".to_string())
}

pub fn classify_rgba(image: &RgbaImage) -> usize {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return 9;
    }
    const BINS: usize = 36;
    let mut histogram = [0.0f64; BINS];
    let mut chromatic = 0.0f64;
    let mut total = 0.0f64;
    let step: u32 = if u64::from(width) * u64::from(height) > 24_000 {
        2
    } else {
        1
    };
    let mut y = 0;
    while y < height {
        let mut x = 0;
        while x < width {
            let pixel = image.get_pixel(x, y);
            if pixel[3] > 127 {
                let r = f32::from(pixel[0]) / 255.0;
                let g = f32::from(pixel[1]) / 255.0;
                let b = f32::from(pixel[2]) / 255.0;
                let (hue, saturation, value) = rgb_to_hsv(r, g, b);
                let weight = f64::from(saturation * value);
                total += weight.max(0.01);
                if saturation >= 0.16 && value >= 0.10 {
                    let bin = (((hue * 36.0).floor() as usize) % BINS + BINS) % BINS;
                    histogram[bin] += weight;
                    chromatic += weight;
                }
            }
            x += step;
        }
        y += step;
    }
    if total <= 0.0 || chromatic / total < 0.10 {
        return 9;
    }
    let mut best_bin = 0usize;
    let mut best_weight = -1.0f64;
    for index in 0..BINS {
        let left = histogram[(index + BINS - 1) % BINS];
        let center = histogram[index];
        let right = histogram[(index + 1) % BINS];
        let smoothed = 0.25 * left + 0.5 * center + 0.25 * right;
        if smoothed > best_weight {
            best_weight = smoothed;
            best_bin = index;
        }
    }
    let hue = (best_bin as f32 + 0.5) * 10.0;
    crate::theme::category_for_hue(hue)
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

    let saturation = if max <= f32::EPSILON {
        0.0
    } else {
        delta / max
    };
    (hue, saturation, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(r: u8, g: u8, b: u8, w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_pixel(w, h, image::Rgba([r, g, b, 255]))
    }

    #[test]
    fn classify_primary_colors() {
        assert_eq!(classify_rgba(&solid(220, 30, 30, 32, 18)), 1);
        assert_eq!(classify_rgba(&solid(20, 40, 220, 32, 18)), 6);
        assert_eq!(classify_rgba(&solid(30, 180, 60, 32, 18)), 4);
        assert_eq!(classify_rgba(&solid(128, 128, 128, 32, 18)), 9);
    }

    #[test]
    fn classify_ignores_small_accent() {
        let mut img = solid(20, 40, 220, 40, 20);
        for y in 0..4 {
            for x in 0..4 {
                img.put_pixel(x, y, image::Rgba([240, 20, 20, 255]));
            }
        }
        assert_eq!(
            classify_rgba(&img),
            6,
            "small red accent must not beat blue area"
        );
    }

    #[test]
    fn cover_resize_keeps_center() {
        // Left half red, right half blue; a 16:9 target from a square source
        // crops top/bottom, both halves must survive.
        let mut img = RgbaImage::new(100, 100);
        for y in 0..100 {
            for x in 0..100 {
                img.put_pixel(
                    x,
                    y,
                    if x < 50 {
                        image::Rgba([255, 0, 0, 255])
                    } else {
                        image::Rgba([0, 0, 255, 255])
                    },
                );
            }
        }
        let out = cover_resize(&img, 160, 90);
        assert_eq!(out.dimensions(), (160, 90));
        assert_eq!(out.get_pixel(10, 45).0, [255, 0, 0, 255]);
        assert_eq!(out.get_pixel(150, 45).0, [0, 0, 255, 255]);
    }
}
