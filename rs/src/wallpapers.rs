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
}

impl Item {
    pub fn stem(&self) -> &str {
        self.name.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(&self.name)
    }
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

pub fn load_thumb(item: &Item) -> Option<Pixmap> {
    let image = image::open(&item.thumb).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    let size = IntSize::from_wh(width, height)?;
    Pixmap::from_vec(image.into_raw(), size)
}
