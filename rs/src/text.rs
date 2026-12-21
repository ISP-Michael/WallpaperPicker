#![allow(clippy::too_many_arguments)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, point};
use tiny_skia::Pixmap;

use crate::render::current_scale;
use crate::theme::Color;

#[derive(Clone, Copy)]
pub struct Clip {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct GlyphKey {
    bold: bool,
    size_bits: u32,
    glyph: u16,
    qx: u8,
    qy: u8,
}

struct CachedGlyph {
    min_x: f32,
    min_y: f32,
    left: i32,
    top: i32,
    w: usize,
    h: usize,
    coverage: Vec<f32>,
}

pub struct TextRenderer {
    regular: Option<FontVec>,
    bold: Option<FontVec>,
    widths: RefCell<HashMap<(String, u32, bool), f32>>,
    glyphs: RefCell<HashMap<GlyphKey, CachedGlyph>>,
    elides: RefCell<HashMap<(String, u32, u32, bool), String>>,
}

fn fc_match_path(pattern: &str) -> Option<String> {
    let mut child = Command::new("fc-match")
        .args(["-f", "%{file}", pattern])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if started.elapsed() >= Duration::from_millis(600) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    if !status.success() {
        return None;
    }
    let mut output = String::new();
    child.stdout.take()?.read_to_string(&mut output).ok()?;
    let path = output.trim().to_string();
    if path.is_empty() { None } else { Some(path) }
}

fn read_font(pattern: &str, file_name: &str) -> Option<FontVec> {
    let mut candidates: Vec<String> = Vec::new();
    if let Some(path) = fc_match_path(pattern) {
        candidates.push(path);
    }
    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(
            Path::new(&home)
                .join("share/fonts/truetype/DejaVu")
                .join(file_name)
                .display()
                .to_string(),
        );
    }
    let user = std::env::var("USER").unwrap_or_default();
    if !user.is_empty() {
        candidates.push(format!(
            "/etc/profiles/per-user/{user}/share/fonts/truetype/dejavu/{file_name}"
        ));
    }
    candidates.push(format!(
        "/run/current-system/sw/share/fonts/truetype/dejavu/{file_name}"
    ));
    candidates.push(format!("/usr/share/fonts/truetype/dejavu/{file_name}"));

    for path in candidates {
        if let Ok(bytes) = std::fs::read(&path) {
            if let Ok(font) = FontVec::try_from_vec(bytes) {
                return Some(font);
            }
        }
    }
    None
}

impl TextRenderer {
    pub fn load() -> Self {
        let regular = read_font("DejaVu Sans", "DejaVuSans.ttf");
        let bold = read_font("DejaVu Sans:bold", "DejaVuSans-Bold.ttf");

        Self {
            regular,
            bold,
            widths: RefCell::new(HashMap::new()),
            glyphs: RefCell::new(HashMap::new()),
            elides: RefCell::new(HashMap::new()),
        }
    }

    pub fn font_ok(&self) -> bool {
        self.regular.is_some() && self.bold.is_some()
    }

    pub fn cache_len(&self) -> usize {
        let widths = self.widths.borrow().len();
        let glyphs = self.glyphs.borrow().len();
        let elides = self.elides.borrow().len();
        widths + glyphs + elides
    }

    pub fn elide(&self, value: &str, max_width: f32, size: f32, bold: bool) -> String {
        let key = (value.to_string(), max_width.to_bits(), size.to_bits(), bold);
        if let Some(cached) = self.elides.borrow().get(&key) {
            return cached.clone();
        }
        let result = crate::render::elide_middle_with(value, max_width, |candidate| {
            self.width(candidate, size, bold)
        });
        let mut cache = self.elides.borrow_mut();
        if cache.len() >= 512 {
            cache.clear();
        }
        cache.insert(key, result.clone());
        result
    }

    fn font(&self, bold_weight: bool) -> Option<&FontVec> {
        if bold_weight {
            self.bold.as_ref().or(self.regular.as_ref())
        } else {
            self.regular.as_ref()
        }
    }

    pub fn width(&self, text: &str, size: f32, bold_weight: bool) -> f32 {
        let key = (text.to_string(), size.to_bits(), bold_weight);
        if let Some(value) = self.widths.borrow().get(&key) {
            return *value;
        }
        let Some(font) = self.font(bold_weight) else {
            return 0.0;
        };

        let scaled = font.as_scaled(PxScale::from(size));
        let mut caret = 0.0;
        let mut prev = None;
        for ch in text.chars() {
            let id = font.glyph_id(ch);
            if let Some(prev) = prev {
                caret += scaled.kern(prev, id);
            }
            caret += scaled.h_advance(id);
            prev = Some(id);
        }
        let mut cache = self.widths.borrow_mut();
        if cache.len() >= 512 {
            cache.clear();
        }
        cache.insert(key, caret);
        caret
    }

    pub fn draw(
        &self,
        pixmap: &mut Pixmap,
        text: &str,
        x: f32,
        baseline: f32,
        size: f32,
        color: Color,
        clip: Option<Clip>,
        bold_weight: bool,
    ) {
        let Some(font) = self.font(bold_weight) else {
            return;
        };
        let factor = current_scale();
        let size_px = size * factor;
        if size_px <= 0.0 {
            return;
        }
        let scale = PxScale::from(size_px);
        let scaled = font.as_scaled(scale);
        let mut caret = x * factor;
        let baseline_px = baseline * factor;
        let mut prev = None;
        let clip_px = clip.map(|c| (c.x0 * factor, c.y0 * factor, c.x1 * factor, c.y1 * factor));

        for ch in text.chars() {
            let id = font.glyph_id(ch);
            if let Some(prev) = prev {
                caret += scaled.kern(prev, id);
            }

            if ch != ' ' {
                let fx = (caret - caret.floor()).clamp(0.0, 0.999_999);
                let fy = (baseline_px - baseline_px.floor()).clamp(0.0, 0.999_999);
                let qx = ((fx * 4.0).round() as i32).min(4) as u8;
                let qy = ((fy * 4.0).round() as i32).min(4) as u8;
                let pos_x = caret.floor() + f32::from(qx) / 4.0;
                let pos_y = baseline_px.floor() + f32::from(qy) / 4.0;
                let key = GlyphKey {
                    bold: bold_weight,
                    size_bits: size_px.to_bits(),
                    glyph: id.0,
                    qx,
                    qy,
                };
                let cached = {
                    let cache = self.glyphs.borrow();
                    cache.get(&key).map(|glyph| {
                        (
                            glyph.min_x,
                            glyph.min_y,
                            glyph.left,
                            glyph.top,
                            glyph.w,
                            glyph.h,
                            glyph.coverage.clone(),
                        )
                    })
                };
                let (min_x, min_y, left, top, w, h, coverage) = match cached {
                    Some(value) => value,
                    None => {
                        let mut entry = CachedGlyph {
                            min_x: 0.0,
                            min_y: 0.0,
                            left: 0,
                            top: 0,
                            w: 0,
                            h: 0,
                            coverage: Vec::new(),
                        };
                        let glyph = id.with_scale_and_position(scale, point(pos_x, pos_y));
                        if let Some(outlined) = font.outline_glyph(glyph) {
                            let bounds = outlined.px_bounds();
                            let w = bounds.width() as usize;
                            let h = bounds.height() as usize;
                            if w > 0 && h > 0 && w <= 512 && h <= 512 {
                                let mut coverage = vec![0.0f32; w * h];
                                outlined.draw(|gx, gy, value| {
                                    let idx = gy as usize * w + gx as usize;
                                    if idx < coverage.len() {
                                        coverage[idx] = value;
                                    }
                                });
                                entry = CachedGlyph {
                                    min_x: bounds.min.x,
                                    min_y: bounds.min.y,
                                    left: bounds.min.x.floor() as i32,
                                    top: bounds.min.y.floor() as i32,
                                    w,
                                    h,
                                    coverage,
                                };
                            }
                        }
                        let values = (
                            entry.min_x,
                            entry.min_y,
                            entry.left,
                            entry.top,
                            entry.w,
                            entry.h,
                            entry.coverage.clone(),
                        );
                        if entry.w > 0 && entry.h > 0 {
                            let mut cache = self.glyphs.borrow_mut();
                            if cache.len() >= 4096 {
                                cache.clear();
                            }
                            cache.insert(key, entry);
                        }
                        values
                    }
                };
                if w == 0 || h == 0 {
                    caret += scaled.h_advance(id);
                    prev = Some(id);
                    continue;
                }
                // Clip the glyph bitmap to the physical canvas once.
                let (clip_x0, clip_y0, clip_x1, clip_y1) = match clip_px {
                    Some((x0, y0, x1, y1)) => (x0, y0, x1, y1),
                    None => (
                        f32::NEG_INFINITY,
                        f32::NEG_INFINITY,
                        f32::INFINITY,
                        f32::INFINITY,
                    ),
                };
                let gx_start = ((clip_x0 - min_x).ceil().max(0.0) as usize).min(w);
                let gx_end = ((clip_x1 - min_x).ceil().max(0.0) as usize).min(w);
                let gy_start = ((clip_y0 - min_y).ceil().max(0.0) as usize).min(h);
                let gy_end = ((clip_y1 - min_y).ceil().max(0.0) as usize).min(h);
                for gy in gy_start..gy_end {
                    let py = top + gy as i32;
                    if py < 0 || py >= pixmap.height() as i32 {
                        continue;
                    }
                    let row = gy * w;
                    for gx in gx_start..gx_end {
                        let coverage_value = coverage[row + gx];
                        if coverage_value <= 0.0 {
                            continue;
                        }
                        let px = left + gx as i32;
                        blend_pixel_at(pixmap, px, py, color, coverage_value);
                    }
                }
            }

            caret += scaled.h_advance(id);
            prev = Some(id);
        }
    }
}

fn blend_pixel_at(pixmap: &mut Pixmap, px: i32, py: i32, color: Color, coverage: f32) {
    if coverage <= 0.0 {
        return;
    }
    let width = pixmap.width() as i32;
    let height = pixmap.height() as i32;
    if px < 0 || py < 0 || px >= width || py >= height {
        return;
    }

    let alpha = (coverage * (color.a as f32 / 255.0)).clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return;
    }

    let index = ((py as u32 * pixmap.width() + px as u32) * 4) as usize;
    let data = pixmap.data_mut();
    let inverse = 1.0 - alpha;

    // Premultiplied "over": source = color.rgb * alpha.
    let channels = [color.r, color.g, color.b];
    for channel in 0..3 {
        let source = channels[channel] as f32;
        let dst = data[index + channel] as f32;
        data[index + channel] = (source * alpha + dst * inverse).round() as u8;
    }

    let dst_alpha = data[index + 3] as f32;
    data[index + 3] = (255.0 * alpha + dst_alpha * inverse)
        .round()
        .clamp(0.0, 255.0) as u8;
}
