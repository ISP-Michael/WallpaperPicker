use std::path::Path;
use std::process::Command;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, point};
use tiny_skia::Pixmap;

use crate::theme::Color;

#[derive(Clone, Copy)]
pub struct Clip {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

pub struct TextRenderer {
    regular: Option<FontVec>,
    bold: Option<FontVec>,
}

fn read_font(pattern: &str, fallbacks: &[&str]) -> Option<FontVec> {
    if let Ok(out) = Command::new("fc-match").args(["-f", "%{file}", pattern]).output() {
        if out.status.success() {
            let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if Path::new(&path).is_file() {
                if let Ok(bytes) = std::fs::read(&path) {
                    if let Ok(font) = FontVec::try_from_vec(bytes) {
                        return Some(font);
                    }
                }
            }
        }
    }

    for path in fallbacks {
        if let Ok(bytes) = std::fs::read(path) {
            if let Ok(font) = FontVec::try_from_vec(bytes) {
                return Some(font);
            }
        }
    }

    None
}

impl TextRenderer {
    pub fn load() -> Self {
        let regular = read_font(
            "DejaVu Sans",
            &[
                "/run/current-system/sw/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/etc/profiles/per-user/Michael/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            ],
        );
        let bold = read_font(
            "DejaVu Sans:bold",
            &[
                "/run/current-system/sw/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
                "/etc/profiles/per-user/Michael/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            ],
        );

        Self { regular, bold }
    }

    fn font(&self, bold_weight: bool) -> Option<&FontVec> {
        if bold_weight {
            self.bold.as_ref().or(self.regular.as_ref())
        } else {
            self.regular.as_ref()
        }
    }

    pub fn width(&self, text: &str, size: f32, bold_weight: bool) -> f32 {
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

        let scale = PxScale::from(size);
        let scaled = font.as_scaled(scale);
        let mut caret = x;
        let mut prev = None;

        for ch in text.chars() {
            let id = font.glyph_id(ch);
            if let Some(prev) = prev {
                caret += scaled.kern(prev, id);
            }

            if ch != ' ' {
                let glyph = id.with_scale_and_position(scale, point(caret, baseline));
                if let Some(outlined) = font.outline_glyph(glyph) {
                    let bounds = outlined.px_bounds();
                    outlined.draw(|gx, gy, coverage| {
                        let px = bounds.min.x + gx as f32;
                        let py = bounds.min.y + gy as f32;
                        if let Some(clip) = clip {
                            if px < clip.x0 || py < clip.y0 || px >= clip.x1 || py >= clip.y1 {
                                return;
                            }
                        }
                        blend_pixel(pixmap, px, py, color, coverage);
                    });
                }
            }

            caret += scaled.h_advance(id);
            prev = Some(id);
        }
    }
}

fn blend_pixel(pixmap: &mut Pixmap, x: f32, y: f32, color: Color, coverage: f32) {
    if coverage <= 0.0 {
        return;
    }

    let width = pixmap.width() as i32;
    let height = pixmap.height() as i32;
    let px = x.floor() as i32;
    let py = y.floor() as i32;
    if px < 0 || py < 0 || px >= width || py >= height {
        return;
    }

    let alpha = coverage * (color.a as f32 / 255.0);
    if alpha <= 0.0 {
        return;
    }

    let index = ((py as u32 * pixmap.width() + px as u32) * 4) as usize;
    let data = pixmap.data_mut();
    let source_alpha = color.a as f32 / 255.0;

    for channel in 0..3 {
        let src = match channel {
            0 => color.r,
            1 => color.g,
            _ => color.b,
        } as f32
            * source_alpha;
        let dst = data[index + channel] as f32;
        data[index + channel] = (src * alpha + dst * (1.0 - alpha)).round() as u8;
    }

    let dst_alpha = data[index + 3] as f32;
    data[index + 3] = (255.0 * alpha + dst_alpha * (1.0 - alpha)).round() as u8;
}
