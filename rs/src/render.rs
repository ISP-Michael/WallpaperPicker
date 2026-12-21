use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use tiny_skia::{
    Color as SkColor, FillRule, FilterQuality, GradientStop, LinearGradient, Mask, Paint, Path,
    PathBuilder, Pattern, Pixmap, PixmapPaint, Rect as SkRect, SpreadMode, Stroke, Transform,
};

use crate::text::{Clip, TextRenderer};
use crate::theme::{Color, Theme, CATEGORIES};
use crate::ui::{Frame, Hover, Rect, UiState, ViewMode};
use crate::wallpapers::Item;

pub struct Renderer {
    pub text: TextRenderer,
    cards: HashMap<CardKey, Pixmap>,
    tiles: HashMap<TileKey, Pixmap>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct TileKey {
    path: PathBuf,
    w: u32,
    h: u32,
    has_image: bool,
    state: u8,
    current: bool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct CardKey {
    path: PathBuf,
    current: bool,
    has_image: bool,
    hires: bool,
    w: u32,
    h: u32,
}

pub struct Scene<'a> {
    pub thumbs: &'a HashMap<PathBuf, Pixmap>,
    pub current_image: Option<&'a Pixmap>,
    pub background: Option<&'a Pixmap>,
    pub background_fade: Option<(&'a Pixmap, f32)>,
    pub card_x: Option<&'a HashMap<PathBuf, f32>>,
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            text: TextRenderer::load(),
            cards: HashMap::new(),
            tiles: HashMap::new(),
        }
    }

    pub fn clear_cache(&mut self) {
        self.cards.clear();
        self.tiles.clear();
    }

    fn ensure_tile(
        &mut self,
        key: TileKey,
        image: Option<&Pixmap>,
        width: f32,
        height: f32,
        name: &str,
        is_current: bool,
        theme: &Theme,
    ) {
        if self.tiles.contains_key(&key) {
            return;
        }
        let w = width.round().max(1.0) as u32;
        let h = height.round().max(1.0) as u32;
        if w > 4096 || h > 4096 {
            return;
        }
        let Some(mut pixmap) = Pixmap::new(w, h) else {
            return;
        };
        let rect = Rect {
            x: 0.0,
            y: 0.0,
            w: w as f32,
            h: h as f32,
        };
        let path = round_rect(0.0, 0.0, rect.w, rect.h, 12.0);
        match image {
            Some(image) => draw_cover(&mut pixmap, image, rect, Some(&path), None),
            None => fill_path_color(&mut pixmap, &path, theme.surface_variant.to_skia()),
        }

        let light = theme.mode == "light";
        let dim = match key.state {
            2 => 0,
            1 => if light { 10 } else { 17 },
            _ => if light { 34 } else { 51 },
        };
        if dim > 0 {
            fill_path_color(&mut pixmap, &path, SkColor::from_rgba8(0, 0, 0, dim));
        }

        let alpha_end = if light { 225 } else { 204 };
        if let Some(shader) = LinearGradient::new(
            tiny_skia::Point::from_xy(0.0, rect.h - 46.0),
            tiny_skia::Point::from_xy(0.0, rect.h),
            vec![
                GradientStop::new(
                    0.0,
                    SkColor::from_rgba8(theme.surface.r, theme.surface.g, theme.surface.b, 0),
                ),
                GradientStop::new(
                    1.0,
                    SkColor::from_rgba8(
                        theme.surface.r,
                        theme.surface.g,
                        theme.surface.b,
                        alpha_end,
                    ),
                ),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            let mut paint = Paint::default();
            paint.shader = shader;
            paint.anti_alias = true;
            pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }

        let label = elide_middle(&self.text, name, rect.w - 20.0, 12.0, false);
        self.text.draw(
            &mut pixmap,
            &label,
            10.0,
            rect.h - 9.0,
            12.0,
            theme.on_surface,
            Some(Clip {
                x0: 0.0,
                y0: 0.0,
                x1: rect.w,
                y1: rect.h,
            }),
            false,
        );

        if key.state == 2 {
            stroke_path(&mut pixmap, &path, theme.primary.with_alpha(0.95), 2.0);
        }
        if is_current {
            self.draw_now_pill(&mut pixmap, rect.w - 6.0, 6.0, theme);
        }
        if self.tiles.len() >= 64 {
            self.tiles.clear();
        }
        self.tiles.insert(key, pixmap);
    }

    pub fn prewarm_cards(
        &mut self,
        width: u32,
        height: u32,
        ui: &UiState,
        thumbs: &HashMap<PathBuf, Pixmap>,
        current_image: Option<&Pixmap>,
    ) {
        let frame = ui.frame(width, height);
        for (index, delta) in ui.visible_carousel() {
            let Some(&item_index) = ui.filtered.get(index) else {
                continue;
            };
            let item = &ui.all[item_index];
            let current = delta == 0;
            let image = if current {
                current_image.or_else(|| thumbs.get(&item.path))
            } else {
                thumbs.get(&item.path)
            };
            let width = if current {
                frame.carousel.current_w
            } else {
                frame.carousel.slice_w
            };
            let key = CardKey {
                path: item.path.clone(),
                current,
                has_image: image.is_some(),
                hires: current && current_image.is_some(),
                w: width.round().max(1.0) as u32,
                h: frame.carousel.height.round().max(1.0) as u32,
            };
            self.ensure_card(
                key,
                image,
                width,
                frame.carousel.height,
                current,
                frame.carousel.skew,
                ui.theme.surface_variant,
            );
        }
    }

    fn ensure_card(
        &mut self,
        key: CardKey,
        image: Option<&Pixmap>,
        width: f32,
        height: f32,
        current: bool,
        skew: f32,
        placeholder: Color,
    ) {
        if self.cards.contains_key(&key) {
            return;
        }

        let started = std::time::Instant::now();
        let Some(mut card) = build_card(image, width, height, current, skew, placeholder) else {
            return;
        };
        let after_card = started.elapsed();
        feather_edges(&mut card);
        self.cards.insert(key, card);
        if current && std::env::var_os("WP_TRACE").is_some() {
            eprintln!(
                "card current: build {:.1} feather {:.1} total {:.1} ms",
                after_card.as_secs_f64() * 1000.0,
                (started.elapsed() - after_card).as_secs_f64() * 1000.0,
                started.elapsed().as_secs_f64() * 1000.0
            );
        }
    }

    pub fn render(&mut self, width: u32, height: u32, ui: &UiState, scene: &Scene) -> Option<Pixmap> {
        let trace = std::env::var_os("WP_TRACE").is_some();
        let started = std::time::Instant::now();
        let mut pixmap = Pixmap::new(width, height)?;

        let background = scene.background;
        let background_fade = scene.background_fade;
        if let Some((old, progress)) = background_fade {
            copy_opaque(&mut pixmap, old);
            if let Some(new) = background {
                blend_opaque(&mut pixmap, new, progress);
            }
        } else {
            match background {
                Some(background) => copy_opaque(&mut pixmap, background),
                None => pixmap.fill(ui.theme.surface.to_skia()),
            }
        }

        let after_bg = started.elapsed();
        let frame = ui.frame(width, height);
        self.draw_bar(&mut pixmap, &frame, ui);
        let after_bar = started.elapsed();

        if ui.filtered.is_empty() {
            self.draw_empty(&mut pixmap, &frame, ui);
        } else {
            match ui.view {
                ViewMode::Carousel => self.draw_carousel(&mut pixmap, &frame, ui, scene),
                ViewMode::Grid => self.draw_grid(&mut pixmap, &frame, ui, scene.thumbs),
            }
        }

        if !ui.filtered.is_empty() {
            self.draw_hint(&mut pixmap, ui);
        }
        self.draw_tooltip(&mut pixmap, &frame, ui);
        if let Some(message) = &ui.message {
            self.draw_toast(&mut pixmap, width, height, message, &ui.theme);
        }
        if trace {
            eprintln!(
                "render: bg {:.1} bar {:.1} total {:.1} ms",
                after_bg.as_secs_f64() * 1000.0,
                (after_bar - after_bg).as_secs_f64() * 1000.0,
                started.elapsed().as_secs_f64() * 1000.0
            );
        }

        Some(pixmap)
    }

    pub fn build_background(
        source: Option<&Pixmap>,
        width: u32,
        height: u32,
        theme: &Theme,
    ) -> Option<Pixmap> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return None;
        }
        let mut pixmap = Pixmap::new(width, height)?;

        match source {
            Some(source) => draw_cover(
                &mut pixmap,
                source,
                Rect {
                    x: 0.0,
                    y: 0.0,
                    w: width as f32,
                    h: height as f32,
                },
                None,
                None,
            ),
            None => pixmap.fill(theme.surface.to_skia()),
        }

        let light = theme.mode == "light";
        let (dim, top_alpha, bottom_alpha) = if light { (32, 0, 64) } else { (77, 13, 89) };
        if source.is_some() {
            fill_rect_color(
                &mut pixmap,
                Rect {
                    x: 0.0,
                    y: 0.0,
                    w: width as f32,
                    h: height as f32,
                },
                Color::new(0, 0, 0, dim),
            );

            let stops = vec![
                GradientStop::new(0.0, SkColor::from_rgba8(0, 0, 0, top_alpha)),
                GradientStop::new(1.0, SkColor::from_rgba8(0, 0, 0, bottom_alpha)),
            ];
            if let Some(shader) = LinearGradient::new(
                tiny_skia::Point::from_xy(0.0, 0.0),
                tiny_skia::Point::from_xy(0.0, height as f32),
                stops,
                SpreadMode::Pad,
                Transform::identity(),
            ) {
                let mut paint = Paint::default();
                paint.shader = shader;
                if let Some(rect) = SkRect::from_xywh(0.0, 0.0, width as f32, height as f32) {
                    pixmap.fill_rect(rect, &paint, Transform::identity(), None);
                }
            }
        }

        Some(pixmap)
    }

    fn draw_bar(&self, pixmap: &mut Pixmap, frame: &Frame, ui: &UiState) {
        let theme = &ui.theme;
        let bar = &frame.bar;
        fill_round(pixmap, bar.rect, 23.0, theme.surface.with_alpha(0.94));

        for separator in bar.separators {
            fill_round(pixmap, separator, 0.5, theme.outline.with_alpha(0.35));
        }

        // Active colour label (readout pill)
        fill_round(pixmap, bar.label, 14.0, theme.on_surface.with_alpha(0.08));
        let label_index = match ui.hover {
            Hover::Dot(index) => index.min(CATEGORIES.len() - 1),
            _ => ui.color_filter.min(CATEGORIES.len() - 1),
        };
        let label_category = &CATEGORIES[label_index];
        let label_text = label_category.name;
        let label_scale = (bar.label.w / 86.0).clamp(0.6, 1.0);
        let label_size = 13.0 * label_scale;
        let label_width = self.text.width(label_text, label_size, false);
        let total = 10.0 * label_scale + 6.0 * label_scale + label_width;
        let start = bar.label.x + (bar.label.w - total) / 2.0;
        let center_y = bar.label.y + bar.label.h / 2.0;
        fill_circle(
            pixmap,
            start + 5.0 * label_scale,
            center_y,
            4.5 * label_scale,
            category_color(label_index, theme),
        );
        self.text.draw(
            pixmap,
            label_text,
            start + 16.0 * label_scale,
            center_y + 4.7 * label_scale,
            label_size,
            theme.on_surface,
            Some(Clip {
                x0: bar.label.x + 2.0,
                y0: bar.label.y,
                x1: bar.label.right() - 2.0,
                y1: bar.label.bottom(),
            }),
            false,
        );

        self.draw_button(pixmap, bar.grid_button, ui.hover == Hover::GridButton, theme);
        self.draw_grid_icon(pixmap, bar.grid_button, ui.view == ViewMode::Grid, theme);

        let icon_scale = (bar.refresh.w / 30.0).clamp(0.6, 1.0);
        let icon_size = 18.0 * icon_scale;
        for (rect, hovered, glyph) in [
            (bar.refresh, Hover::Refresh, "⟳"),
            (bar.random, Hover::Random, "⇄"),
        ] {
            self.draw_button(pixmap, rect, ui.hover == hovered, theme);
            let width = self.text.width(glyph, icon_size, false);
            let (_, cy) = rect.center();
            self.text.draw(
                pixmap,
                glyph,
                rect.x + (rect.w - width) / 2.0,
                cy + 6.0 * icon_scale,
                icon_size,
                theme.on_surface.with_alpha(0.9),
                None,
                false,
            );
        }

        // Theme chip (dimmed while the mode switch is in flight)
        let busy = ui.theme_busy;
        let chip_scale = (bar.theme.w / 90.0).clamp(0.6, 1.0);
        fill_round(
            pixmap,
            bar.theme,
            14.0,
            theme.on_surface.with_alpha(if busy { 0.04 } else { 0.08 }),
        );
        let theme_label = if theme.mode == "light" { "Light" } else { "Dark" };
        let label_size = 12.0 * chip_scale;
        let theme_width = self.text.width(theme_label, label_size, false);
        let total = 8.0 * chip_scale + 5.0 * chip_scale + theme_width;
        let start = bar.theme.x + (bar.theme.w - total) / 2.0;
        let center_y = bar.theme.y + bar.theme.h / 2.0;
        fill_circle(
            pixmap,
            start + 4.0 * chip_scale,
            center_y,
            4.0 * chip_scale,
            theme.primary.with_alpha(if busy { 0.5 } else { 1.0 }),
        );
        self.text.draw(
            pixmap,
            theme_label,
            start + 13.0 * chip_scale,
            center_y + 4.3 * chip_scale,
            label_size,
            theme.on_surface.with_alpha(if busy { 0.55 } else { 1.0 }),
            Some(Clip {
                x0: bar.theme.x + 2.0,
                y0: bar.theme.y,
                x1: bar.theme.right() - 2.0,
                y1: bar.theme.bottom(),
            }),
            false,
        );

        // Colour dots with ring for the active one.
        for (index, slot) in bar.dots.iter().enumerate() {
            let selected = index == ui.color_filter;
            let hovered = ui.hover == Hover::Dot(index);
            let (cx, cy) = slot.center();
            let base = slot.w.min(slot.h);
            let radius = if selected {
                base * 0.48
            } else if hovered {
                base * 0.45
            } else {
                base * 0.40
            };
            fill_circle(pixmap, cx, cy, radius, category_color(index, theme));
            if selected || hovered {
                let ring_radius = base * 0.5;
                if let Some(path) = PathBuilder::from_circle(cx, cy, ring_radius) {
                    let ring_color = if selected {
                        theme.on_surface.with_alpha(0.9)
                    } else {
                        theme.on_surface.with_alpha(0.45)
                    };
                    stroke_path(pixmap, &path, ring_color, if selected { 1.6 } else { 1.2 });
                }
            }
        }

        // Search
        let search_scale = (bar.search.w / 200.0).clamp(0.55, 1.0);
        fill_round(
            pixmap,
            bar.search,
            14.0,
            theme.on_surface.with_alpha(0.08),
        );
        let icon_color = theme.on_surface_variant.with_alpha(0.9);
        let icon_x = bar.search.x + 17.0 * search_scale;
        let icon_y = bar.search.y + bar.search.h / 2.0;
        if let Some(path) = PathBuilder::from_circle(icon_x, icon_y, 6.0 * search_scale) {
            stroke_path(pixmap, &path, icon_color, 1.5);
        }
        let mut handle = PathBuilder::new();
        handle.move_to(icon_x + 4.4 * search_scale, icon_y + 4.4 * search_scale);
        handle.line_to(icon_x + 8.6 * search_scale, icon_y + 8.6 * search_scale);
        if let Some(handle) = handle.finish() {
            stroke_path(pixmap, &handle, icon_color, 1.5);
        }

        let text_size = (14.0 * search_scale).max(9.0);
        let text_x = bar.search.x + 32.0 * search_scale;
        let baseline = bar.search.y + bar.search.h / 2.0 + 5.0 * search_scale;
        let clear_reserve = if ui.query.is_empty() { 10.0 } else { 24.0 } * search_scale;
        let clip = Clip {
            x0: text_x,
            y0: bar.search.y,
            x1: bar.search.right() - clear_reserve,
            y1: bar.search.bottom(),
        };
        let available = (clip.x1 - clip.x0).max(1.0);
        let prefix: String = ui.query.chars().take(ui.caret).collect();
        let prefix_w = self.text.width(&prefix, text_size, false);
        let total_w = self.text.width(&ui.query, text_size, false);
        let scroll = if total_w <= available {
            0.0
        } else {
            (prefix_w - (available - 8.0)).clamp(0.0, (total_w - available).max(0.0))
        };
        if ui.query.is_empty() {
            self.text.draw(
                pixmap,
                "Search",
                text_x,
                baseline,
                text_size,
                theme.on_surface_variant.with_alpha(0.85),
                Some(clip),
                false,
            );
        } else {
            if let Some((start, end)) = ui.selection {
                if end > start {
                    let before: String = ui.query.chars().take(start).collect();
                    let upto: String = ui.query.chars().take(end).collect();
                    let x0 = (text_x + self.text.width(&before, text_size, false) - scroll)
                        .max(clip.x0);
                    let x1 = (text_x + self.text.width(&upto, text_size, false) - scroll)
                        .min(clip.x1);
                    if x1 > x0 {
                        fill_rect_color(
                            pixmap,
                            Rect {
                                x: x0,
                                y: bar.search.y + 5.0,
                                w: x1 - x0,
                                h: (bar.search.h - 10.0).max(1.0),
                            },
                            theme.primary.with_alpha(0.30),
                        );
                    }
                }
            }
            self.text.draw(
                pixmap,
                ui.query.as_str(),
                text_x - scroll,
                baseline,
                text_size,
                theme.on_surface,
                Some(clip),
                false,
            );
        }

        if ui.focus == crate::ui::Focus::Search {
            let caret_x = (text_x + prefix_w - scroll).clamp(clip.x0, clip.x1 - 1.0);
            if caret_x >= clip.x0 {
                let mut caret = PathBuilder::new();
                caret.move_to(caret_x, bar.search.y + 6.0);
                caret.line_to(caret_x, bar.search.bottom() - 6.0);
                if let Some(caret) = caret.finish() {
                    stroke_path(pixmap, &caret, theme.primary, 1.5);
                }
            }
        }

        if !ui.query.is_empty() {
            let glyph = "✕";
            let size = (11.0 * search_scale).max(8.0);
            let width = self.text.width(glyph, size, false);
            let (_, cy) = bar.search.center();
            let clear_hover = ui.hover == Hover::SearchClear;
            self.text.draw(
                pixmap,
                glyph,
                bar.search.right() - 12.0 * search_scale - width / 2.0,
                cy + 4.0 * search_scale,
                size,
                theme
                    .on_surface_variant
                    .with_alpha(if clear_hover { 1.0 } else { 0.8 }),
                None,
                false,
            );
        }

        // Close
        self.draw_button(pixmap, bar.close, ui.hover == Hover::Close, theme);
        let close_scale = (bar.close.w / 30.0).clamp(0.6, 1.0);
        let width = self.text.width("✕", 16.0 * close_scale, false);
        let (_, cy) = bar.close.center();
        self.text.draw(
            pixmap,
            "✕",
            bar.close.x + (bar.close.w - width) / 2.0,
            cy + 5.5 * close_scale,
            16.0 * close_scale,
            theme.on_surface.with_alpha(0.9),
            None,
            false,
        );
    }

    fn draw_button(&self, pixmap: &mut Pixmap, rect: Rect, hovered: bool, theme: &Theme) {
        if hovered {
            fill_circle(
                pixmap,
                rect.x + rect.w / 2.0,
                rect.y + rect.h / 2.0,
                rect.w.min(rect.h) / 2.0,
                theme.on_surface.with_alpha(0.12),
            );
        }
    }

    fn draw_grid_icon(&self, pixmap: &mut Pixmap, button: Rect, grid: bool, theme: &Theme) {
        let color = if grid {
            theme.primary
        } else {
            theme.on_surface.with_alpha(0.85)
        };
        let x = button.x + (button.w - 18.0) / 2.0;
        let y = button.y + (button.h - 18.0) / 2.0;

        if grid {
            for index in 0..4 {
                let bx = x + (index % 2) as f32 * 10.0;
                let by = y + (index / 2) as f32 * 10.0;
                fill_round(
                    pixmap,
                    Rect {
                        x: bx,
                        y: by,
                        w: 8.0,
                        h: 8.0,
                    },
                    2.0,
                    color,
                );
            }
        } else {
            for index in 0..3 {
                fill_round(
                    pixmap,
                    Rect {
                        x: x + 1.0,
                        y: y + 1.0 + index as f32 * 5.5,
                        w: 16.0,
                        h: 2.5,
                    },
                    1.25,
                    color,
                );
            }
        }
    }

    fn draw_carousel(
        &mut self,
        pixmap: &mut Pixmap,
        frame: &Frame,
        ui: &UiState,
        scene: &Scene,
    ) {
        let cards = ui.visible_carousel();
        let mut keep = HashSet::new();
        for (index, delta) in cards.iter().rev() {
            self.draw_card(pixmap, frame, ui, scene, *index, *delta, &mut keep);
        }
        self.cards.retain(|key, _| keep.contains(key));
    }

    fn draw_card(
        &mut self,
        pixmap: &mut Pixmap,
        frame: &Frame,
        ui: &UiState,
        scene: &Scene,
        index: usize,
        delta: i32,
        keep: &mut HashSet<CardKey>,
    ) {
        let Some(&item_index) = ui.filtered.get(index) else {
            return;
        };
        let item = &ui.all[item_index];
        let x = scene
            .card_x
            .and_then(|positions| positions.get(&item.path).copied())
            .unwrap_or_else(|| frame.carousel.card_x(delta));
        let rect = frame.carousel.card_rect_at(delta, x);
        let current = delta == 0;
        let image = if current {
            scene.current_image.or_else(|| scene.thumbs.get(&item.path))
        } else {
            scene.thumbs.get(&item.path)
        };
        let hovered = !current && ui.hover == Hover::Card(index);

        let key = CardKey {
            path: item.path.clone(),
            current,
            has_image: image.is_some(),
            hires: current && scene.current_image.is_some(),
            w: rect.w.round().max(1.0) as u32,
            h: rect.h.round().max(1.0) as u32,
        };
        keep.insert(key.clone());

        self.ensure_card(
            key.clone(),
            image,
            rect.w,
            rect.h,
            current,
            frame.carousel.skew,
            ui.theme.surface_variant,
        );

        if let Some(card) = self.cards.get(&key) {
            blit_card(
                pixmap,
                card,
                rect.x.round() as i32,
                rect.y.round() as i32,
            );
        }

        if !current {
            let light = ui.theme.mode == "light";
            let alpha = if hovered {
                if light { 18 } else { 24 }
            } else if light {
                70
            } else {
                85
            };
            let path = card_path(&rect, frame.carousel.skew, 16.0);
            fill_path_color(pixmap, &path, SkColor::from_rgba8(0, 0, 0, alpha));
        }

        if current {
            if ui.current.as_deref() == Some(item.path.as_path()) {
                self.draw_now_pill(pixmap, rect.right() - 12.0, rect.y + 12.0, &ui.theme);
            }
            self.draw_card_name(pixmap, item, rect, &ui.theme);
        }
    }

    fn draw_now_pill(&self, pixmap: &mut Pixmap, right: f32, y: f32, theme: &Theme) {
        let label = "Now";
        let width = self.text.width(label, 11.0, true) + 18.0;
        let rect = Rect {
            x: right - width,
            y,
            w: width,
            h: 22.0,
        };
        fill_round(pixmap, rect, 11.0, theme.primary.with_alpha(0.95));
        self.text.draw(
            pixmap,
            label,
            rect.x + 9.0,
            rect.y + 15.5,
            11.0,
            theme.on_primary,
            None,
            true,
        );
    }

    fn draw_card_name(&self, pixmap: &mut Pixmap, item: &Item, rect: Rect, theme: &Theme) {
        let max_width = (rect.w - 100.0).max(80.0);
        let label = elide_middle(&self.text, &item.name, max_width - 28.0, 13.0, false);
        let width = (self.text.width(&label, 13.0, false) + 28.0).min(max_width);
        let pill = Rect {
            x: rect.x + (rect.w - width) / 2.0,
            y: rect.bottom() - 18.0 - 28.0,
            w: width,
            h: 28.0,
        };
        fill_round(pixmap, pill, 14.0, theme.surface.with_alpha(0.86));
        let text_width = self.text.width(&label, 13.0, false);
        self.text.draw(
            pixmap,
            &label,
            pill.x + (pill.w - text_width) / 2.0,
            pill.y + 19.0,
            13.0,
            theme.on_surface,
            Some(Clip {
                x0: pill.x + 8.0,
                y0: pill.y,
                x1: pill.right() - 8.0,
                y1: pill.bottom(),
            }),
            false,
        );
    }

    fn draw_grid(
        &mut self,
        pixmap: &mut Pixmap,
        frame: &Frame,
        ui: &UiState,
        thumbs: &HashMap<PathBuf, Pixmap>,
    ) {
        let grid = &frame.grid;
        let theme = &ui.theme;
        let mut keep_tiles = HashSet::new();
        for index in grid.visible_range(ui.filtered.len()) {
            let Some(&item_index) = ui.filtered.get(index) else {
                continue;
            };
            let item = &ui.all[item_index];
            let Some(tile) = grid.tile_rect(index) else {
                continue;
            };
            let selected = index == ui.selected;
            let hovered = ui.hover == Hover::Tile(index);
            let is_current = ui.current.as_deref() == Some(item.path.as_path());
            let thumb = thumbs.get(&item.path);
            let key = TileKey {
                path: item.path.clone(),
                w: tile.w.round().max(1.0) as u32,
                h: tile.h.round().max(1.0) as u32,
                has_image: thumb.is_some(),
                state: if selected { 2 } else if hovered { 1 } else { 0 },
                current: is_current,
            };
            keep_tiles.insert(key.clone());
            self.ensure_tile(
                key.clone(),
                thumb,
                tile.w,
                tile.h,
                &item.name,
                is_current,
                theme,
            );
            if let Some(tile_pixmap) = self.tiles.get(&key) {
                blit_card_clipped(
                    pixmap,
                    tile_pixmap,
                    tile.x.round() as i32,
                    tile.y.round() as i32,
                    Some(grid.rect),
                );
            }
        }
        self.tiles.retain(|key, _| keep_tiles.contains(key));
    }

    fn draw_empty(&self, pixmap: &mut Pixmap, frame: &Frame, ui: &UiState) {
        let filtering = ui.color_filter != 0 || !ui.query.trim().is_empty();
        let (title, detail) = if let Some(error) = &ui.scan_error {
            ("Could not read wallpapers", error.clone())
        } else if filtering {
            ("Nothing matches this filter", ui.wallpaper_dir.clone())
        } else {
            ("No wallpapers found", ui.wallpaper_dir.clone())
        };
        let title_width = self.text.width(title, 17.0, true);
        let title_y = frame.carousel.y + 70.0;
        self.text.draw(
            pixmap,
            title,
            (frame.width - title_width) / 2.0,
            title_y + 18.0,
            17.0,
            ui.theme.on_surface,
            None,
            true,
        );

        let detail_label = elide_middle(&self.text, &detail, frame.width - 120.0, 12.0, false);
        let detail_width = self.text.width(&detail_label, 12.0, false);
        self.text.draw(
            pixmap,
            &detail_label,
            (frame.width - detail_width) / 2.0,
            title_y + 48.0,
            12.0,
            ui.theme.on_surface_variant.with_alpha(0.85),
            None,
            false,
        );

        let hovered = ui.hover == Hover::Retry;
        fill_round(
            pixmap,
            frame.retry,
            17.0,
            if hovered {
                ui.theme.primary.with_alpha(0.25)
            } else {
                ui.theme.on_surface.with_alpha(0.08)
            },
        );
        if let Some(rect) = SkRect::from_xywh(
            frame.retry.x + 0.5,
            frame.retry.y + 0.5,
            (frame.retry.w - 1.0).max(1.0),
            (frame.retry.h - 1.0).max(1.0),
        ) {
            let border = round_rect(rect.x(), rect.y(), rect.width(), rect.height(), 16.5);
            stroke_path(pixmap, &border, ui.theme.primary.with_alpha(0.55), 1.0);
        }
        let label = if filtering { "Reset" } else { "Retry" };
        let width = self.text.width(label, 12.0, true);
        self.text.draw(
            pixmap,
            label,
            frame.retry.x + (frame.retry.w - width) / 2.0,
            frame.retry.y + 22.0,
            12.0,
            ui.theme.primary,
            None,
            true,
        );
    }

    fn draw_hint(&self, pixmap: &mut Pixmap, ui: &UiState) {
        let width = pixmap.width() as f32;
        let height = pixmap.height() as f32;
        if width < 720.0 {
            return;
        }
        let label = if ui.loading {
            "Loading previews…".to_string()
        } else {
            format!(
                "{} / {} · ←/→ select · Enter apply · / search · G grid · R random · Esc close",
                ui.selected + 1,
                ui.filtered.len()
            )
        };
        let text_width = self.text.width(&label, 12.0, false);
        let spinner_w = if ui.loading { 22.0 } else { 0.0 };
        let rect = Rect {
            x: (width - (text_width + spinner_w + 28.0)) / 2.0,
            y: height - 40.0,
            w: text_width + spinner_w + 28.0,
            h: 24.0,
        };
        fill_round(pixmap, rect, 12.0, ui.theme.surface.with_alpha(0.82));
        if ui.loading {
            let millis = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_millis() as f32)
                .unwrap_or(0.0);
            let phase = (millis / 280.0) % 3.0;
            let cy = rect.y + rect.h / 2.0;
            for dot in 0..3 {
                let distance = (phase - dot as f32).abs();
                let alpha = (1.0 - distance.min(1.0) * 0.65) * 0.9;
                fill_circle(
                    pixmap,
                    rect.x + 15.0 + dot as f32 * 6.0,
                    cy,
                    2.2,
                    ui.theme.on_surface_variant.with_alpha(alpha),
                );
            }
        }
        self.text.draw(
            pixmap,
            &label,
            rect.x + 14.0 + spinner_w,
            rect.y + 16.0,
            12.0,
            ui.theme.on_surface_variant.with_alpha(0.95),
            Some(Clip {
                x0: rect.x + 8.0,
                y0: rect.y,
                x1: rect.right() - 8.0,
                y1: rect.bottom(),
            }),
            false,
        );
    }

    fn draw_tooltip(&self, pixmap: &mut Pixmap, frame: &Frame, ui: &UiState) {
        let label = match ui.hover {
            Hover::GridButton => "Toggle grid (G)",
            Hover::Refresh => "Rescan wallpapers",
            Hover::Random => "Random wallpaper preview (R)",
            Hover::Theme => "Switch light/dark theme",
            Hover::Search => "Search (/)",
            Hover::SearchClear => "Clear search",
            Hover::Close => "Close (Esc)",
            Hover::Label => "Reset colour filter",
            Hover::Dot(_) => "Filter by colour",
            _ => return,
        };
        let text_width = self.text.width(label, 11.0, false);
        let rect = Rect {
            x: (frame.width - (text_width + 20.0)) / 2.0,
            y: frame.bar.rect.bottom() + 6.0,
            w: text_width + 20.0,
            h: 22.0,
        };
        fill_round(pixmap, rect, 11.0, ui.theme.surface.with_alpha(0.96));
        self.text.draw(
            pixmap,
            label,
            rect.x + 10.0,
            rect.y + 15.0,
            11.0,
            ui.theme.on_surface,
            None,
            false,
        );
    }

    fn draw_toast(&self, pixmap: &mut Pixmap, width: u32, height: u32, message: &str, theme: &Theme) {
        let max_text = (width as f32 - 160.0).max(20.0);
        let text = elide_middle(&self.text, message, max_text, 12.0, false);
        let text_width = self.text.width(&text, 12.0, false);
        let box_w = (text_width + 40.0).min((width as f32 - 80.0).max(40.0));
        let rect = Rect {
            x: (width as f32 - box_w) / 2.0,
            y: (height as f32 - 80.0).max(8.0),
            w: box_w,
            h: 40.0,
        };
        fill_round(pixmap, rect, 12.0, theme.surface.with_alpha(0.96));
        if let Some(sk) = SkRect::from_xywh(rect.x, rect.y, rect.w, rect.h) {
            let stroke = PathBuilder::from_rect(sk);
            stroke_path(pixmap, &stroke, theme.error.with_alpha(0.65), 1.0);
        }
        let clip = Clip {
            x0: rect.x + 10.0,
            y0: rect.y,
            x1: rect.right() - 10.0,
            y1: rect.bottom(),
        };
        let x = (rect.x + (rect.w - text_width) / 2.0).max(clip.x0);
        self.text.draw(
            pixmap,
            &text,
            x,
            rect.y + 25.0,
            12.0,
            theme.error,
            Some(clip),
            false,
        );
    }
}

fn category_color(index: usize, theme: &Theme) -> Color {
    match index {
        0 => theme.on_surface_variant,
        9 => theme.outline,
        _ => CATEGORIES[index % CATEGORIES.len()].color,
    }
}

fn build_card(
    image: Option<&Pixmap>,
    width: f32,
    height: f32,
    _current: bool,
    skew: f32,
    placeholder: Color,
) -> Option<Pixmap> {
    let scaled_w = width.round().max(1.0) as u32;
    let scaled_h = height.round().max(1.0) as u32;
    if scaled_w > 8192 || scaled_h > 8192 {
        return None;
    }
    let mut pixmap = Pixmap::new(scaled_w, scaled_h)?;
    let rect = Rect {
        x: 0.0,
        y: 0.0,
        w: scaled_w as f32,
        h: scaled_h as f32,
    };
    let path = card_path(&rect, skew, 16.0);

    match image {
        Some(image) => draw_cover(&mut pixmap, image, rect, Some(&path), None),
        None => fill_path_color(&mut pixmap, &path, placeholder.to_skia()),
    }

    Some(pixmap)
}

fn blit_card(target: &mut Pixmap, source: &Pixmap, x: i32, y: i32) {
    blit_card_clipped(target, source, x, y, None);
}

fn blit_card_clipped(
    target: &mut Pixmap,
    source: &Pixmap,
    x: i32,
    y: i32,
    clip: Option<Rect>,
) {
    let source_w = source.width() as i32;
    let source_h = source.height() as i32;
    let target_w = target.width() as i32;
    let target_h = target.height() as i32;

    let mut x0 = x.max(0);
    let mut y0 = y.max(0);
    let mut x1 = (x + source_w).min(target_w);
    let mut y1 = (y + source_h).min(target_h);
    if let Some(clip) = clip {
        x0 = x0.max(clip.x.floor() as i32);
        y0 = y0.max(clip.y.floor() as i32);
        x1 = x1.min(clip.right().ceil() as i32);
        y1 = y1.min(clip.bottom().ceil() as i32);
    }
    if x1 <= x0 || y1 <= y0 {
        return;
    }

    let src = source.data();
    let dst = target.data_mut();
    let row_len = (x1 - x0) as usize * 4;

    for row in y0..y1 {
        let src_start = (((row - y) * source_w + (x0 - x)) * 4) as usize;
        let dst_start = ((row * target_w + x0) * 4) as usize;
        let source_row = &src[src_start..src_start + row_len];
        let target_row = &mut dst[dst_start..dst_start + row_len];

        for (source_pixel, target_pixel) in source_row
            .chunks_exact(4)
            .zip(target_row.chunks_exact_mut(4))
        {
            let alpha = source_pixel[3] as u32;
            if alpha == 255 {
                target_pixel.copy_from_slice(source_pixel);
            } else if alpha != 0 {
                let inverse = 255 - alpha;
                for channel in 0..3 {
                    target_pixel[channel] = source_pixel[channel]
                        + ((target_pixel[channel] as u32 * inverse + 127) / 255) as u8;
                }
                target_pixel[3] = alpha as u8
                    + ((target_pixel[3] as u32 * inverse + 127) / 255) as u8;
            }
        }
    }
}

fn copy_opaque(target: &mut Pixmap, source: &Pixmap) {
    if target.width() == source.width() && target.height() == source.height() {
        target.data_mut().copy_from_slice(source.data());
        return;
    }

    target.draw_pixmap(
        0,
        0,
        source.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
}

fn blend_opaque(target: &mut Pixmap, source: &Pixmap, progress: f32) {
    if target.width() != source.width() || target.height() != source.height() {
        return;
    }

    let weight = (progress.clamp(0.0, 1.0) * 255.0).round() as u32;
    let inverse = 255 - weight;
    let dst = target.data_mut();
    let src = source.data();

    for index in (0..dst.len()).step_by(4) {
        for channel in 0..4 {
            let blended = (src[index + channel] as u32 * weight
                + dst[index + channel] as u32 * inverse
                + 127)
                / 255;
            dst[index + channel] = blended as u8;
        }
    }
}

fn feather_edges(pixmap: &mut Pixmap) {
    let width = pixmap.width() as i32;
    let height = pixmap.height() as i32;
    if width < 3 || height < 3 {
        return;
    }
    let w = width as usize;
    let h = height as usize;
    let alpha: Vec<u8> = pixmap.data().chunks_exact(4).map(|pixel| pixel[3]).collect();
    if !alpha.iter().any(|&value| value > 0 && value < 255) {
        return;
    }
    let mut mark = vec![false; w * h];
    for y in 0..height {
        for x in 0..width {
            let a = alpha[y as usize * w + x as usize];
            if a == 0 || a == 255 {
                continue;
            }
            for dy in -1..=1 {
                let ny = (y + dy).clamp(0, height - 1);
                for dx in -1..=1 {
                    let nx = (x + dx).clamp(0, width - 1);
                    mark[ny as usize * w + nx as usize] = true;
                }
            }
        }
    }
    let mut updates: Vec<(usize, [u8; 4])> = Vec::new();
    {
        let data = pixmap.data();
        for y in 0..height {
            for x in 0..width {
                if !mark[y as usize * w + x as usize] {
                    continue;
                }
                let mut sums = [0u32; 4];
                let mut total = 0u32;
                for dy in -1..=1 {
                    let ny = (y + dy).clamp(0, height - 1);
                    for dx in -1..=1 {
                        let nx = (x + dx).clamp(0, width - 1);
                        let index = (ny as usize * w + nx as usize) * 4;
                        let weight = (if dx == 0 { 2 } else { 1 }) * (if dy == 0 { 2 } else { 1 });
                        for channel in 0..4 {
                            sums[channel] += u32::from(data[index + channel]) * weight;
                        }
                        total += weight;
                    }
                }
                let mut pixel = [0u8; 4];
                for channel in 0..4 {
                    pixel[channel] = (sums[channel] / total) as u8;
                }
                updates.push(((y as usize * w + x as usize) * 4, pixel));
            }
        }
    }
    let data = pixmap.data_mut();
    for (offset, pixel) in updates {
        data[offset..offset + 4].copy_from_slice(&pixel);
    }
}

fn draw_cover(
    pixmap: &mut Pixmap,
    image: &Pixmap,
    rect: Rect,
    clip: Option<&Path>,
    mask: Option<&Mask>,
) {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }

    let scale_x = rect.w / image.width() as f32;
    let scale_y = rect.h / image.height() as f32;
    let scale = scale_x.max(scale_y);
    let draw_w = image.width() as f32 * scale;
    let draw_h = image.height() as f32 * scale;
    let x = rect.x + (rect.w - draw_w) / 2.0;
    let y = rect.y + (rect.h - draw_h) / 2.0;

    let mut paint = Paint::default();
    paint.shader = Pattern::new(
        image.as_ref(),
        SpreadMode::Pad,
        FilterQuality::Bilinear,
        1.0,
        Transform::from_row(scale, 0.0, 0.0, scale, x, y),
    );
    paint.anti_alias = true;

    match clip {
        Some(path) => {
            pixmap.fill_path(path, &paint, FillRule::Winding, Transform::identity(), mask);
        }
        None => {
            if let Some(target) = SkRect::from_xywh(rect.x, rect.y, rect.w, rect.h) {
                pixmap.fill_rect(target, &paint, Transform::identity(), mask);
            }
        }
    }
}

pub fn round_rect(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Path {
    let w = if w.is_finite() && w > 0.0 { w } else { 1.0 };
    let h = if h.is_finite() && h > 0.0 { h } else { 1.0 };
    let radius = if radius.is_finite() {
        radius.max(0.0).min(w / 2.0).min(h / 2.0)
    } else {
        0.0
    };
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

pub fn card_path(rect: &Rect, skew: f32, radius: f32) -> Path {
    let w = if rect.w.is_finite() && rect.w > 0.0 { rect.w } else { 1.0 };
    let h = if rect.h.is_finite() && rect.h > 0.0 { rect.h } else { 1.0 };
    let sk = if skew.is_finite() { skew.abs().min(w - 1.0).max(0.0) } else { 0.0 };
    let radius = if radius.is_finite() { radius.max(0.0) } else { 0.0 };

    let (top_left, top_right, bot_right, bot_left) = if skew >= 0.0 {
        (sk, w, w - sk, 0.0)
    } else {
        (0.0, w - sk, w, sk)
    };

    let slant_sx = bot_left - top_left;
    let slant_len = (slant_sx * slant_sx + h * h).sqrt().max(0.001);
    let flat_w = (top_right - top_left).max(0.001);
    let rc_max = (flat_w / 2.0 - 1.0).min(slant_len / 2.0 - 1.0).max(0.0);
    let r = radius.min(rc_max).max(0.0);
    let slf = slant_sx / slant_len;
    let hf = h / slant_len;

    let tl_in = (top_left + r * slf, r * hf);
    let tl_out = (top_left + r, 0.0);
    let tr_in = (top_right - r, 0.0);
    let tr_out = (top_right + r * slf, r * hf);
    let br_in = (bot_right - r * slf, h - r * hf);
    let br_out = (bot_right - r, h);
    let bl_in = (bot_left + r, h);
    let bl_out = (bot_left - r * slf, h - r * hf);

    let x = rect.x;
    let y = rect.y;

    let mut builder = PathBuilder::new();
    builder.move_to(x + tl_out.0, y + tl_out.1);
    builder.line_to(x + tr_in.0, y + tr_in.1);
    builder.quad_to(x + top_right, y, x + tr_out.0, y + tr_out.1);
    builder.line_to(x + br_in.0, y + br_in.1);
    builder.quad_to(x + bot_right, y + h, x + br_out.0, y + br_out.1);
    builder.line_to(x + bl_in.0, y + bl_in.1);
    builder.quad_to(x + bot_left, y + h, x + bl_out.0, y + bl_out.1);
    builder.line_to(x + tl_in.0, y + tl_in.1);
    builder.quad_to(x + top_left, y, x + tl_out.0, y + tl_out.1);
    builder.close();
    builder.finish().expect("non-empty card path")
}

pub fn fill_round(pixmap: &mut Pixmap, rect: Rect, radius: f32, color: Color) {
    let path = round_rect(rect.x, rect.y, rect.w, rect.h, radius);
    fill_path_color(pixmap, &path, color.to_skia());
}

pub fn fill_circle(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    radius: f32,
    color: impl Into<SkColor>,
) {
    if let Some(path) = PathBuilder::from_circle(cx, cy, radius) {
        fill_path_color(pixmap, &path, color.into());
    }
}

pub fn fill_path_color(pixmap: &mut Pixmap, path: &Path, color: SkColor) {
    fill_path_color_masked(pixmap, path, color, None);
}

fn fill_rect_color(pixmap: &mut Pixmap, rect: Rect, color: Color) {
    let mut paint = Paint::default();
    paint.set_color(color.to_skia());
    if let Some(target) = SkRect::from_xywh(rect.x, rect.y, rect.w, rect.h) {
        pixmap.fill_rect(target, &paint, Transform::identity(), None);
    }
}

fn fill_path_color_masked(pixmap: &mut Pixmap, path: &Path, color: SkColor, mask: Option<&Mask>) {
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    pixmap.fill_path(path, &paint, FillRule::Winding, Transform::identity(), mask);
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

fn elide_middle_with<F>(value: &str, max_width: f32, measure: F) -> String
where
    F: Fn(&str) -> f32,
{
    if max_width <= 0.0 || value.is_empty() {
        return String::new();
    }
    if measure(value) <= max_width {
        return value.to_string();
    }
    let ellipsis_width = measure("…");
    if ellipsis_width > max_width {
        return "…".to_string();
    }
    let chars: Vec<char> = value.chars().collect();
    let len = chars.len();
    if len <= 1 {
        return "…".to_string();
    }
    let candidate = |keep: usize| -> String {
        let keep = keep.min(len);
        let left_count = (keep + 1) / 2;
        let right_count = keep - left_count;
        let mut out: String = chars[..left_count].iter().collect();
        out.push('…');
        if right_count > 0 {
            out.extend(chars[len - right_count..].iter());
        }
        out
    };
    // Width grows monotonically with the number of kept characters.
    let mut low = 0usize;
    let mut high = len;
    while low < high {
        let mid = (low + high + 1) / 2;
        if measure(&candidate(mid)) <= max_width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    if low == 0 {
        "…".to_string()
    } else {
        candidate(low)
    }
}

fn elide_middle(
    text: &TextRenderer,
    value: &str,
    max_width: f32,
    size: f32,
    bold: bool,
) -> String {
    elide_middle_with(value, max_width, |candidate| text.width(candidate, size, bold))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elide_terminates_on_narrow_widths() {
        let measure = |s: &str| s.chars().count() as f32 * 10.0;
        assert_eq!(elide_middle_with("abcdefghijklmnopqrstuvwxyz", 5.0, measure), "…");
        assert_eq!(elide_middle_with("abcdefghijklmnopqrstuvwxyz", -10.0, measure), "");
        assert_eq!(elide_middle_with("abcdefghijklmnopqrstuvwxyz", 0.0, measure), "");
        let out = elide_middle_with("abcdefghijklmnopqrstuvwxyz", 100.0, measure);
        assert!(measure(&out) <= 100.0);
        assert!(out.starts_with('a'));
        assert!(out.ends_with('z'));
        assert!(out.contains('…'));
    }

    #[test]
    fn elide_short_value_fits() {
        let measure = |s: &str| s.chars().count() as f32 * 10.0;
        assert_eq!(elide_middle_with("cat", 50.0, measure), "cat");
    }
}
