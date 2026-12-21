#![allow(clippy::too_many_arguments)]

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use tiny_skia::{
    Color as SkColor, FillRule, FilterQuality, GradientStop, LinearGradient, Mask, Paint, Path,
    PathBuilder, Pattern, Pixmap, PixmapPaint, Rect as SkRect, SpreadMode, Stroke, Transform,
};

use crate::text::{Clip, TextRenderer};
use crate::theme::{CATEGORIES, Color, Theme};
use crate::ui::{Focus, Frame, Hover, Rect, UiState, ViewMode};
use crate::wallpapers::Item;

thread_local! {
    static RENDER_SCALE: Cell<f32> = const { Cell::new(1.0) };
    static RENDER_OFFSET: Cell<(f32, f32)> = const { Cell::new((0.0, 0.0)) };
}

pub fn current_scale() -> f32 {
    RENDER_SCALE.with(|cell| cell.get())
}

pub fn current_offset() -> (f32, f32) {
    RENDER_OFFSET.with(|cell| cell.get())
}

fn normalize_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale.clamp(0.5, 8.0)
    } else {
        1.0
    }
}

struct ScaleGuard {
    previous_scale: f32,
    previous_offset: (f32, f32),
}

impl ScaleGuard {
    fn new(scale: f32) -> Self {
        Self::with_offset(scale, 0.0, 0.0)
    }

    fn with_offset(scale: f32, ox: f32, oy: f32) -> Self {
        let previous_scale = RENDER_SCALE.with(|cell| cell.replace(normalize_scale(scale)));
        let previous_offset = RENDER_OFFSET.with(|cell| cell.replace((ox, oy)));
        Self {
            previous_scale,
            previous_offset,
        }
    }
}

impl Drop for ScaleGuard {
    fn drop(&mut self) {
        RENDER_SCALE.with(|cell| cell.set(self.previous_scale));
        RENDER_OFFSET.with(|cell| cell.set(self.previous_offset));
    }
}

fn paint_transform() -> Transform {
    let scale = current_scale();
    let (ox, oy) = current_offset();
    if (scale - 1.0).abs() < 0.000_1 && ox == 0.0 && oy == 0.0 {
        Transform::identity()
    } else {
        Transform::from_row(scale, 0.0, 0.0, scale, -ox * scale, -oy * scale)
    }
}

fn scale_key() -> u32 {
    (current_scale() * 1000.0).round() as u32
}

pub fn physical_size(width: u32, height: u32, scale: f32) -> (u32, u32) {
    let scale = normalize_scale(scale);
    (
        (width as f32 * scale).round().max(1.0) as u32,
        (height as f32 * scale).round().max(1.0) as u32,
    )
}

/// Logical UI zoom: layout uses a smaller logical canvas while the renderer
/// paints at `scale * UI_ZOOM`, so text/pills are 25% larger and still crisp.
pub const UI_ZOOM: f32 = 1.25;

pub fn render_canvas_size(width: u32, height: u32, scale: f32) -> (u32, u32) {
    let display_scale = normalize_scale(scale);
    let (ui_w, ui_h) = ui_canvas_size(width, height, display_scale);
    let total = normalize_scale(display_scale * UI_ZOOM);
    physical_size(ui_w, ui_h, total)
}

pub fn ui_canvas_size(width: u32, height: u32, scale: f32) -> (u32, u32) {
    let display_scale = normalize_scale(scale);
    let total = normalize_scale(display_scale * UI_ZOOM);
    let target = physical_size(width, height, display_scale);
    fn solve(target_px: u32, total: f32) -> u32 {
        let base = ((target_px as f32) / total).round().max(1.0) as u32;
        for delta in 0..=4u32 {
            for candidate in [
                base.saturating_add(delta).max(1),
                base.saturating_sub(delta).max(1),
            ] {
                let px = (candidate as f32 * total).round().max(1.0) as u32;
                if px == target_px {
                    return candidate;
                }
            }
        }
        base
    }
    (solve(target.0, total), solve(target.1, total))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DamageRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug)]
pub enum FrameUpdate {
    Full,
    Rects(Vec<DamageRect>),
    Unchanged,
}

#[derive(Clone, PartialEq)]
struct ContentKey {
    width: u32,
    height: u32,
    scale: u32,
    theme: Theme,
    view: ViewMode,
    selected: usize,
    scroll_row: usize,
    filtered: Vec<usize>,
    hover: Option<Hover>,
    current: Option<PathBuf>,
    wallpaper_dir: String,
    scan_error: Option<String>,
    media_sig: u64,
    favorites_sig: u64,
    grid_scroll: Option<u32>,
    empty_filtering: bool,
}

#[derive(Clone, PartialEq)]
struct BarKey {
    width: u32,
    height: u32,
    scale: u32,
    theme: Theme,
    view: ViewMode,
    color_filter: usize,
    query: String,
    caret: usize,
    selection: Option<(usize, usize)>,
    focus: Focus,
    hover: Hover,
    hover_t: u32,
    select_t: u32,
    theme_busy: bool,
}

pub struct Renderer {
    pub text: TextRenderer,
    cards: HashMap<CardKey, Pixmap>,
    tiles: HashMap<TileKey, Pixmap>,
    content_cache: Option<Pixmap>,
    content_key: Option<ContentKey>,
    bar_cache: Option<Pixmap>,
    bar_key: Option<BarKey>,
    last_tooltip: Option<Rect>,
    last_toast: Option<Rect>,
    last_hint: Option<Rect>,
    last_modal: bool,
    damage_enabled: bool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct TileKey {
    id: u64,
    scale: u32,
    w: u32,
    h: u32,
    has_image: bool,
    state: u8,
    current: bool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct CardKey {
    id: u64,
    scale: u32,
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
    pub card_x: Option<&'a HashMap<u64, f32>>,
    pub animating: bool,
    pub grid_scroll: Option<f32>,
}

impl Renderer {
    pub fn new() -> Self {
        let damage_disabled = std::env::var("WP_DAMAGE")
            .map(|v| v == "0")
            .unwrap_or(false)
            || std::env::var("WALLPAPER_PICKER_DAMAGE")
                .map(|v| v == "0")
                .unwrap_or(false);
        Self {
            text: TextRenderer::load(),
            cards: HashMap::new(),
            tiles: HashMap::new(),
            content_cache: None,
            content_key: None,
            bar_cache: None,
            bar_key: None,
            last_tooltip: None,
            last_toast: None,
            last_hint: None,
            last_modal: false,
            damage_enabled: !damage_disabled,
        }
    }

    pub fn clear_cache(&mut self) {
        self.cards.clear();
        self.tiles.clear();
        self.content_cache = None;
        self.content_key = None;
        self.bar_cache = None;
        self.bar_key = None;
        self.last_tooltip = None;
        self.last_toast = None;
        self.last_hint = None;
        self.last_modal = false;
    }

    pub fn damage_enabled(&self) -> bool {
        self.damage_enabled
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
        let scale = current_scale();
        let pw = (w as f32 * scale).round().max(1.0) as u32;
        let ph = (h as f32 * scale).round().max(1.0) as u32;
        if pw > 8192 || ph > 8192 {
            return;
        }
        let Some(mut pixmap) = Pixmap::new(pw, ph) else {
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
            1 => {
                if light {
                    10
                } else {
                    17
                }
            }
            _ => {
                if light {
                    34
                } else {
                    51
                }
            }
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
            let paint = Paint {
                shader,
                anti_alias: true,
                ..Paint::default()
            };
            pixmap.fill_path(&path, &paint, FillRule::Winding, paint_transform(), None);
        }

        let label = self.text.elide(name, rect.w - 20.0, 12.0, false);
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
        scale: f32,
        ui: &UiState,
        thumbs: &HashMap<PathBuf, Pixmap>,
        current_image: Option<&Pixmap>,
    ) {
        let display_scale = normalize_scale(scale);
        let (ui_w, ui_h) = ui_canvas_size(width, height, display_scale);
        let scale = normalize_scale(display_scale * UI_ZOOM);
        let _guard = ScaleGuard::new(scale);
        let frame = ui.frame(ui_w, ui_h);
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
                id: item.cache_key,
                scale: scale_key(),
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

    pub fn render_scaled(
        &mut self,
        width: u32,
        height: u32,
        scale: f32,
        ui: &UiState,
        scene: &Scene,
    ) -> Option<Pixmap> {
        let display_scale = normalize_scale(scale);
        let (physical_w, physical_h) = render_canvas_size(width, height, display_scale);
        if physical_w == 0 || physical_h == 0 || physical_w > 8192 || physical_h > 8192 {
            return None;
        }
        let (ui_w, ui_h) = ui_canvas_size(width, height, display_scale);
        let render_scale = normalize_scale(display_scale * UI_ZOOM);
        let mut pixmap = Pixmap::new(physical_w, physical_h)?;
        if !self.draw_scaled(&mut pixmap, ui_w, ui_h, render_scale, ui, scene) {
            return None;
        }
        Some(pixmap)
    }

    pub fn draw_scaled(
        &mut self,
        pixmap: &mut Pixmap,
        width: u32,
        height: u32,
        scale: f32,
        ui: &UiState,
        scene: &Scene,
    ) -> bool {
        let scale = normalize_scale(scale);
        let (physical_w, physical_h) = physical_size(width, height, scale);
        if pixmap.width() != physical_w || pixmap.height() != physical_h {
            return false;
        }
        let _guard = ScaleGuard::new(scale);
        let trace = std::env::var_os("WP_TRACE").is_some();
        let started = std::time::Instant::now();
        self.draw_background_into(pixmap, ui, scene);
        let after_bg = started.elapsed();
        let frame = ui.frame(width, height);
        self.draw_bar(pixmap, &frame, ui);
        let after_bar = started.elapsed();
        self.draw_content_only(pixmap, &frame, ui, scene);
        self.draw_overlays_into(pixmap, width, height, &frame, ui);
        if trace {
            eprintln!(
                "render: bg {:.1} bar {:.1} total {:.1} ms ({}x{} @{}x)",
                after_bg.as_secs_f64() * 1000.0,
                (after_bar - after_bg).as_secs_f64() * 1000.0,
                started.elapsed().as_secs_f64() * 1000.0,
                physical_w,
                physical_h,
                scale
            );
        }
        true
    }

    fn draw_background_into(&self, pixmap: &mut Pixmap, ui: &UiState, scene: &Scene) {
        let background = scene.background;
        let background_fade = scene.background_fade;
        if let Some((old, progress)) = background_fade {
            copy_opaque(pixmap, old);
            if let Some(new) = background {
                blend_opaque(pixmap, new, progress);
            }
        } else {
            match background {
                Some(background) => copy_opaque(pixmap, background),
                None => pixmap.fill(ui.theme.surface.to_skia()),
            }
        }
    }

    fn draw_content_only(
        &mut self,
        pixmap: &mut Pixmap,
        frame: &Frame,
        ui: &UiState,
        scene: &Scene,
    ) {
        if ui.filtered.is_empty() {
            self.draw_empty(pixmap, frame, ui);
        } else {
            match ui.view {
                ViewMode::Carousel => self.draw_carousel(pixmap, frame, ui, scene),
                ViewMode::Grid => self.draw_grid(pixmap, frame, ui, scene),
            }
        }
    }

    fn draw_overlays_into(
        &self,
        pixmap: &mut Pixmap,
        width: u32,
        height: u32,
        frame: &Frame,
        ui: &UiState,
    ) {
        if !ui.filtered.is_empty() {
            self.draw_hint(pixmap, width as f32, height as f32, ui);
        }
        self.draw_tooltip(pixmap, frame, ui);
        if ui.show_help {
            self.draw_help(pixmap, frame, height as f32, ui);
        }
        if ui.tag_edit.is_some() {
            self.draw_tag_editor(pixmap, frame, height as f32, ui);
        }
        if let Some(message) = &ui.message {
            self.draw_toast(pixmap, width, height, message, &ui.theme);
        }
    }

    fn content_key(
        &self,
        width: u32,
        height: u32,
        scale: f32,
        ui: &UiState,
        scene: &Scene,
    ) -> ContentKey {
        let mut sig = 0xcbf2_9ce4_8422_2325u64;
        fn mix(sig: &mut u64, value: u64) {
            *sig ^= value;
            *sig = sig.wrapping_mul(0x0000_0100_0000_01b3);
        }
        mix(&mut sig, ui.all.len() as u64);
        for item in &ui.all {
            mix(&mut sig, item.cache_key);
            for byte in item.name.as_bytes() {
                mix(&mut sig, u64::from(*byte));
            }
            for byte in item.path.as_os_str().as_encoded_bytes() {
                mix(&mut sig, u64::from(*byte));
            }
            let ptr = scene
                .thumbs
                .get(&item.path)
                .map(|pixmap| pixmap as *const Pixmap as usize as u64)
                .unwrap_or(0);
            mix(&mut sig, ptr);
        }
        let current_ptr = scene
            .current_image
            .map(|pixmap| pixmap as *const Pixmap as usize as u64)
            .unwrap_or(0);
        let bg_ptr = scene
            .background
            .map(|pixmap| pixmap as *const Pixmap as usize as u64)
            .unwrap_or(0);
        mix(&mut sig, current_ptr);
        mix(&mut sig, bg_ptr);
        mix(&mut sig, scene.thumbs.len() as u64);
        let mut fav_names: Vec<&String> = ui.favorites.iter().collect();
        fav_names.sort();
        let mut fav_sig = 0xcbf2_9ce4_8422_2325u64;
        for name in fav_names {
            for byte in name.as_bytes() {
                mix(&mut fav_sig, u64::from(*byte));
            }
        }
        let hover = match ui.hover {
            Hover::Card(_) | Hover::Tile(_) | Hover::Retry => Some(ui.hover),
            _ => None,
        };
        ContentKey {
            width,
            height,
            scale: (scale * 1000.0).round() as u32,
            theme: ui.theme.clone(),
            view: ui.view,
            selected: ui.selected,
            scroll_row: ui.scroll_row,
            filtered: ui.filtered.clone(),
            hover,
            current: ui.current.clone(),
            wallpaper_dir: ui.wallpaper_dir.clone(),
            scan_error: ui.scan_error.clone(),
            media_sig: sig,
            favorites_sig: fav_sig,
            grid_scroll: scene.grid_scroll.map(f32::to_bits),
            empty_filtering: ui.color_filter != 0 || !ui.query.trim().is_empty(),
        }
    }

    fn bar_key(&self, width: u32, height: u32, scale: f32, ui: &UiState) -> BarKey {
        BarKey {
            width,
            height,
            scale: (scale * 1000.0).round() as u32,
            theme: ui.theme.clone(),
            view: ui.view,
            color_filter: ui.color_filter,
            query: ui.query.clone(),
            caret: ui.caret,
            selection: ui.selection,
            focus: ui.focus,
            hover: ui.hover,
            hover_t: ui.hover_t.to_bits(),
            select_t: ui.select_t.to_bits(),
            theme_busy: ui.theme_busy,
        }
    }

    fn prepare_bar_cache(
        &mut self,
        width: u32,
        height: u32,
        scale: f32,
        frame: &Frame,
        ui: &UiState,
    ) -> bool {
        let key = self.bar_key(width, height, scale, ui);
        if self.bar_key.as_ref() == Some(&key) && self.bar_cache.is_some() {
            return false;
        }
        let bar = frame.bar.rect;
        let origin_x = (bar.x * scale).floor();
        let origin_y = (bar.y * scale).floor();
        let right = ((bar.x + bar.w) * scale).ceil();
        let bottom = ((bar.y + bar.h) * scale).ceil();
        let pw = (right - origin_x).max(1.0) as u32;
        let ph = (bottom - origin_y).max(1.0) as u32;
        if pw > 4096 || ph > 4096 {
            self.bar_cache = None;
            self.bar_key = None;
            return false;
        }
        let mut cache = match self.bar_cache.take() {
            Some(mut pixmap) if pixmap.width() == pw && pixmap.height() == ph => {
                pixmap.fill(SkColor::from_rgba8(0, 0, 0, 0));
                pixmap
            }
            _ => match Pixmap::new(pw, ph) {
                Some(pixmap) => pixmap,
                None => {
                    self.bar_cache = None;
                    self.bar_key = None;
                    return false;
                }
            },
        };
        {
            let _guard = ScaleGuard::with_offset(scale, origin_x / scale, origin_y / scale);
            self.draw_bar(&mut cache, frame, ui);
        }
        self.bar_cache = Some(cache);
        self.bar_key = Some(key);
        true
    }

    fn hint_label(&self, ui: &UiState) -> String {
        if ui.loading {
            "Loading previews…".to_string()
        } else {
            format!(
                "{} / {} · ★ {} · ←/→ select · Enter apply · / search · G grid · R random · ? help · Esc close",
                ui.selected + 1,
                ui.filtered.len(),
                ui.favorites.len()
            )
        }
    }

    fn hint_info(&self, width: f32, height: f32, ui: &UiState) -> Option<(String, Rect)> {
        if width < 576.0 {
            return None;
        }
        let label = self.hint_label(ui);
        let text_width = self.text.width(&label, 12.0, false);
        let spinner_w = if ui.loading { 22.0 } else { 0.0 };
        let rect = Rect {
            x: (width - (text_width + spinner_w + 28.0)) / 2.0,
            y: height - 40.0,
            w: text_width + spinner_w + 28.0,
            h: 24.0,
        };
        Some((label, rect))
    }

    fn tooltip_info(&self, frame: &Frame, ui: &UiState) -> Option<(&'static str, Rect)> {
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
            _ => return None,
        };
        let text_width = self.text.width(label, 11.0, false);
        let rect = Rect {
            x: (frame.width - (text_width + 20.0)) / 2.0,
            y: frame.bar.rect.bottom() + 6.0,
            w: text_width + 20.0,
            h: 22.0,
        };
        Some((label, rect))
    }

    fn toast_info(&self, width: u32, height: u32, message: &str) -> (String, Rect) {
        let max_text = (width as f32 - 160.0).max(20.0);
        let text = self.text.elide(message, max_text, 12.0, false);
        let text_width = self.text.width(&text, 12.0, false);
        let box_w = (text_width + 40.0).min((width as f32 - 80.0).max(40.0));
        let rect = Rect {
            x: (width as f32 - box_w) / 2.0,
            y: (height as f32 - 80.0).max(8.0),
            w: box_w,
            h: 40.0,
        };
        (text, rect)
    }

    pub fn render_layered(
        &mut self,
        target: &mut Pixmap,
        width: u32,
        height: u32,
        scale: f32,
        ui: &UiState,
        scene: &Scene,
    ) -> Option<FrameUpdate> {
        let display_scale = normalize_scale(scale);
        let (physical_w, physical_h) = render_canvas_size(width, height, display_scale);
        if target.width() != physical_w || target.height() != physical_h {
            return None;
        }
        let (ui_w, ui_h) = ui_canvas_size(width, height, display_scale);
        let width = ui_w;
        let height = ui_h;
        let scale = normalize_scale(display_scale * UI_ZOOM);
        let modal_active = ui.show_help || ui.tag_edit.is_some();
        if !self.damage_enabled || modal_active || self.last_modal {
            if !self.draw_scaled(target, width, height, scale, ui, scene) {
                return None;
            }
            self.content_key = None;
            self.last_modal = modal_active;
            let frame = ui.frame(width, height);
            self.last_hint = self
                .hint_info(width as f32, height as f32, ui)
                .map(|(_, r)| r);
            self.last_tooltip = self
                .tooltip_info(&frame, ui)
                .filter(|_| ui.hover_t > 0.02)
                .map(|(_, r)| r);
            self.last_toast = ui
                .message
                .as_deref()
                .map(|message| self.toast_info(width, height, message).1);
            return Some(FrameUpdate::Full);
        }

        let cacheable = scene.background_fade.is_none() && !scene.animating;
        if !cacheable {
            if !self.draw_scaled(target, width, height, scale, ui, scene) {
                return None;
            }
            self.content_key = None;
            let frame = ui.frame(width, height);
            self.last_hint = self
                .hint_info(width as f32, height as f32, ui)
                .map(|(_, r)| r);
            self.last_tooltip = self
                .tooltip_info(&frame, ui)
                .filter(|_| ui.hover_t > 0.02)
                .map(|(_, r)| r);
            self.last_toast = ui
                .message
                .as_deref()
                .map(|message| self.toast_info(width, height, message).1);
            return Some(FrameUpdate::Full);
        }

        let frame = ui.frame(width, height);
        let key = self.content_key(width, height, scale, ui, scene);
        let has_cache = self
            .content_cache
            .as_ref()
            .is_some_and(|cache| cache.width() == physical_w && cache.height() == physical_h);
        let content_hit = has_cache && self.content_key.as_ref() == Some(&key);

        let hint_new = self
            .hint_info(width as f32, height as f32, ui)
            .map(|(_, r)| r);
        let tooltip_new = self
            .tooltip_info(&frame, ui)
            .filter(|_| ui.hover_t > 0.02)
            .map(|(_, r)| r);
        let toast_new = ui
            .message
            .as_deref()
            .map(|message| self.toast_info(width, height, message).1);

        let mut full = false;
        let mut damage: Vec<DamageRect> = Vec::new();
        if !content_hit {
            let mut cache = match self.content_cache.take() {
                Some(pixmap) if pixmap.width() == physical_w && pixmap.height() == physical_h => {
                    pixmap
                }
                _ => Pixmap::new(physical_w, physical_h)?,
            };
            {
                let _guard = ScaleGuard::new(scale);
                self.draw_background_into(&mut cache, ui, scene);
                self.draw_content_only(&mut cache, &frame, ui, scene);
            }
            copy_opaque(target, &cache);
            self.content_cache = Some(cache);
            self.content_key = Some(key);
            full = true;
            damage.push(DamageRect {
                x: 0,
                y: 0,
                w: physical_w,
                h: physical_h,
            });
        }

        let bar_changed = self.prepare_bar_cache(width, height, scale, &frame, ui);
        if bar_changed && !full {
            if let Some(rect) = phys_rect(frame.bar.rect, scale, physical_w, physical_h, 2) {
                damage.push(rect);
            }
        }

        if !full {
            for previous in [self.last_hint, self.last_tooltip, self.last_toast]
                .into_iter()
                .flatten()
            {
                if let Some(rect) = phys_rect(previous, scale, physical_w, physical_h, 2) {
                    damage.push(rect);
                }
            }
            for current in [hint_new, tooltip_new, toast_new].into_iter().flatten() {
                if let Some(rect) = phys_rect(current, scale, physical_w, physical_h, 2) {
                    damage.push(rect);
                }
            }
            normalize_damage(&mut damage);
            if damage.is_empty() {
                self.last_hint = hint_new;
                self.last_tooltip = tooltip_new;
                self.last_toast = toast_new;
                return Some(FrameUpdate::Unchanged);
            }
        }

        if !full {
            if let Some(cache) = self.content_cache.as_ref() {
                for rect in &damage {
                    copy_region(target, cache, *rect);
                }
            }
        }

        if self.bar_cache.is_some() {
            let bar = frame.bar.rect;
            let origin_x = (bar.x * scale).floor();
            let origin_y = (bar.y * scale).floor();
            let bar_phys = DamageRect {
                x: origin_x.max(0.0) as u32,
                y: origin_y.max(0.0) as u32,
                w: (((bar.x + bar.w) * scale).ceil() - origin_x).max(1.0) as u32,
                h: (((bar.y + bar.h) * scale).ceil() - origin_y).max(1.0) as u32,
            };
            if full {
                if let Some(cache) = self.bar_cache.as_ref() {
                    blit_raw_pixels(
                        target,
                        cache,
                        bar_phys.x as i32,
                        bar_phys.y as i32,
                        Some(DamageRect {
                            x: 0,
                            y: 0,
                            w: physical_w,
                            h: physical_h,
                        }),
                    );
                }
            } else if let Some(cache) = self.bar_cache.as_ref() {
                for rect in &damage {
                    if let Some(inter) = intersect_rect(*rect, bar_phys) {
                        blit_raw_pixels(
                            target,
                            cache,
                            bar_phys.x as i32,
                            bar_phys.y as i32,
                            Some(inter),
                        );
                    }
                }
            }
        }

        {
            let _guard = ScaleGuard::new(scale);
            if !ui.filtered.is_empty() {
                self.draw_hint(target, width as f32, height as f32, ui);
            }
            self.draw_tooltip(target, &frame, ui);
            if let Some(message) = &ui.message {
                self.draw_toast(target, width, height, message, &ui.theme);
            }
        }
        self.last_hint = hint_new;
        self.last_tooltip = tooltip_new;
        self.last_toast = toast_new;
        self.last_modal = false;

        if full {
            Some(FrameUpdate::Full)
        } else {
            Some(FrameUpdate::Rects(damage))
        }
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
        let _guard = ScaleGuard::new(1.0);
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
                let paint = Paint {
                    shader,
                    ..Paint::default()
                };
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

        self.draw_button(
            pixmap,
            bar.grid_button,
            ui.hover == Hover::GridButton,
            ui.hover_t,
            theme,
        );
        self.draw_grid_icon(pixmap, bar.grid_button, ui.view == ViewMode::Grid, theme);

        let icon_scale = (bar.refresh.w / 30.0).clamp(0.6, 1.0);
        let icon_size = 18.0 * icon_scale;
        for (rect, hovered, glyph) in [
            (bar.refresh, Hover::Refresh, "⟳"),
            (bar.random, Hover::Random, "⇄"),
        ] {
            self.draw_button(pixmap, rect, ui.hover == hovered, ui.hover_t, theme);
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
        let theme_label = if theme.mode == "light" {
            "Light"
        } else {
            "Dark"
        };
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
            let hover_t = ui.hover_t.clamp(0.0, 1.0);
            let select_t = ui.select_t.clamp(0.0, 1.0);
            let radius = if selected {
                base * (0.46 + 0.02 * select_t)
            } else if hovered {
                base * (0.40 + 0.05 * hover_t)
            } else {
                base * 0.40
            };
            fill_circle(pixmap, cx, cy, radius, category_color(index, theme));
            if selected {
                let ring_radius = base * (0.50 + 0.12 * (1.0 - select_t));
                if let Some(path) = PathBuilder::from_circle(cx, cy, ring_radius) {
                    stroke_path(
                        pixmap,
                        &path,
                        theme.on_surface.with_alpha(0.9 * select_t),
                        1.6,
                    );
                }
            } else if hovered && hover_t > 0.01 {
                let ring_radius = base * (0.50 + 0.06 * (1.0 - hover_t));
                if let Some(path) = PathBuilder::from_circle(cx, cy, ring_radius) {
                    stroke_path(
                        pixmap,
                        &path,
                        theme.on_surface.with_alpha(0.45 * hover_t),
                        1.2,
                    );
                }
            }
        }

        // Search
        let search_scale = (bar.search.w / 200.0).clamp(0.55, 1.0);
        fill_round(pixmap, bar.search, 14.0, theme.on_surface.with_alpha(0.08));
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
                    let x0 =
                        (text_x + self.text.width(&before, text_size, false) - scroll).max(clip.x0);
                    let x1 =
                        (text_x + self.text.width(&upto, text_size, false) - scroll).min(clip.x1);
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
        self.draw_button(
            pixmap,
            bar.close,
            ui.hover == Hover::Close,
            ui.hover_t,
            theme,
        );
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

    fn draw_button(
        &self,
        pixmap: &mut Pixmap,
        rect: Rect,
        hovered: bool,
        hover_t: f32,
        theme: &Theme,
    ) {
        if hovered && hover_t > 0.01 {
            let t = hover_t.clamp(0.0, 1.0);
            let radius = rect.w.min(rect.h) / 2.0 * (0.82 + 0.18 * t);
            fill_circle(
                pixmap,
                rect.x + rect.w / 2.0,
                rect.y + rect.h / 2.0,
                radius,
                theme.on_surface.with_alpha(0.12 * t),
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

    fn draw_carousel(&mut self, pixmap: &mut Pixmap, frame: &Frame, ui: &UiState, scene: &Scene) {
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
            .and_then(|positions| positions.get(&item.cache_key).copied())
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
            id: item.cache_key,
            scale: scale_key(),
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
            blit_card(pixmap, card, rect.x.round() as i32, rect.y.round() as i32);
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

        if ui.favorites.contains(&item.name) {
            self.draw_favorite_badge(pixmap, rect, &ui.theme, None);
        }

        if current {
            if ui.current.as_deref() == Some(item.path.as_path()) {
                self.draw_now_pill(pixmap, rect.right() - 12.0, rect.y + 12.0, &ui.theme);
            }
            self.draw_card_name(pixmap, item, rect, &ui.theme);
        }
    }

    fn draw_favorite_badge(
        &self,
        pixmap: &mut Pixmap,
        rect: Rect,
        theme: &Theme,
        clip: Option<Rect>,
    ) {
        let size = 22.0;
        let pill = Rect {
            x: rect.x + 10.0,
            y: rect.y + 10.0,
            w: size,
            h: size,
        };
        if let Some(clip) = clip {
            if pill.x < clip.x
                || pill.y < clip.y
                || pill.x + pill.w > clip.right()
                || pill.y + pill.h > clip.bottom()
            {
                return;
            }
        }
        fill_round(pixmap, pill, 11.0, theme.surface.with_alpha(0.86));
        let width = self.text.width("★", 12.0, false);
        self.text.draw(
            pixmap,
            "★",
            pill.x + (pill.w - width) / 2.0,
            pill.y + 15.5,
            12.0,
            theme.primary,
            None,
            false,
        );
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
        let label = self.text.elide(&item.name, max_width - 28.0, 13.0, false);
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

    fn draw_grid(&mut self, pixmap: &mut Pixmap, frame: &Frame, ui: &UiState, scene: &Scene) {
        let grid = &frame.grid;
        let theme = &ui.theme;
        let thumbs = scene.thumbs;
        let visual = scene.grid_scroll.unwrap_or(grid.scroll_row as f32);
        let cols = grid.cols.max(1);
        let start_row = visual.floor().max(0.0) as usize;
        let rows_span = (grid.rect.h / grid.cell_h.max(1.0)).ceil() as usize + 2;
        let start_index = start_row * cols;
        let end_index = ((start_row + rows_span + 1) * cols).min(ui.filtered.len());
        let mut keep_tiles = HashSet::new();
        for index in start_index..end_index {
            let Some(&item_index) = ui.filtered.get(index) else {
                continue;
            };
            let item = &ui.all[item_index];
            let row = index / cols;
            let col = index % cols;
            let tile = Rect {
                x: grid.rect.x + col as f32 * grid.cell_w,
                y: grid.rect.y + (row as f32 - visual) * grid.cell_h,
                w: grid.cell_w - 12.0,
                h: grid.cell_h - 12.0,
            };
            if tile.w <= 0.0
                || tile.h <= 0.0
                || tile.y + tile.h <= grid.rect.y
                || tile.y >= grid.rect.bottom()
            {
                continue;
            }
            let selected = index == ui.selected;
            let hovered = ui.hover == Hover::Tile(index);
            let is_current = ui.current.as_deref() == Some(item.path.as_path());
            let thumb = thumbs.get(&item.path);
            let key = TileKey {
                id: item.cache_key,
                scale: scale_key(),
                w: tile.w.round().max(1.0) as u32,
                h: tile.h.round().max(1.0) as u32,
                has_image: thumb.is_some(),
                state: if selected {
                    2
                } else if hovered {
                    1
                } else {
                    0
                },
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
            if ui.favorites.contains(&item.name) {
                self.draw_favorite_badge(pixmap, tile, theme, Some(grid.rect));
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

        let detail_label = self.text.elide(&detail, frame.width - 120.0, 12.0, false);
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

    fn draw_hint(&self, pixmap: &mut Pixmap, width: f32, height: f32, ui: &UiState) {
        let Some((label, rect)) = self.hint_info(width, height, ui) else {
            return;
        };
        let spinner_w = if ui.loading { 22.0 } else { 0.0 };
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
        let Some((label, rect)) = self.tooltip_info(frame, ui) else {
            return;
        };
        let t = ui.hover_t.clamp(0.0, 1.0);
        if t <= 0.02 {
            return;
        }
        fill_round(pixmap, rect, 11.0, ui.theme.surface.with_alpha(0.96 * t));
        self.text.draw(
            pixmap,
            label,
            rect.x + 10.0,
            rect.y + 15.0,
            11.0,
            ui.theme.on_surface.with_alpha(0.95 * t),
            None,
            false,
        );
    }

    fn draw_help(&self, pixmap: &mut Pixmap, frame: &Frame, height: f32, ui: &UiState) {
        let width = 560.0f32.min(frame.width - 32.0).max(280.0);
        let rows = [
            "←/→ · h/j/k/l — move · Enter — apply",
            "/ — search: text, #tag, #fav (Ctrl+A/C/X/V, drag)",
            "G — grid / carousel · R — random preview",
            "PgUp/PgDn · Home/End — navigate",
            "Shift+←/→ — colour filter (carousel)",
            "f — add/remove favorite (★)",
            "s — sort: A-Z / Z-A / recent / favorites first",
            "t — edit tags of selected wallpaper",
            "tags: ~/.local/state/wallpaper-picker/library.json",
            "r · g · / · ? · f · s · t — any keyboard layout",
            "Esc — close overlay / clear search / close",
        ];
        let panel_h = 64.0 + rows.len() as f32 * 27.0;
        let rect = Rect {
            x: (frame.width - width) / 2.0,
            y: (height - panel_h) / 2.0,
            w: width,
            h: panel_h,
        };
        fill_round(pixmap, rect, 16.0, ui.theme.surface.with_alpha(0.97));
        if let Some(sk) = SkRect::from_xywh(rect.x + 0.5, rect.y + 0.5, rect.w - 1.0, rect.h - 1.0)
        {
            stroke_path(
                pixmap,
                &PathBuilder::from_rect(sk),
                ui.theme.outline.with_alpha(0.5),
                1.0,
            );
        }
        let title = "Shortcuts";
        let title_w = self.text.width(title, 16.0, true);
        self.text.draw(
            pixmap,
            title,
            rect.x + (rect.w - title_w) / 2.0,
            rect.y + 32.0,
            16.0,
            ui.theme.on_surface,
            None,
            true,
        );
        let max_text = rect.w - 48.0;
        for (index, row) in rows.iter().enumerate() {
            let label = self.text.elide(row, max_text, 13.0, false);
            self.text.draw(
                pixmap,
                &label,
                rect.x + 24.0,
                rect.y + 66.0 + index as f32 * 27.0,
                13.0,
                ui.theme.on_surface_variant,
                Some(Clip {
                    x0: rect.x + 16.0,
                    y0: rect.y,
                    x1: rect.right() - 16.0,
                    y1: rect.bottom(),
                }),
                false,
            );
        }
    }

    fn draw_tag_editor(&self, pixmap: &mut Pixmap, frame: &Frame, height: f32, ui: &UiState) {
        let Some(edit) = &ui.tag_edit else {
            return;
        };
        let width = 560.0f32.min(frame.width - 32.0).max(300.0);
        let panel_h = 168.0;
        let rect = Rect {
            x: (frame.width - width) / 2.0,
            y: (height - panel_h) / 2.0,
            w: width,
            h: panel_h,
        };
        fill_round(pixmap, rect, 16.0, ui.theme.surface.with_alpha(0.98));
        if let Some(sk) = SkRect::from_xywh(rect.x + 0.5, rect.y + 0.5, rect.w - 1.0, rect.h - 1.0)
        {
            stroke_path(
                pixmap,
                &PathBuilder::from_rect(sk),
                ui.theme.outline.with_alpha(0.5),
                1.0,
            );
        }
        let title = self
            .text
            .elide(&format!("Tags — {}", edit.name), rect.w - 48.0, 15.0, true);
        self.text.draw(
            pixmap,
            &title,
            rect.x + 24.0,
            rect.y + 34.0,
            15.0,
            ui.theme.on_surface,
            None,
            true,
        );
        let box_rect = Rect {
            x: rect.x + 24.0,
            y: rect.y + 52.0,
            w: rect.w - 48.0,
            h: 38.0,
        };
        fill_round(pixmap, box_rect, 10.0, ui.theme.on_surface.with_alpha(0.08));
        if let Some(sk) = SkRect::from_xywh(
            box_rect.x + 0.5,
            box_rect.y + 0.5,
            box_rect.w - 1.0,
            box_rect.h - 1.0,
        ) {
            stroke_path(
                pixmap,
                &PathBuilder::from_rect(sk),
                ui.theme.primary.with_alpha(0.5),
                1.0,
            );
        }
        let text_x = box_rect.x + 12.0;
        let baseline = box_rect.y + 24.0;
        let clip = Clip {
            x0: text_x,
            y0: box_rect.y,
            x1: box_rect.right() - 12.0,
            y1: box_rect.bottom(),
        };
        let available = (clip.x1 - clip.x0).max(1.0);
        let prefix: String = edit.input.chars().take(edit.caret).collect();
        let prefix_w = self.text.width(&prefix, 14.0, false);
        let total_w = self.text.width(&edit.input, 14.0, false);
        let scroll = if total_w <= available {
            0.0
        } else {
            (prefix_w - (available - 10.0)).clamp(0.0, (total_w - available).max(0.0))
        };
        if edit.input.is_empty() {
            self.text.draw(
                pixmap,
                "tag1, tag2",
                text_x,
                baseline,
                14.0,
                ui.theme.on_surface_variant.with_alpha(0.7),
                Some(clip),
                false,
            );
        } else {
            self.text.draw(
                pixmap,
                &edit.input,
                text_x - scroll,
                baseline,
                14.0,
                ui.theme.on_surface,
                Some(clip),
                false,
            );
        }
        let caret_x = (text_x + prefix_w - scroll).clamp(clip.x0, clip.x1 - 1.0);
        let mut caret = PathBuilder::new();
        caret.move_to(caret_x, box_rect.y + 8.0);
        caret.line_to(caret_x, box_rect.bottom() - 8.0);
        if let Some(caret) = caret.finish() {
            stroke_path(pixmap, &caret, ui.theme.primary, 1.5);
        }
        self.text.draw(
            pixmap,
            "Enter — save · Esc — cancel · comma or space separated",
            rect.x + 24.0,
            rect.y + 126.0,
            12.0,
            ui.theme.on_surface_variant,
            None,
            false,
        );
        self.text.draw(
            pixmap,
            "Filter by tag in search: #tag  ·  favorites: #fav",
            rect.x + 24.0,
            rect.y + 148.0,
            11.0,
            ui.theme.on_surface_variant.with_alpha(0.85),
            None,
            false,
        );
    }

    fn draw_toast(
        &self,
        pixmap: &mut Pixmap,
        width: u32,
        height: u32,
        message: &str,
        theme: &Theme,
    ) {
        let (text, rect) = self.toast_info(width, height, message);
        let text_width = self.text.width(&text, 12.0, false);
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
    let scale = current_scale();
    let scaled_w = width.round().max(1.0) as u32;
    let scaled_h = height.round().max(1.0) as u32;
    let pw = (scaled_w as f32 * scale).round().max(1.0) as u32;
    let ph = (scaled_h as f32 * scale).round().max(1.0) as u32;
    if pw > 8192 || ph > 8192 {
        return None;
    }
    let _guard = ScaleGuard::new(scale);
    let mut pixmap = Pixmap::new(pw, ph)?;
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

fn blit_card_clipped(target: &mut Pixmap, source: &Pixmap, x: i32, y: i32, clip: Option<Rect>) {
    let scale = current_scale();
    let x = (x as f32 * scale).round() as i32;
    let y = (y as f32 * scale).round() as i32;
    let clip_phys =
        clip.and_then(|clip| phys_rect(clip, scale, target.width(), target.height(), 0));
    blit_raw_pixels(target, source, x, y, clip_phys);
}

fn blit_raw_pixels(target: &mut Pixmap, source: &Pixmap, x: i32, y: i32, clip: Option<DamageRect>) {
    let source_w = source.width() as i32;
    let source_h = source.height() as i32;
    let target_w = target.width() as i32;
    let target_h = target.height() as i32;

    let mut x0 = x.max(0);
    let mut y0 = y.max(0);
    let mut x1 = (x + source_w).min(target_w);
    let mut y1 = (y + source_h).min(target_h);
    if let Some(clip) = clip {
        x0 = x0.max(clip.x as i32);
        y0 = y0.max(clip.y as i32);
        x1 = x1.min((clip.x + clip.w) as i32);
        y1 = y1.min((clip.y + clip.h) as i32);
    }
    if x1 <= x0 || y1 <= y0 {
        return;
    }

    let src = source.data();
    let dst = target.data_mut();
    let row_len = (x1 - x0) as usize * 4;
    let pixels = row_len / 4;
    for row in y0..y1 {
        let src_start = (((row - y) * source_w + (x0 - x)) * 4) as usize;
        let dst_start = ((row * target_w + x0) * 4) as usize;
        let source_row = &src[src_start..src_start + row_len];
        let target_row = &mut dst[dst_start..dst_start + row_len];
        let mut i = 0usize;
        while i < pixels {
            let alpha = source_row[i * 4 + 3];
            if alpha == 255 {
                let start = i;
                while i < pixels && source_row[i * 4 + 3] == 255 {
                    i += 1;
                }
                target_row[start * 4..i * 4].copy_from_slice(&source_row[start * 4..i * 4]);
            } else if alpha != 0 {
                let inverse = 255 - u32::from(alpha);
                for channel in 0..3 {
                    target_row[i * 4 + channel] = source_row[i * 4 + channel].saturating_add(
                        ((u32::from(target_row[i * 4 + channel]) * inverse + 127) / 255) as u8,
                    );
                }
                target_row[i * 4 + 3] = alpha.saturating_add(
                    ((u32::from(target_row[i * 4 + 3]) * inverse + 127) / 255) as u8,
                );
                i += 1;
            } else {
                i += 1;
            }
        }
    }
}

pub fn swizzle_argb(dst: &mut [u8], src: &[u8]) {
    let len = dst.len().min(src.len()) & !3;
    if len == 0 {
        return;
    }
    #[cfg(target_arch = "x86_64")]
    {
        if std::is_x86_feature_detected!("avx2") {
            unsafe {
                swizzle_argb_avx2(dst.as_mut_ptr(), src.as_ptr(), len);
            }
            return;
        }
        unsafe {
            swizzle_argb_sse2(dst.as_mut_ptr(), src.as_ptr(), len);
        }
        return;
    }
    #[allow(unreachable_code)]
    swizzle_argb_scalar(dst, src, len);
}

fn swizzle_argb_scalar(dst: &mut [u8], src: &[u8], len: usize) {
    for (d, s) in dst[..len]
        .chunks_exact_mut(4)
        .zip(src[..len].chunks_exact(4))
    {
        d[0] = s[2];
        d[1] = s[1];
        d[2] = s[0];
        d[3] = s[3];
    }
}

#[cfg(target_arch = "x86_64")]
#[allow(unsafe_op_in_unsafe_fn)]
#[target_feature(enable = "sse2")]
unsafe fn swizzle_argb_sse2(dst: *mut u8, src: *const u8, len: usize) {
    use std::arch::x86_64::*;
    let keep = _mm_set1_epi32(0xFF00_FF00u32 as i32);
    let byte0 = _mm_set1_epi32(0x0000_00FF);
    let byte2 = _mm_set1_epi32(0x00FF_0000u32 as i32);
    let mut offset = 0usize;
    while offset + 16 <= len {
        let x = _mm_loadu_si128(src.add(offset) as *const __m128i);
        let k = _mm_and_si128(x, keep);
        let b0 = _mm_slli_epi32(_mm_and_si128(x, byte0), 16);
        let b2 = _mm_srli_epi32(_mm_and_si128(x, byte2), 16);
        let out = _mm_or_si128(k, _mm_or_si128(b0, b2));
        _mm_storeu_si128(dst.add(offset) as *mut __m128i, out);
        offset += 16;
    }
    if offset < len {
        swizzle_argb_scalar(
            std::slice::from_raw_parts_mut(dst.add(offset), len - offset),
            std::slice::from_raw_parts(src.add(offset), len - offset),
            len - offset,
        );
    }
}

#[cfg(target_arch = "x86_64")]
#[allow(unsafe_op_in_unsafe_fn)]
#[target_feature(enable = "avx2")]
unsafe fn swizzle_argb_avx2(dst: *mut u8, src: *const u8, len: usize) {
    use std::arch::x86_64::*;
    let shuffle = _mm256_setr_epi8(
        2, 1, 0, 3, 6, 5, 4, 7, 10, 9, 8, 11, 14, 13, 12, 15, 2, 1, 0, 3, 6, 5, 4, 7, 10, 9, 8, 11,
        14, 13, 12, 15,
    );
    let mut offset = 0usize;
    while offset + 32 <= len {
        let x = _mm256_loadu_si256(src.add(offset) as *const __m256i);
        let out = _mm256_shuffle_epi8(x, shuffle);
        _mm256_storeu_si256(dst.add(offset) as *mut __m256i, out);
        offset += 32;
    }
    if offset < len {
        swizzle_argb_scalar(
            std::slice::from_raw_parts_mut(dst.add(offset), len - offset),
            std::slice::from_raw_parts(src.add(offset), len - offset),
            len - offset,
        );
    }
}

fn phys_rect(rect: Rect, scale: f32, w: u32, h: u32, pad: i32) -> Option<DamageRect> {
    let x0 = ((rect.x * scale).floor() as i32 - pad).clamp(0, w as i32);
    let y0 = ((rect.y * scale).floor() as i32 - pad).clamp(0, h as i32);
    let x1 = ((rect.right() * scale).ceil() as i32 + pad).clamp(0, w as i32);
    let y1 = ((rect.bottom() * scale).ceil() as i32 + pad).clamp(0, h as i32);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(DamageRect {
        x: x0 as u32,
        y: y0 as u32,
        w: (x1 - x0) as u32,
        h: (y1 - y0) as u32,
    })
}

fn intersect_rect(a: DamageRect, b: DamageRect) -> Option<DamageRect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.w).min(b.x + b.w);
    let y1 = (a.y + a.h).min(b.y + b.h);
    if x1 <= x0 || y1 <= y0 {
        None
    } else {
        Some(DamageRect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        })
    }
}

fn normalize_damage(rects: &mut Vec<DamageRect>) {
    rects.retain(|rect| rect.w > 0 && rect.h > 0);
    let mut merged = true;
    while merged {
        merged = false;
        'outer: for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                if intersect_rect(rects[i], rects[j]).is_some() {
                    let a = rects[i];
                    let b = rects[j];
                    let x0 = a.x.min(b.x);
                    let y0 = a.y.min(b.y);
                    let x1 = (a.x + a.w).max(b.x + b.w);
                    let y1 = (a.y + a.h).max(b.y + b.h);
                    rects[i] = DamageRect {
                        x: x0,
                        y: y0,
                        w: x1 - x0,
                        h: y1 - y0,
                    };
                    rects.remove(j);
                    merged = true;
                    break 'outer;
                }
            }
        }
    }
}

fn copy_region(target: &mut Pixmap, source: &Pixmap, rect: DamageRect) {
    let width = target.width();
    let height = target.height();
    let x0 = rect.x.min(width);
    let x1 = (rect.x + rect.w).min(width);
    if x1 <= x0 {
        return;
    }
    let row_bytes = (x1 - x0) as usize * 4;
    let dst = target.data_mut();
    let src = source.data();
    for y in rect.y..(rect.y + rect.h).min(height) {
        let offset = ((y * width + x0) * 4) as usize;
        dst[offset..offset + row_bytes].copy_from_slice(&src[offset..offset + row_bytes]);
    }
}

pub fn copy_damage_to_shm(
    canvas: &mut [u8],
    frame: &[u8],
    stride_pixels: u32,
    rects: &[DamageRect],
    swizzle: bool,
) {
    for rect in rects {
        let row_bytes = rect.w as usize * 4;
        for row in 0..rect.h {
            let offset = ((rect.y + row) * stride_pixels + rect.x) as usize * 4;
            if offset + row_bytes > frame.len() || offset + row_bytes > canvas.len() {
                continue;
            }
            let src = &frame[offset..offset + row_bytes];
            let dst = &mut canvas[offset..offset + row_bytes];
            if swizzle {
                swizzle_argb(dst, src);
            } else {
                dst.copy_from_slice(src);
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
    if weight == 0 {
        return;
    }
    let dst = target.data_mut();
    let src = source.data();
    if weight >= 255 {
        dst.copy_from_slice(src);
        return;
    }
    let inverse = 255 - weight;
    let weight = weight as u16;
    let inverse = inverse as u16;
    // Vectorizable u16 path: src*w + dst*(255-w) <= 65025; exact /255.
    for (target_pixel, source_pixel) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        for channel in 0..4 {
            let value = u16::from(source_pixel[channel]) * weight
                + u16::from(target_pixel[channel]) * inverse
                + 127;
            target_pixel[channel] = ((value + 1 + (value >> 8)) >> 8) as u8;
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
    let alpha: Vec<u8> = pixmap
        .data()
        .chunks_exact(4)
        .map(|pixel| pixel[3])
        .collect();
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

    let paint = Paint {
        shader: Pattern::new(
            image.as_ref(),
            SpreadMode::Pad,
            FilterQuality::Bilinear,
            1.0,
            Transform::from_row(scale, 0.0, 0.0, scale, x, y),
        ),
        anti_alias: true,
        ..Paint::default()
    };

    match clip {
        Some(path) => {
            pixmap.fill_path(path, &paint, FillRule::Winding, paint_transform(), mask);
        }
        None => {
            if let Some(target) = SkRect::from_xywh(rect.x, rect.y, rect.w, rect.h) {
                pixmap.fill_rect(target, &paint, paint_transform(), mask);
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
    builder.cubic_to(
        x + w - radius + k,
        y,
        x + w,
        y + radius - k,
        x + w,
        y + radius,
    );
    builder.line_to(x + w, y + h - radius);
    builder.cubic_to(
        x + w,
        y + h - radius + k,
        x + w - radius + k,
        y + h,
        x + w - radius,
        y + h,
    );
    builder.line_to(x + radius, y + h);
    builder.cubic_to(
        x + radius - k,
        y + h,
        x,
        y + h - radius + k,
        x,
        y + h - radius,
    );
    builder.line_to(x, y + radius);
    builder.cubic_to(x, y + radius - k, x + radius - k, y, x + radius, y);
    builder.close();
    builder.finish().expect("non-empty rounded rect")
}

pub fn card_path(rect: &Rect, skew: f32, radius: f32) -> Path {
    let w = if rect.w.is_finite() && rect.w > 0.0 {
        rect.w
    } else {
        1.0
    };
    let h = if rect.h.is_finite() && rect.h > 0.0 {
        rect.h
    } else {
        1.0
    };
    let sk = if skew.is_finite() {
        skew.abs().min(w - 1.0).max(0.0)
    } else {
        0.0
    };
    let radius = if radius.is_finite() {
        radius.max(0.0)
    } else {
        0.0
    };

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

pub fn fill_circle(pixmap: &mut Pixmap, cx: f32, cy: f32, radius: f32, color: impl Into<SkColor>) {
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
        pixmap.fill_rect(target, &paint, paint_transform(), None);
    }
}

fn fill_path_color_masked(pixmap: &mut Pixmap, path: &Path, color: SkColor, mask: Option<&Mask>) {
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    pixmap.fill_path(path, &paint, FillRule::Winding, paint_transform(), mask);
}

pub fn stroke_path(pixmap: &mut Pixmap, path: &Path, color: Color, width: f32) {
    let mut paint = Paint::default();
    paint.set_color(color.to_skia());
    paint.anti_alias = true;
    let stroke = Stroke {
        width,
        ..Stroke::default()
    };
    pixmap.stroke_path(path, &paint, &stroke, paint_transform(), None);
}

pub(crate) fn elide_middle_with<F>(value: &str, max_width: f32, measure: F) -> String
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
        let left_count = keep.div_ceil(2);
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
        let mid = (low + high).div_ceil(2);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elide_terminates_on_narrow_widths() {
        let measure = |s: &str| s.chars().count() as f32 * 10.0;
        assert_eq!(
            elide_middle_with("abcdefghijklmnopqrstuvwxyz", 5.0, measure),
            "…"
        );
        assert_eq!(
            elide_middle_with("abcdefghijklmnopqrstuvwxyz", -10.0, measure),
            ""
        );
        assert_eq!(
            elide_middle_with("abcdefghijklmnopqrstuvwxyz", 0.0, measure),
            ""
        );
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

    #[test]
    fn elide_fuzz_no_panic() {
        let alphabet: Vec<char> = "abcXYZ0123 …привет🎨/\\n".chars().collect();
        let measure = |s: &str| s.chars().count() as f32 * 7.0;
        let mut seed = 0x1234_5678u64;
        for _ in 0..500 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let len = (seed >> 33) as usize % 80;
            let mut value = String::new();
            for _ in 0..len {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let index = (seed >> 33) as usize % alphabet.len();
                value.push(alphabet[index]);
            }
            let width = ((seed >> 17) % 250) as f32;
            let out = elide_middle_with(&value, width, measure);
            if width <= 0.0 {
                assert!(out.is_empty());
            } else if width < measure("…") {
                assert_eq!(out, "…");
            } else if measure(&value) > width {
                assert!(measure(&out) <= width, "out={out:?} width={width}");
            }
        }
    }

    #[test]
    fn swizzle_matches_scalar_for_all_tails() {
        let mut src = vec![0u8; 4096];
        for (index, byte) in src.iter_mut().enumerate() {
            *byte = (index * 37 + 11) as u8;
        }
        for pixels in [
            0usize, 1, 2, 3, 4, 5, 7, 8, 15, 16, 17, 31, 32, 33, 100, 513,
        ] {
            let len = pixels * 4;
            let mut dst = vec![0u8; len];
            swizzle_argb(&mut dst, &src[..len]);
            for pixel in 0..pixels {
                let s = &src[pixel * 4..pixel * 4 + 4];
                let d = &dst[pixel * 4..pixel * 4 + 4];
                assert_eq!(
                    [d[0], d[1], d[2], d[3]],
                    [s[2], s[1], s[0], s[3]],
                    "pixel {pixel} of {pixels}"
                );
            }
        }
    }

    #[test]
    fn blend_opaque_matches_reference() {
        let mut target = Pixmap::new(4, 4).unwrap();
        let mut source = Pixmap::new(4, 4).unwrap();
        for (i, (d, s)) in target
            .data_mut()
            .chunks_exact_mut(4)
            .zip(source.data_mut().chunks_exact_mut(4))
            .enumerate()
        {
            d.copy_from_slice(&[(i * 11) as u8, 200, 5, 255]);
            s.copy_from_slice(&[255, (i * 23) as u8, 100, 255]);
        }
        let original = target.data().to_vec();
        let source_bytes = source.data().to_vec();
        blend_opaque(&mut target, &source, 0.5);
        for (i, (d, o)) in target
            .data()
            .chunks_exact(4)
            .zip(original.chunks_exact(4))
            .enumerate()
        {
            for channel in 0..4 {
                let expected = (u32::from(source_bytes[i * 4 + channel]) * 128
                    + u32::from(o[channel]) * 127
                    + 127)
                    / 255;
                assert_eq!(d[channel], expected as u8, "pixel {i} channel {channel}");
            }
        }
    }

    fn golden_ui(view: ViewMode) -> UiState {
        let mut ui = UiState::new();
        ui.theme = Theme::fallback("dark");
        ui.wallpaper_dir = "/tmp/wallpapers".to_string();
        ui.all = (0..6)
            .map(|i| Item {
                path: PathBuf::from(format!("/tmp/wallpapers/{i:02}-sample.png")),
                name: format!("{i:02}-sample.png"),
                sort_key: format!("{i:02}-sample.png"),
                thumb: PathBuf::from(format!("/tmp/thumbs/{i:02}.jpg")),
                cache_key: 100 + i as u64,
                modified: 100 + i as u64,
                category: (i % 9) + 1,
                classified: true,
            })
            .collect();
        let current = ui.all[2].path.clone();
        ui.current = Some(current.clone());
        ui.view = view;
        ui.rebuild(Some(current));
        ui.selected = 2;
        ui.remember_selection();
        ui
    }

    fn golden_scene<'a>(thumbs: &'a HashMap<PathBuf, Pixmap>) -> Scene<'a> {
        Scene {
            thumbs,
            current_image: None,
            background: None,
            background_fade: None,
            card_x: None,
            animating: false,
            grid_scroll: None,
        }
    }

    fn check_golden(view: ViewMode, name: &str) {
        let mut renderer = Renderer::new();
        if !renderer.text.font_ok() {
            eprintln!("golden {name}: skipped (DejaVu Sans not available)");
            return;
        }
        let ui = golden_ui(view);
        let thumbs = HashMap::new();
        let scene = golden_scene(&thumbs);
        let pixmap = renderer.render_scaled(640, 360, 1.0, &ui, &scene).unwrap();
        assert_eq!((pixmap.width(), pixmap.height()), (640, 360));
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/golden")
            .join(name);
        if std::env::var_os("WP_BLESS_GOLDEN").is_some() {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            pixmap.save_png(&path).unwrap();
            return;
        }
        let bytes = std::fs::read(&path)
            .unwrap_or_else(|err| panic!("missing golden {}: {err}", path.display()));
        let decoded = image::load_from_memory(&bytes).unwrap().to_rgba8();
        assert_eq!(decoded.as_raw().as_slice(), pixmap.data());
    }

    #[test]
    fn golden_carousel() {
        check_golden(ViewMode::Carousel, "carousel-dark-640x360.png");
    }

    #[test]
    fn golden_grid() {
        check_golden(ViewMode::Grid, "grid-dark-640x360.png");
    }

    #[test]
    fn render_scale_doubles_canvas() {
        let mut renderer = Renderer::new();
        let ui = golden_ui(ViewMode::Carousel);
        let thumbs = HashMap::new();
        let scene = golden_scene(&thumbs);
        let small = renderer.render_scaled(320, 180, 1.0, &ui, &scene).unwrap();
        let large = renderer.render_scaled(320, 180, 2.0, &ui, &scene).unwrap();
        assert_eq!((small.width(), small.height()), (320, 180));
        assert_eq!((large.width(), large.height()), (640, 360));
        assert!(large.data().iter().any(|&byte| byte != 0));
    }

    fn process_rss_mb() -> Option<f64> {
        let text = std::fs::read_to_string("/proc/self/status").ok()?;
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                let kb: f64 = rest.split_whitespace().next()?.parse().ok()?;
                return Some(kb / 1024.0);
            }
        }
        None
    }

    #[test]
    fn render_memory_budget() {
        let mut renderer = Renderer::new();
        let ui = golden_ui(ViewMode::Grid);
        let thumbs = HashMap::new();
        let scene = golden_scene(&thumbs);
        for _ in 0..6 {
            let _ = renderer.render_scaled(960, 540, 1.0, &ui, &scene).unwrap();
        }
        if let Some(rss_mb) = process_rss_mb() {
            let budget = if cfg!(debug_assertions) { 400.0 } else { 200.0 };
            assert!(
                rss_mb < budget,
                "test process RSS {rss_mb:.1} MB exceeds budget {budget:.0} MB"
            );
        }
    }

    #[test]
    fn ui_canvas_size_matches_physical_dims() {
        for (w, h) in [
            (1920u32, 1080u32),
            (1366, 768),
            (800, 600),
            (720, 1280),
            (640, 360),
            (2560, 1440),
            (3840, 2160),
        ] {
            for scale in [1.0f32, 1.25, 1.5, 2.0] {
                let (ui_w, ui_h) = ui_canvas_size(w, h, scale);
                let total = normalize_scale(scale * UI_ZOOM);
                let canvas = physical_size(ui_w, ui_h, total);
                let expected = physical_size(w, h, scale);
                assert_eq!(render_canvas_size(w, h, scale), canvas);
                assert!(
                    (canvas.0 as i32 - expected.0 as i32).abs() <= 1
                        && (canvas.1 as i32 - expected.1 as i32).abs() <= 1,
                    "size {w}x{h} scale {scale}: canvas {canvas:?} vs expected {expected:?}"
                );
                assert!(ui_w >= 1 && ui_h >= 1);
            }
        }
    }

    #[test]
    fn layered_frames_match_full_render() {
        let mut full_renderer = Renderer::new();
        let mut layered = Renderer::new();
        let mut ui = golden_ui(ViewMode::Grid);
        let thumbs = HashMap::new();
        let scene = golden_scene(&thumbs);
        let mut target = Pixmap::new(640, 360).unwrap();

        fn compare(
            full: &mut Renderer,
            layered: &mut Renderer,
            target: &mut Pixmap,
            ui: &UiState,
            scene: &Scene,
        ) -> FrameUpdate {
            let expected = full.render_scaled(640, 360, 1.0, ui, scene).unwrap();
            let update = layered
                .render_layered(target, 640, 360, 1.0, ui, scene)
                .unwrap();
            let mut max_diff = 0i32;
            for (a, b) in expected.data().iter().zip(target.data().iter()) {
                max_diff = max_diff.max((i32::from(*a) - i32::from(*b)).abs());
            }
            assert!(
                max_diff <= 2,
                "layered frame differs from full render (max diff {max_diff})"
            );
            update
        }

        let update = compare(&mut full_renderer, &mut layered, &mut target, &ui, &scene);
        assert!(matches!(update, FrameUpdate::Full));

        ui.hover = Hover::GridButton;
        ui.hover_t = 1.0;
        let update = compare(&mut full_renderer, &mut layered, &mut target, &ui, &scene);
        match update {
            FrameUpdate::Rects(rects) => {
                let area: u64 = rects.iter().map(|r| u64::from(r.w) * u64::from(r.h)).sum();
                assert!(area < 640 * 360 / 2, "expected small damage, got {rects:?}");
            }
            other => panic!("expected partial damage for hover, got {other:?}"),
        }

        ui.hover = Hover::Tile(1);
        let _ = compare(&mut full_renderer, &mut layered, &mut target, &ui, &scene);

        ui.query = "0".to_string();
        ui.caret = 1;
        let _ = compare(&mut full_renderer, &mut layered, &mut target, &ui, &scene);

        ui.message = Some("Tags saved".to_string());
        let _ = compare(&mut full_renderer, &mut layered, &mut target, &ui, &scene);
        ui.message = None;
        let _ = compare(&mut full_renderer, &mut layered, &mut target, &ui, &scene);

        ui.favorites.insert("02-sample.png".to_string());
        let _ = compare(&mut full_renderer, &mut layered, &mut target, &ui, &scene);

        ui.view = ViewMode::Carousel;
        ui.hover = Hover::None;
        let _ = compare(&mut full_renderer, &mut layered, &mut target, &ui, &scene);

        ui.show_help = true;
        let update = compare(&mut full_renderer, &mut layered, &mut target, &ui, &scene);
        assert!(matches!(update, FrameUpdate::Full));
        ui.show_help = false;
        let update = compare(&mut full_renderer, &mut layered, &mut target, &ui, &scene);
        assert!(matches!(update, FrameUpdate::Full));

        ui.tag_edit = Some(crate::ui::TagEdit {
            name: "02-sample.png".to_string(),
            input: "sky, blue".to_string(),
            caret: 9,
        });
        let update = compare(&mut full_renderer, &mut layered, &mut target, &ui, &scene);
        assert!(matches!(update, FrameUpdate::Full));
    }

    #[test]
    fn damage_fallback_renders_full() {
        let mut renderer = Renderer::new();
        renderer.damage_enabled = false;
        let ui = golden_ui(ViewMode::Grid);
        let thumbs = HashMap::new();
        let scene = golden_scene(&thumbs);
        let expected = renderer.render_scaled(640, 360, 1.0, &ui, &scene).unwrap();
        let mut target = Pixmap::new(640, 360).unwrap();
        let update = renderer
            .render_layered(&mut target, 640, 360, 1.0, &ui, &scene)
            .unwrap();
        assert!(matches!(update, FrameUpdate::Full));
        let max_diff = expected
            .data()
            .iter()
            .zip(target.data().iter())
            .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
            .max()
            .unwrap_or(0);
        assert!(
            max_diff <= 2,
            "fallback differs from full render: {max_diff}"
        );
    }

    #[test]
    fn render_performance_budget() {
        let mut renderer = Renderer::new();
        let ui = golden_ui(ViewMode::Grid);
        let thumbs = HashMap::new();
        let scene = golden_scene(&thumbs);
        let _ = renderer.render_scaled(960, 540, 1.0, &ui, &scene);
        let started = std::time::Instant::now();
        let frames = 8usize;
        for _ in 0..frames {
            let _ = renderer.render_scaled(960, 540, 1.0, &ui, &scene).unwrap();
        }
        let average_ms = started.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        let budget = if cfg!(debug_assertions) { 500.0 } else { 80.0 };
        assert!(
            average_ms < budget,
            "average {average_ms:.1} ms/frame exceeds budget {budget:.0} ms"
        );
    }
}
