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

const CARD_SCALE: f32 = 1.0;

pub struct Renderer {
    pub text: TextRenderer,
    cards: HashMap<CardKey, Pixmap>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct CardKey {
    path: PathBuf,
    current: bool,
    hovered: bool,
    has_image: bool,
    hires: bool,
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
        }
    }

    pub fn clear_cache(&mut self) {
        self.cards.clear();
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
            if delta != 0 {
                continue;
            }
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
            let key = CardKey {
                path: item.path.clone(),
                current,
                hovered: false,
                has_image: image.is_some(),
                hires: current && current_image.is_some(),
            };
            let width = if current {
                frame.carousel.current_w
            } else {
                frame.carousel.slice_w
            };
            self.ensure_card(
                key,
                image,
                width,
                frame.carousel.height,
                current,
                false,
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
        hovered: bool,
        skew: f32,
        placeholder: Color,
    ) {
        if self.cards.contains_key(&key) {
            return;
        }

        let started = std::time::Instant::now();
        let built = build_card(image, width, height, current, hovered, skew, placeholder);
        let after_card = started.elapsed();
        let card = if CARD_SCALE > 1.0 {
            downsample_2x(&built)
        } else {
            built
        };
        self.cards.insert(key.clone(), card);
        if let Some(card) = self.cards.get_mut(&key) {
            feather_edges(card);
        }
        if current && std::env::var_os("WP_TRACE").is_some() {
            eprintln!(
                "card current: build {:.1} feather {:.1} total {:.1} ms",
                after_card.as_secs_f64() * 1000.0,
                (started.elapsed() - after_card).as_secs_f64() * 1000.0,
                started.elapsed().as_secs_f64() * 1000.0
            );
        }
    }

    pub fn render(&mut self, width: u32, height: u32, ui: &UiState, scene: &Scene) -> Pixmap {
        let trace = std::env::var_os("WP_TRACE").is_some();
        let started = std::time::Instant::now();
        let mut pixmap = Pixmap::new(width, height).expect("valid surface size");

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

        match ui.view {
            ViewMode::Carousel => self.draw_carousel(&mut pixmap, &frame, ui, scene),
            ViewMode::Grid => self.draw_grid(&mut pixmap, &frame, ui, scene.thumbs),
        }

        if ui.filtered.is_empty() {
            self.draw_empty(&mut pixmap, &frame, ui);
        }

        if let Some(message) = &ui.message {
            self.draw_toast(&mut pixmap, width, height, message);
        }
        if trace {
            eprintln!(
                "render: bg {:.1} bar {:.1} total {:.1} ms",
                after_bg.as_secs_f64() * 1000.0,
                (after_bar - after_bg).as_secs_f64() * 1000.0,
                started.elapsed().as_secs_f64() * 1000.0
            );
        }

        pixmap
    }

    pub fn build_background(
        thumb: Option<&Pixmap>,
        width: u32,
        height: u32,
        theme: &Theme,
    ) -> Pixmap {
        let mut pixmap = Pixmap::new(width, height).expect("valid surface size");

        match thumb {
            Some(thumb) => draw_cover(
                &mut pixmap,
                thumb,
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

        fill_rect_color(
            &mut pixmap,
            Rect {
                x: 0.0,
                y: 0.0,
                w: width as f32,
                h: height as f32,
            },
            Color::new(0, 0, 0, 77),
        );

        let stops = vec![
            GradientStop::new(0.0, SkColor::from_rgba8(0, 0, 0, 13)),
            GradientStop::new(1.0, SkColor::from_rgba8(0, 0, 0, 89)),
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

        pixmap
    }

    fn draw_bar(&self, pixmap: &mut Pixmap, frame: &Frame, ui: &UiState) {
        let theme = &ui.theme;
        let bar = &frame.bar;
        fill_round(pixmap, bar.rect, 23.0, theme.surface.with_alpha(0.88));

        for separator in bar.separators {
            fill_round(
                pixmap,
                separator,
                0.5,
                Color::new(255, 255, 255, 26),
            );
        }

        // Active colour label
        let active = &CATEGORIES[ui.color_filter.min(CATEGORIES.len() - 1)];
        let hovered = match ui.hover {
            Hover::Dot(index) => CATEGORIES.get(index),
            _ => None,
        };
        let label_category = hovered.unwrap_or(active);
        let label_text = label_category.name;
        let label_width = self.text.width(label_text, 13.0, false);
        let total = 10.0 + 6.0 + label_width;
        let start = bar.label.x + (bar.label.w - total) / 2.0;
        let center_y = bar.label.y + bar.label.h / 2.0;
        fill_circle(
            pixmap,
            start + 5.0,
            center_y,
            5.0,
            label_category.color,
        );
        self.text.draw(
            pixmap,
            label_text,
            start + 16.0,
            center_y + 4.7,
            13.0,
            theme.on_surface,
            None,
            false,
        );

        self.draw_button(pixmap, bar.grid_button, ui.hover == Hover::GridButton);
        self.draw_grid_icon(pixmap, bar.grid_button, ui.view == ViewMode::Grid, theme);

        for (rect, hovered, glyph) in [
            (bar.refresh, Hover::Refresh, "⟳"),
            (bar.random, Hover::Random, "⇄"),
        ] {
            self.draw_button(pixmap, rect, ui.hover == hovered);
            let width = self.text.width(glyph, 18.0, false);
            let (_, cy) = rect.center();
            self.text.draw(
                pixmap,
                glyph,
                rect.x + (rect.w - width) / 2.0,
                cy + 6.0,
                18.0,
                theme.on_surface.with_alpha(0.85),
                None,
                false,
            );
        }

        // Theme chip
        fill_round(
            pixmap,
            bar.theme,
            14.0,
            Color::new(255, 255, 255, 20),
        );
        let theme_label = if theme.mode == "light" { "Light" } else { "Dark" };
        let theme_width = self.text.width(theme_label, 12.0, false);
        let total = 8.0 + 5.0 + theme_width;
        let start = bar.theme.x + (bar.theme.w - total) / 2.0;
        let center_y = bar.theme.y + bar.theme.h / 2.0;
        let theme_dot = if theme.mode == "light" {
            Color::new(255, 183, 77, 255)
        } else {
            theme.primary
        };
        fill_circle(pixmap, start + 4.0, center_y, 4.0, theme_dot);
        self.text.draw(
            pixmap,
            theme_label,
            start + 13.0,
            center_y + 4.3,
            12.0,
            theme.on_surface,
            None,
            false,
        );

        // Colour dots
        for (index, slot) in bar.dots.iter().enumerate() {
            let category = &CATEGORIES[index];
            let selected = index == ui.color_filter;
            let hovered = ui.hover == Hover::Dot(index);
            let radius = if selected {
                8.85
            } else if hovered {
                8.4
            } else {
                7.5
            };
            let (cx, cy) = slot.center();
            fill_circle(pixmap, cx, cy, radius, category.color);
        }

        // Search
        fill_round(
            pixmap,
            bar.search,
            14.0,
            Color::new(255, 255, 255, 20),
        );
        let icon_x = bar.search.x + 17.0;
        let icon_y = bar.search.y + bar.search.h / 2.0;
        if let Some(path) = PathBuilder::from_circle(icon_x, icon_y, 6.0) {
            stroke_path(pixmap, &path, theme.on_surface.with_alpha(0.55), 1.5);
        }
        let mut handle = PathBuilder::new();
        handle.move_to(icon_x + 4.4, icon_y + 4.4);
        handle.line_to(icon_x + 8.6, icon_y + 8.6);
        if let Some(handle) = handle.finish() {
            stroke_path(pixmap, &handle, theme.on_surface.with_alpha(0.55), 1.5);
        }

        let text_x = bar.search.x + 32.0;
        let baseline = bar.search.y + bar.search.h / 2.0 + 5.0;
        let clip = Clip {
            x0: text_x,
            y0: bar.search.y,
            x1: bar.search.right() - 10.0,
            y1: bar.search.bottom(),
        };
        if ui.query.is_empty() {
            self.text.draw(
                pixmap,
                "Search",
                text_x,
                baseline,
                14.0,
                theme.on_surface.with_alpha(0.42),
                Some(clip),
                false,
            );
        } else {
            self.text.draw(
                pixmap,
                ui.query.as_str(),
                text_x,
                baseline,
                14.0,
                theme.on_surface,
                Some(clip),
                false,
            );
        }

        if ui.focus == crate::ui::Focus::Search {
            let prefix: String = ui.query.chars().take(ui.caret).collect();
            let width = self.text.width(&prefix, 14.0, false);
            let caret_x = text_x + width + 2.0;
            if caret_x < clip.x1 {
                let mut caret = PathBuilder::new();
                caret.move_to(caret_x, bar.search.y + 6.0);
                caret.line_to(caret_x, bar.search.bottom() - 6.0);
                if let Some(caret) = caret.finish() {
                    stroke_path(pixmap, &caret, theme.primary, 1.5);
                }
            }
        }

        // Close
        self.draw_button(pixmap, bar.close, ui.hover == Hover::Close);
        let width = self.text.width("✕", 16.0, false);
        let (_, cy) = bar.close.center();
        self.text.draw(
            pixmap,
            "✕",
            bar.close.x + (bar.close.w - width) / 2.0,
            cy + 5.5,
            16.0,
            theme.on_surface.with_alpha(0.85),
            None,
            false,
        );
    }

    fn draw_button(&self, pixmap: &mut Pixmap, rect: Rect, hovered: bool) {
        if hovered {
            fill_circle(
                pixmap,
                rect.x + rect.w / 2.0,
                rect.y + rect.h / 2.0,
                rect.w.min(rect.h) / 2.0,
                Color::new(255, 255, 255, 26),
            );
        }
    }

    fn draw_grid_icon(&self, pixmap: &mut Pixmap, button: Rect, grid: bool, theme: &Theme) {
        let color = if grid {
            theme.primary
        } else {
            theme.on_surface.with_alpha(0.85)
        };
        let x = button.x + (button.w - 22.0) / 2.0;
        let y = button.y + (button.h - 22.0) / 2.0;

        if grid {
            for index in 0..4 {
                let bx = x + 1.0 + (index % 2) as f32 * 12.0;
                let by = y + 1.0 + (index / 2) as f32 * 12.0;
                fill_round(
                    pixmap,
                    Rect {
                        x: bx,
                        y: by,
                        w: 9.0,
                        h: 9.0,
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
                        y: y + 2.0 + index as f32 * 6.0,
                        w: 20.0,
                        h: 3.0,
                    },
                    1.5,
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
            hovered,
            has_image: image.is_some(),
            hires: current && scene.current_image.is_some(),
        };
        keep.insert(key.clone());

        self.ensure_card(
            key.clone(),
            image,
            rect.w,
            rect.h,
            current,
            hovered,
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

        if current {
            if ui.current.as_deref() == Some(item.path.as_path()) {
                let badge = Rect {
                    x: rect.right() - 42.0,
                    y: rect.y + 16.0,
                    w: 26.0,
                    h: 26.0,
                };
                fill_circle(
                    pixmap,
                    badge.x + 13.0,
                    badge.y + 13.0,
                    13.0,
                    SkColor::from_rgba8(0, 0, 0, 153),
                );
                let width = self.text.width("★", 14.0, false);
                self.text.draw(
                    pixmap,
                    "★",
                    badge.x + (badge.w - width) / 2.0,
                    badge.y + 18.0,
                    14.0,
                    ui.theme.primary,
                    None,
                    false,
                );
            }

            self.draw_card_name(pixmap, item, rect);
        }
    }

    fn draw_card_name(&self, pixmap: &mut Pixmap, item: &Item, rect: Rect) {
        let max_width = (rect.w - 100.0).max(80.0);
        let label = elide_middle(&self.text, &item.name, max_width - 28.0, 13.0, false);
        let width = (self.text.width(&label, 13.0, false) + 28.0).min(max_width);
        let pill = Rect {
            x: rect.x + (rect.w - width) / 2.0,
            y: rect.bottom() - 18.0 - 28.0,
            w: width,
            h: 28.0,
        };
        fill_round(pixmap, pill, 14.0, Color::new(0, 0, 0, 179));
        let text_width = self.text.width(&label, 13.0, false);
        self.text.draw(
            pixmap,
            &label,
            pill.x + (pill.w - text_width) / 2.0,
            pill.y + 19.0,
            13.0,
            Color::new(232, 255, 255, 255),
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
        &self,
        pixmap: &mut Pixmap,
        frame: &Frame,
        ui: &UiState,
        thumbs: &HashMap<PathBuf, Pixmap>,
    ) {
        let grid = &frame.grid;
        let mut mask = Mask::new(pixmap.width(), pixmap.height()).expect("valid mask");
        if let Some(path) = SkRect::from_xywh(grid.rect.x, grid.rect.y, grid.rect.w, grid.rect.h) {
            mask.fill_path(
                &PathBuilder::from_rect(path),
                FillRule::Winding,
                true,
                Transform::identity(),
            );
        }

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
            let path = round_rect(tile.x, tile.y, tile.w, tile.h, 12.0);

            match thumbs.get(&item.path) {
                Some(thumb) => draw_cover(pixmap, thumb, tile, Some(&path), Some(&mask)),
                None => fill_path_color_masked(
                    pixmap,
                    &path,
                    ui.theme.surface_variant.to_skia(),
                    Some(&mask),
                ),
            }

            let dim = if selected {
                0
            } else if hovered {
                17
            } else {
                51
            };
            if dim > 0 {
                fill_path_color_masked(
                    pixmap,
                    &path,
                    SkColor::from_rgba8(0, 0, 0, dim),
                    Some(&mask),
                );
            }

            if let Some(shader) = LinearGradient::new(
                tiny_skia::Point::from_xy(tile.x, tile.bottom() - 46.0),
                tiny_skia::Point::from_xy(tile.x, tile.bottom()),
                vec![
                    GradientStop::new(0.0, SkColor::from_rgba8(0, 0, 0, 0)),
                    GradientStop::new(1.0, SkColor::from_rgba8(0, 0, 0, 204)),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            ) {
                let mut paint = Paint::default();
                paint.shader = shader;
                paint.anti_alias = true;
                pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), Some(&mask));
            }

            let label = elide_middle(&self.text, &item.name, tile.w - 20.0, 12.0, false);
            self.text.draw(
                pixmap,
                &label,
                tile.x + 10.0,
                tile.bottom() - 9.0,
                12.0,
                Color::new(232, 255, 255, 255),
                Some(Clip {
                    x0: tile.x,
                    y0: tile.y,
                    x1: tile.right(),
                    y1: grid.rect.bottom().min(tile.bottom()),
                }),
                false,
            );
        }
    }

    fn draw_empty(&self, pixmap: &mut Pixmap, frame: &Frame, ui: &UiState) {
        let title = if ui.color_filter != 0 || !ui.query.is_empty() {
            "Nothing matches this filter"
        } else {
            "No wallpapers found"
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

        let path_text = crate::config::wallpaper_dir().display().to_string();
        let path_label = elide_middle(&self.text, &path_text, frame.width - 120.0, 12.0, false);
        let path_width = self.text.width(&path_label, 12.0, false);
        self.text.draw(
            pixmap,
            &path_label,
            (frame.width - path_width) / 2.0,
            title_y + 48.0,
            12.0,
            ui.theme.on_surface.with_alpha(0.6),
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
                Color::new(255, 255, 255, 26)
            },
        );
        let label = "Retry";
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

    fn draw_toast(&self, pixmap: &mut Pixmap, width: u32, height: u32, message: &str) {
        let text = elide_middle(&self.text, message, width as f32 - 160.0, 12.0, false);
        let text_width = self.text.width(&text, 12.0, false);
        let rect = Rect {
            x: (width as f32 - (text_width + 40.0).min(width as f32 - 120.0)) / 2.0,
            y: height as f32 - 40.0 - 40.0,
            w: (text_width + 40.0).min(width as f32 - 120.0),
            h: 40.0,
        };
        fill_round(pixmap, rect, 12.0, Color::new(42, 15, 20, 221));
        let stroke = PathBuilder::from_rect(
            SkRect::from_xywh(rect.x, rect.y, rect.w, rect.h).expect("toast rect"),
        );
        stroke_path(pixmap, &stroke, Color::new(255, 138, 128, 102), 1.0);
        self.text.draw(
            pixmap,
            &text,
            rect.x + 20.0,
            rect.y + 25.0,
            12.0,
            Color::new(255, 180, 171, 255),
            Some(Clip {
                x0: rect.x + 10.0,
                y0: rect.y,
                x1: rect.right() - 10.0,
                y1: rect.bottom(),
            }),
            false,
        );
    }
}

fn build_card(
    image: Option<&Pixmap>,
    width: f32,
    height: f32,
    current: bool,
    hovered: bool,
    skew: f32,
    placeholder: Color,
) -> Pixmap {
    let scaled_w = (width * CARD_SCALE).round().max(1.0) as u32;
    let scaled_h = (height * CARD_SCALE).round().max(1.0) as u32;
    let mut pixmap = Pixmap::new(scaled_w, scaled_h).expect("valid card size");
    let rect = Rect {
        x: 0.0,
        y: 0.0,
        w: scaled_w as f32,
        h: scaled_h as f32,
    };
    let path = card_path(&rect, skew * CARD_SCALE, 16.0 * CARD_SCALE);

    match image {
        Some(image) => draw_cover(&mut pixmap, image, rect, Some(&path), None),
        None => fill_path_color(&mut pixmap, &path, placeholder.to_skia()),
    }

    if !current {
        let alpha = if hovered { 24 } else { 85 };
        fill_path_color(&mut pixmap, &path, SkColor::from_rgba8(0, 0, 0, alpha));
    }

    pixmap
}

fn blit_card(target: &mut Pixmap, source: &Pixmap, x: i32, y: i32) {
    let source_w = source.width() as i32;
    let source_h = source.height() as i32;
    let target_w = target.width() as i32;
    let target_h = target.height() as i32;

    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + source_w).min(target_w);
    let y1 = (y + source_h).min(target_h);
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

fn downsample_2x(source: &Pixmap) -> Pixmap {
    let width = (source.width() / 2).max(1);
    let height = (source.height() / 2).max(1);
    let mut target = Pixmap::new(width, height).expect("valid downsampled size");
    let src = source.data();
    let src_width = source.width();
    let dst = target.data_mut();

    for y in 0..height {
        for x in 0..width {
            let mut sums = [0u32; 4];
            for dy in 0..2 {
                for dx in 0..2 {
                    let index = (((y * 2 + dy) * src_width + (x * 2 + dx)) * 4) as usize;
                    for channel in 0..4 {
                        sums[channel] += src[index + channel] as u32;
                    }
                }
            }
            let index = ((y * width + x) * 4) as usize;
            for channel in 0..4 {
                dst[index + channel] = (sums[channel] / 4) as u8;
            }
        }
    }

    target
}

fn feather_edges(pixmap: &mut Pixmap) {
    let width = pixmap.width() as i32;
    let height = pixmap.height() as i32;
    if width < 3 || height < 3 {
        return;
    }

    let source = pixmap.data().to_vec();
    let target = pixmap.data_mut();

    for y in 0..height {
        for x in 0..width {
            let index = ((y * width + x) * 4) as usize;
            let alpha = source[index + 3];

            let mut near_edge = alpha != 255;
            'neighbours: for dy in -1..=1 {
                for dx in -1..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let nx = (x + dx).clamp(0, width - 1);
                    let ny = (y + dy).clamp(0, height - 1);
                    let neighbour = ((ny * width + nx) * 4) as usize;
                    if source[neighbour + 3] != 255 {
                        near_edge = true;
                        break 'neighbours;
                    }
                }
            }

            if !near_edge {
                continue;
            }

            let mut sums = [0u32; 4];
            let mut total = 0u32;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let nx = (x + dx).clamp(0, width - 1);
                    let ny = (y + dy).clamp(0, height - 1);
                    let neighbour = ((ny * width + nx) * 4) as usize;
                    let weight = (if dx == 0 { 2 } else { 1 }) * (if dy == 0 { 2 } else { 1 });
                    for channel in 0..4 {
                        sums[channel] += source[neighbour + channel] as u32 * weight;
                    }
                    total += weight;
                }
            }

            for channel in 0..4 {
                target[index + channel] = (sums[channel] / total) as u8;
            }
        }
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

pub fn card_path(rect: &Rect, skew: f32, radius: f32) -> Path {
    let w = rect.w;
    let h = rect.h;
    let sk = skew.abs();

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

fn elide_middle(
    text: &TextRenderer,
    value: &str,
    max_width: f32,
    size: f32,
    bold: bool,
) -> String {
    if text.width(value, size, bold) <= max_width {
        return value.to_string();
    }

    let chars: Vec<char> = value.chars().collect();
    let mut left = 0;
    let mut right = chars.len();
    let mut result = String::new();

    while left < right {
        let keep_left = (left + 1) / 2;
        let keep_right = right / 2;
        let mut candidate: String = chars[..keep_left].iter().collect();
        candidate.push('…');
        candidate.extend(chars[right - keep_right..].iter());

        if text.width(&candidate, size, bold) <= max_width {
            result = candidate;
            break;
        }

        if keep_left >= keep_right {
            left = keep_left;
        } else {
            right -= keep_right;
        }
    }

    if result.is_empty() {
        "…".to_string()
    } else {
        result
    }
}
