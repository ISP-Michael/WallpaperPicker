use std::collections::HashMap;
use std::path::PathBuf;

use tiny_skia::{
    Color as SkColor, FillRule, FilterQuality, Paint, Path, PathBuilder, Pattern, Pixmap,
    SpreadMode, Stroke, Transform,
};

use crate::text::{Clip, TextRenderer};
use crate::theme::Color;
use crate::ui::{Layout, Rect, UiState};
use crate::wallpapers::{THUMB_HEIGHT, THUMB_WIDTH, Item};

pub struct Renderer {
    pub text: TextRenderer,
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            text: TextRenderer::load(),
        }
    }

    pub fn render(
        &self,
        width: u32,
        height: u32,
        ui: &UiState,
        thumbs: &HashMap<PathBuf, Pixmap>,
    ) -> Pixmap {
        let mut pixmap = Pixmap::new(width, height).expect("valid surface size");
        let theme = &ui.theme;
        let layout = ui.layout(width, height);

        pixmap.fill(SkColor::from_rgba8(0, 0, 0, 90));

        fill_round(&mut pixmap, layout.panel, 26.0, theme.surface.with_alpha(0.97));

        let title_baseline = layout.panel.y + 49.0;
        self.text.draw(
            &mut pixmap,
            "Обои",
            layout.panel.x + 30.0,
            title_baseline,
            21.0,
            theme.on_surface,
            None,
            true,
        );

        let count = format!("Всего: {}", ui.filtered.len());
        let count_width = self.text.width(&count, 12.0, false);
        self.text.draw(
            &mut pixmap,
            &count,
            layout.panel.right() - 30.0 - count_width,
            title_baseline - 3.0,
            12.0,
            theme.outline,
            None,
            false,
        );

        self.draw_search(&mut pixmap, &layout, ui);
        self.draw_theme_button(&mut pixmap, &layout, ui);

        if ui.filtered.is_empty() {
            let message = "Ничего не найдено";
            let message_width = self.text.width(message, 16.0, false);
            self.text.draw(
                &mut pixmap,
                message,
                layout.grid.x + (layout.grid.w - message_width) / 2.0,
                layout.grid.y + layout.grid.h / 2.0,
                16.0,
                theme.outline,
                None,
                false,
            );
        } else {
            for index in 0..ui.filtered.len() {
                if index == ui.selected {
                    continue;
                }
                self.draw_card(&mut pixmap, &layout, ui, thumbs, index);
            }
            self.draw_card(&mut pixmap, &layout, ui, thumbs, ui.selected);
        }

        let footer_baseline = layout.panel.bottom() - 24.0;
        match &ui.message {
            Some(message) => {
                self.text.draw(
                    &mut pixmap,
                    message,
                    layout.panel.x + 30.0,
                    footer_baseline,
                    13.0,
                    Color::new(255, 180, 171, 255),
                    None,
                    false,
                );
            }
            None => {
                if let Some(item) = ui.selected_item() {
                    self.text.draw(
                        &mut pixmap,
                        item.name.as_str(),
                        layout.panel.x + 30.0,
                        footer_baseline,
                        13.0,
                        theme.on_surface,
                        None,
                        false,
                    );
                }
            }
        }

        let hint = "Enter — применить · Esc — закрыть";
        let hint_width = self.text.width(hint, 11.5, false);
        self.text.draw(
            &mut pixmap,
            hint,
            layout.panel.right() - 30.0 - hint_width,
            footer_baseline,
            11.5,
            theme.outline,
            None,
            false,
        );

        pixmap
    }

    fn draw_theme_button(&self, pixmap: &mut Pixmap, layout: &Layout, ui: &UiState) {
        let rect = layout.theme_button;
        fill_round(pixmap, rect, rect.h / 2.0, ui.theme.surface_variant.with_alpha(0.55));

        let label = if ui.theme.mode == "light" {
            "Светлая"
        } else {
            "Тёмная"
        };
        let width = self.text.width(label, 13.5, false);
        let (_, cy) = rect.center();
        self.text.draw(
            pixmap,
            label,
            rect.x + (rect.w - width) / 2.0,
            cy + 5.0,
            13.5,
            ui.theme.on_surface,
            None,
            false,
        );
    }

    fn draw_search(&self, pixmap: &mut Pixmap, layout: &Layout, ui: &UiState) {
        let theme = &ui.theme;
        let search = layout.search;
        fill_round(pixmap, search, search.h / 2.0, theme.surface_variant.with_alpha(0.55));

        let (_cx, cy) = search.center();
        let icon_x = search.x + 22.0;
        let icon_y = cy;
        if let Some(path) = PathBuilder::from_circle(icon_x, icon_y, 6.5) {
            stroke_path(
                pixmap,
                &path,
                theme.outline,
                1.6,
            );
        }
        let mut handle = PathBuilder::new();
        handle.move_to(icon_x + 4.8, icon_y + 4.8);
        handle.line_to(icon_x + 9.6, icon_y + 9.6);
        if let Some(handle) = handle.finish() {
            stroke_path(pixmap, &handle, theme.outline, 1.6);
        }

        let text_x = search.x + 40.0;
        let baseline = cy + 5.0;
        let clip = Clip {
            x0: text_x,
            y0: search.y,
            x1: search.right() - 14.0,
            y1: search.bottom(),
        };

        if ui.query.is_empty() {
            self.text.draw(
                pixmap,
                "Поиск",
                text_x,
                baseline,
                14.5,
                theme.outline.with_alpha(0.9),
                Some(clip),
                false,
            );
        } else {
            self.text.draw(
                pixmap,
                ui.query.as_str(),
                text_x,
                baseline,
                14.5,
                theme.on_surface,
                Some(clip),
                false,
            );
            let width = self.text.width(ui.query.as_str(), 14.5, false);
            let caret_x = text_x + width + 2.0;
            if caret_x < clip.x1 {
                let mut caret = PathBuilder::new();
                caret.move_to(caret_x, cy - 9.0);
                caret.line_to(caret_x, cy + 9.0);
                if let Some(caret) = caret.finish() {
                    stroke_path(pixmap, &caret, theme.primary, 1.6);
                }
            }
        }
    }

    fn draw_card(
        &self,
        pixmap: &mut Pixmap,
        layout: &Layout,
        ui: &UiState,
        thumbs: &HashMap<PathBuf, Pixmap>,
        index: usize,
    ) {
        let Some(&item_index) = ui.filtered.get(index) else {
            return;
        };
        let item = &ui.all[item_index];
        let Some(rect) = layout.visual_rect(index, ui.selected) else {
            return;
        };

        let path = round_rect(rect.x, rect.y, rect.w, rect.h, 11.0);

        match thumbs.get(&item.path) {
            Some(thumb) => {
                let transform = Transform::from_row(
                    rect.w / THUMB_WIDTH as f32,
                    0.0,
                    0.0,
                    rect.h / THUMB_HEIGHT as f32,
                    rect.x,
                    rect.y,
                );
                let shader = Pattern::new(
                    thumb.as_ref(),
                    SpreadMode::Pad,
                    FilterQuality::Bilinear,
                    1.0,
                    transform,
                );
                let mut paint = Paint::default();
                paint.shader = shader;
                paint.anti_alias = true;
                pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
            }
            None => {
                fill_path_color(pixmap, &path, ui.theme.surface_variant.with_alpha(0.7).to_skia());
                let initials = initials(item);
                let width = self.text.width(&initials, 16.0, true);
                self.text.draw(
                    pixmap,
                    &initials,
                    rect.x + (rect.w - width) / 2.0,
                    rect.y + rect.h / 2.0 + 5.5,
                    16.0,
                    ui.theme.outline,
                    None,
                    true,
                );
            }
        }

        if ui.current.as_deref() == Some(item.path.as_path()) {
            let dot = PathBuilder::from_circle(rect.right() - 13.0, rect.y + 13.0, 6.0);
            if let Some(dot) = dot {
                fill_path_color(pixmap, &dot, SkColor::from_rgba8(0, 0, 0, 110));
            }
            let dot = PathBuilder::from_circle(rect.right() - 13.0, rect.y + 13.0, 4.0);
            if let Some(dot) = dot {
                fill_path_color(pixmap, &dot, ui.theme.primary.to_skia());
            }
        }
    }
}

fn initials(item: &Item) -> String {
    item.stem().chars().take(2).collect::<String>().to_uppercase()
}

pub fn round_rect(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Path {
    let radius = radius.min(w / 2.0).min(h / 2.0);
    let k = radius * 0.552_284_8;

    let mut builder = PathBuilder::new();
    builder.move_to(x + radius, y);
    builder.line_to(x + w - radius, y);
    builder.cubic_to(x + w - radius + k, y, x + w, y + radius - k, x + w, y + radius);
    builder.line_to(x + w, y + h - radius);
    builder.cubic_to(x + w, y + h - radius + k, x + w - radius + k, y + h, x + w - radius, y + h);
    builder.line_to(x + radius, y + h);
    builder.cubic_to(x + radius - k, y + h, x, y + h - radius + k, x, y + h - radius);
    builder.line_to(x, y + radius);
    builder.cubic_to(x, y + radius - k, x + radius - k, y, x + radius, y);
    builder.close();
    builder.finish().expect("non-empty rounded rect")
}

pub fn fill_round(pixmap: &mut Pixmap, rect: Rect, radius: f32, color: Color) {
    let path = round_rect(rect.x, rect.y, rect.w, rect.h, radius);
    fill_path_color(pixmap, &path, color.to_skia());
}

pub fn fill_path_color(pixmap: &mut Pixmap, path: &Path, color: SkColor) {
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    pixmap.fill_path(path, &paint, FillRule::Winding, Transform::identity(), None);
}

pub fn stroke_path(pixmap: &mut Pixmap, path: &Path, color: Color, width: f32) {
    let mut paint = Paint::default();
    paint.set_color(color.to_skia());
    paint.anti_alias = true;
    let stroke = Stroke {
        width,
        ..Stroke::default()
    };
    pixmap.stroke_path(path, &paint, &stroke, Transform::identity(), None);
}
