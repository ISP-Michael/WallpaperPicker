use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::library::SortMode;
use crate::theme::{CATEGORIES, Theme};
use crate::wallpapers::{self, Item, ScanOutcome};

#[derive(Clone, Copy, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    Carousel,
    Grid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    List,
    Search,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hover {
    None,
    Label,
    GridButton,
    Refresh,
    Random,
    Theme,
    Dot(usize),
    Search,
    SearchClear,
    Close,
    Card(usize),
    Tile(usize),
    Retry,
}

pub struct BarLayout {
    pub rect: Rect,
    pub label: Rect,
    pub separators: [Rect; 4],
    pub grid_button: Rect,
    pub refresh: Rect,
    pub random: Rect,
    pub theme: Rect,
    pub dots: [Rect; 10],
    pub search: Rect,
    pub close: Rect,
}

pub struct CarouselLayout {
    pub y: f32,
    pub height: f32,
    pub left: f32,
    pub current_w: f32,
    pub slice_w: f32,
    pub spacing: f32,
    pub skew: f32,
}

impl CarouselLayout {
    pub fn card_x(&self, delta: i32) -> f32 {
        let step = self.slice_w + self.spacing;
        if delta == 0 {
            self.left
        } else if delta < 0 {
            self.left + delta as f32 * step
        } else {
            self.left + self.current_w + self.spacing + (delta - 1) as f32 * step
        }
    }

    pub fn card_rect_at(&self, delta: i32, x: f32) -> Rect {
        let width = if delta == 0 {
            self.current_w
        } else {
            self.slice_w
        };
        Rect {
            x,
            y: self.y,
            w: width,
            h: self.height,
        }
    }

    #[allow(dead_code)]
    pub fn card_rect(&self, delta: i32) -> Rect {
        self.card_rect_at(delta, self.card_x(delta))
    }

    pub fn contains_at(&self, delta: i32, card_x: f32, x: f32, y: f32) -> bool {
        let rect = self.card_rect_at(delta, card_x);
        if y < rect.y || y >= rect.bottom() {
            return false;
        }
        let t = ((y - rect.y) / rect.h).clamp(0.0, 1.0);
        let left = rect.x + self.skew * (1.0 - t);
        let right = rect.x + rect.w - self.skew * t;
        x >= left && x <= right
    }

    #[allow(dead_code)]
    pub fn contains(&self, delta: i32, x: f32, y: f32) -> bool {
        self.contains_at(delta, self.card_x(delta), x, y)
    }
}

pub struct GridLayout {
    pub rect: Rect,
    pub cell_w: f32,
    pub cell_h: f32,
    pub cols: usize,
    pub rows_visible: usize,
    pub scroll_row: usize,
}

impl GridLayout {
    #[allow(dead_code)]
    pub fn tile_rect(&self, index: usize) -> Option<Rect> {
        let cols = self.cols.max(1);
        let row = index / cols;
        let col = index % cols;
        if self.cell_w <= 0.0 || self.cell_h <= 0.0 {
            return None;
        }
        let visible_row = row.checked_sub(self.scroll_row)?;
        let y = self.rect.y + visible_row as f32 * self.cell_h;
        let h = self.cell_h - 12.0;
        if h <= 0.0 || y + h <= self.rect.y || y >= self.rect.bottom() {
            return None;
        }
        Some(Rect {
            x: self.rect.x + col as f32 * self.cell_w,
            y,
            w: self.cell_w - 12.0,
            h,
        })
    }
}

pub struct Frame {
    pub width: f32,
    pub bar: BarLayout,
    pub carousel: CarouselLayout,
    pub grid: GridLayout,
    pub retry: Rect,
    pub grid_scroll: Option<f32>,
}

fn padded(rect: Rect, pad: f32) -> Rect {
    Rect {
        x: rect.x - pad,
        y: rect.y - pad,
        w: rect.w + pad * 2.0,
        h: rect.h + pad * 2.0,
    }
}

pub fn search_clear_rect(frame: &Frame) -> Rect {
    let search = frame.bar.search;
    let scale = (search.w / 200.0).clamp(0.55, 1.0);
    Rect {
        x: search.right() - 24.0 * scale,
        y: search.y,
        w: 24.0 * scale,
        h: search.h,
    }
}

impl Frame {
    pub fn bar_hover(&self, x: f32, y: f32) -> Option<Hover> {
        let bar = &self.bar;
        let in_bar = padded(bar.rect, 3.0).contains(x, y);
        if !in_bar {
            return None;
        }
        // Enlarged hit targets (36 px tall buttons, at least 12 px reach for dots).
        if padded(bar.label, 3.0).contains(x, y) {
            return Some(Hover::Label);
        }
        if padded(bar.grid_button, 3.0).contains(x, y) {
            return Some(Hover::GridButton);
        }
        if padded(bar.refresh, 3.0).contains(x, y) {
            return Some(Hover::Refresh);
        }
        if padded(bar.random, 3.0).contains(x, y) {
            return Some(Hover::Random);
        }
        if padded(bar.theme, 3.0).contains(x, y) {
            return Some(Hover::Theme);
        }
        if padded(bar.search, 3.0).contains(x, y) {
            return Some(Hover::Search);
        }
        if padded(bar.close, 3.0).contains(x, y) {
            return Some(Hover::Close);
        }
        let mut nearest: Option<(usize, f32)> = None;
        for (index, dot) in bar.dots.iter().enumerate() {
            let (cx, cy) = dot.center();
            let reach = (dot.w.max(dot.h) * 0.5 + 3.0).max(12.0);
            if (x - cx).abs() <= reach && (y - cy).abs() <= reach {
                let distance = (x - cx).abs();
                if nearest.map(|(_, best)| distance < best).unwrap_or(true) {
                    nearest = Some((index, distance));
                }
            }
        }
        if let Some((index, _)) = nearest {
            return Some(Hover::Dot(index));
        }
        Some(Hover::None)
    }

    pub fn content_contains(&self, x: f32, y: f32, view: ViewMode) -> bool {
        if self.bar.rect.contains(x, y) || self.retry.contains(x, y) {
            return true;
        }
        match view {
            ViewMode::Grid => self.grid.rect.contains(x, y),
            ViewMode::Carousel => {
                y >= self.carousel.y
                    && y < self.carousel.y + self.carousel.height
                    && x >= 0.0
                    && x <= self.width
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct TagEdit {
    pub name: String,
    pub input: String,
    pub caret: usize,
}

pub struct UiState {
    pub theme: Theme,
    pub all: Vec<Item>,
    pub filtered: Vec<usize>,
    pub selected: usize,
    pub favorites: HashSet<String>,
    pub tags: HashMap<String, Vec<String>>,
    pub sort: SortMode,
    pub tag_edit: Option<TagEdit>,
    pub remembered: Option<PathBuf>,
    pub query: String,
    pub caret: usize,
    pub color_filter: usize,
    pub current: Option<PathBuf>,
    pub view: ViewMode,
    pub focus: Focus,
    pub message: Option<String>,
    pub scroll_row: usize,
    pub hover: Hover,
    pub hover_t: f32,
    pub select_t: f32,
    pub show_help: bool,
    pub theme_busy: bool,
    pub loading: bool,
    pub selection: Option<(usize, usize)>,
    pub selection_anchor: Option<usize>,
    pub clipboard: String,
    pub wallpaper_dir: String,
    pub scan_error: Option<String>,
}

fn compare_items(a: &Item, b: &Item, favorites: &HashSet<String>, sort: SortMode) -> Ordering {
    let by_name = || {
        a.sort_key
            .cmp(&b.sort_key)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.path.cmp(&b.path))
    };
    match sort {
        SortMode::Name => by_name(),
        SortMode::NameDesc => by_name().reverse(),
        SortMode::Recent => b.modified.cmp(&a.modified).then_with(by_name),
        SortMode::Favorites => {
            let fav_a = favorites.contains(&a.name);
            let fav_b = favorites.contains(&b.name);
            fav_b.cmp(&fav_a).then_with(by_name)
        }
    }
}

impl UiState {
    pub fn new() -> Self {
        Self {
            theme: Theme::fallback("dark"),
            all: Vec::new(),
            filtered: Vec::new(),
            selected: 0,
            favorites: HashSet::new(),
            tags: HashMap::new(),
            sort: SortMode::Name,
            tag_edit: None,
            remembered: None,
            query: String::new(),
            caret: 0,
            color_filter: 0,
            current: None,
            view: ViewMode::Carousel,
            focus: Focus::List,
            message: None,
            scroll_row: 0,
            hover: Hover::None,
            hover_t: 1.0,
            select_t: 1.0,
            show_help: false,
            theme_busy: false,
            loading: false,
            selection: None,
            selection_anchor: None,
            clipboard: String::new(),
            wallpaper_dir: String::new(),
            scan_error: None,
        }
    }

    pub fn clear_for_open(&mut self) {
        self.query.clear();
        self.caret = 0;
        self.selection = None;
        self.selection_anchor = None;
        self.color_filter = 0;
        self.focus = Focus::List;
        self.message = None;
        self.hover = Hover::None;
        self.hover_t = 1.0;
        self.select_t = 1.0;
        self.show_help = false;
        self.tag_edit = None;
        self.remembered = None;
        self.scroll_row = 0;
    }

    pub fn apply_library(
        &mut self,
        theme: Theme,
        dir: String,
        mut outcome: ScanOutcome,
        current: Option<PathBuf>,
        select_current: bool,
    ) {
        for item in &mut outcome.items {
            if let Some(category) = wallpapers::cached_category(item) {
                item.category = category;
                item.classified = true;
            }
        }
        let keep = self.remembered.clone().or_else(|| self.selected_path());
        self.theme = theme;
        self.wallpaper_dir = dir;
        self.scan_error = outcome.error;
        self.all = outcome.items;
        self.current = current;
        self.rebuild(keep);
        if select_current {
            self.select_current();
        }
    }

    pub fn rebuild(&mut self, keep: Option<PathBuf>) {
        let desired = keep.or_else(|| self.remembered.clone());
        let mut text_tokens = Vec::new();
        let mut tag_tokens = Vec::new();
        let mut want_favorite = false;
        for token in self.query.split_whitespace() {
            let lower = token.to_lowercase();
            if lower == "#fav" || lower == "is:fav" || lower == "is:favorite" {
                want_favorite = true;
            } else if let Some(tag) = lower.strip_prefix('#') {
                if !tag.is_empty() {
                    tag_tokens.push(tag.to_string());
                }
            } else {
                text_tokens.push(lower);
            }
        }

        self.filtered = self
            .all
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                let color_ok = self.color_filter == 0 || item.category == self.color_filter;
                let text_ok = if text_tokens.is_empty() {
                    true
                } else {
                    text_tokens
                        .iter()
                        .all(|token| item.sort_key.contains(token))
                };
                let favorite_ok = !want_favorite || self.favorites.contains(&item.name);
                let tags_ok = tag_tokens.iter().all(|wanted| {
                    self.tags
                        .get(&item.name)
                        .is_some_and(|tags| tags.iter().any(|tag| tag == wanted))
                });
                color_ok && text_ok && favorite_ok && tags_ok
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        let favorites = &self.favorites;
        let sort = self.sort;
        self.filtered
            .sort_by(|&a, &b| compare_items(&self.all[a], &self.all[b], favorites, sort));

        let mut selected = desired.and_then(|path| {
            self.filtered
                .iter()
                .position(|&index| self.all[index].path == path)
        });

        if selected.is_none() {
            selected = self.current.as_ref().and_then(|path| {
                self.filtered
                    .iter()
                    .position(|&index| &self.all[index].path == path)
            });
        }

        let max = self.filtered.len().saturating_sub(1);
        self.selected = selected.unwrap_or(0).min(max);
    }

    pub fn set_query(&mut self, query: String) {
        self.caret = query.chars().count();
        self.query = query;
        self.selection = None;
        self.selection_anchor = None;
        let keep = self.selected_path().or_else(|| self.remembered.clone());
        self.rebuild(keep);
    }

    pub fn set_query_at(&mut self, query: String, caret: usize) {
        self.query = query;
        self.caret = caret.min(self.query.chars().count());
        self.selection = None;
        self.selection_anchor = None;
        let keep = self.selected_path().or_else(|| self.remembered.clone());
        self.rebuild(keep);
    }

    pub fn set_filter(&mut self, index: usize) {
        if index == self.color_filter {
            return;
        }
        self.color_filter = index.min(CATEGORIES.len() - 1);
        let keep = self.selected_path().or_else(|| self.remembered.clone());
        self.rebuild(keep);
    }

    pub fn cycle_filter(&mut self, direction: i32) {
        let len = CATEGORIES.len() as i32;
        let next = (self.color_filter as i32 + direction).rem_euclid(len) as usize;
        self.set_filter(next);
    }

    pub fn reset_filters(&mut self) {
        self.query.clear();
        self.caret = 0;
        self.selection = None;
        self.selection_anchor = None;
        self.color_filter = 0;
        let keep = self.remembered.clone();
        self.rebuild(keep);
    }

    pub fn grid_page(&mut self, direction: i32, cols: usize, rows_visible: usize) {
        let len = self.filtered.len();
        if len == 0 || cols == 0 {
            return;
        }
        let rows_visible = rows_visible.max(1) as i32;
        let current = self.selected.min(len - 1);
        let row = current / cols;
        let col = current % cols;
        let last_row = (len - 1) / cols;
        let target_row = (row as i32 + direction * rows_visible).clamp(0, last_row as i32) as usize;
        let last_col = (len - 1) % cols;
        let target_col = if target_row == last_row {
            col.min(last_col)
        } else {
            col.min(cols - 1)
        };
        self.selected = target_row * cols + target_col;
        self.remember_selection();
    }

    pub fn selected_item(&self) -> Option<&Item> {
        let index = *self.filtered.get(self.selected)?;
        self.all.get(index)
    }

    pub fn selected_path(&self) -> Option<PathBuf> {
        self.selected_item().map(|item| item.path.clone())
    }

    pub fn remember_selection(&mut self) {
        if let Some(item) = self.selected_item() {
            self.remembered = Some(item.path.clone());
        }
    }

    pub fn select_current(&mut self) {
        let Some(current) = &self.current else {
            return;
        };
        if let Some(position) = self
            .filtered
            .iter()
            .position(|&index| &self.all[index].path == current)
        {
            self.selected = position;
            self.remembered = Some(current.clone());
        }
    }

    pub fn step(&mut self, delta: i32) {
        let len = self.filtered.len();
        if len == 0 {
            return;
        }
        self.selected = (self.selected as i32 + delta).rem_euclid(len as i32) as usize;
        self.remember_selection();
    }

    pub fn toggle_view(&mut self) {
        self.view = match self.view {
            ViewMode::Carousel => ViewMode::Grid,
            ViewMode::Grid => ViewMode::Carousel,
        };
        self.focus = Focus::List;
    }

    pub fn move_grid(&mut self, dx: i32, dy: i32, cols: usize) {
        let len = self.filtered.len();
        if len == 0 || cols == 0 {
            return;
        }
        let mut index = self.selected.min(len - 1);
        if dx > 0 {
            if index + 1 < len {
                index += 1;
            }
        } else if dx < 0 {
            index = index.saturating_sub(1);
        } else if dy > 0 {
            let row = index / cols;
            let col = index % cols;
            let next = index + cols;
            if next < len {
                index = next;
            } else {
                let last_row = (len - 1) / cols;
                if row < last_row {
                    let last_col = (len - 1) % cols;
                    index = last_row * cols + col.min(last_col);
                }
            }
        } else if dy < 0 && index >= cols {
            index -= cols;
        }
        self.selected = index.min(len - 1);
        self.remember_selection();
    }

    pub fn grid_home_end(&mut self, cols: usize, end: bool) {
        let len = self.filtered.len();
        if len == 0 || cols == 0 {
            return;
        }
        let row = self.selected.min(len - 1) / cols;
        let row_start = row * cols;
        let row_len = (len - row_start).min(cols);
        self.selected = if end {
            row_start + row_len.saturating_sub(1)
        } else {
            row_start
        };
        self.remember_selection();
    }

    pub fn ensure_grid_visible(&mut self, grid: &GridLayout) {
        let cols = grid.cols.max(1);
        let total_rows = self.filtered.len().div_ceil(cols);
        let max_top = total_rows.saturating_sub(grid.rows_visible);
        let mut scroll = grid.scroll_row.min(max_top);
        if self.filtered.is_empty() {
            self.scroll_row = 0;
            return;
        }
        let row = (self.selected / cols).min(total_rows.saturating_sub(1));
        if row < scroll {
            scroll = row;
        } else if row >= scroll + grid.rows_visible {
            scroll = row + 1 - grid.rows_visible;
        }
        self.scroll_row = scroll.min(max_top);
    }

    pub fn scroll_grid(&mut self, direction: i32, grid: &GridLayout, count: usize) {
        let cols = grid.cols.max(1);
        let total_rows = count.div_ceil(cols);
        let max_top = total_rows.saturating_sub(grid.rows_visible);
        self.scroll_row = (self.scroll_row as i32 + direction).clamp(0, max_top as i32) as usize;
        if count == 0 {
            return;
        }
        let cols = grid.cols.max(1);
        let last_row = (count - 1) / cols;
        let last_col = (count - 1) % cols;
        let mut row = (self.selected / cols).min(last_row);
        let mut col = (self.selected % cols).min(cols - 1);
        if row < self.scroll_row {
            row = self.scroll_row;
            if row == last_row {
                col = col.min(last_col);
            }
        } else if row >= self.scroll_row + grid.rows_visible {
            row = (self.scroll_row + grid.rows_visible - 1).min(last_row);
            if row == last_row {
                col = col.min(last_col);
            }
        }
        self.selected = (row * cols + col).min(count - 1);
        self.remember_selection();
    }

    pub fn visible_carousel(&self) -> Vec<(usize, i32)> {
        let len = self.filtered.len();
        if len == 0 {
            return Vec::new();
        }
        let half = (len / 2) as i32;
        let min_delta = if len % 2 == 0 { -(half - 1) } else { -half };
        let max_delta = half;
        let low = min_delta.max(-4);
        let high = max_delta.min(4);
        let mut out = Vec::with_capacity((high - low + 1) as usize);
        for delta in low..=high {
            let index = (self.selected as i32 + delta).rem_euclid(len as i32) as usize;
            out.push((index, delta));
        }
        out.sort_by_key(|(_, delta)| delta.abs());
        out
    }

    pub fn frame(&self, width: u32, height: u32) -> Frame {
        let width = width as f32;
        let height = height as f32;

        let list_h = (height - 250.0).clamp(140.0, 420.0);
        let current_w = (width - 120.0).clamp(320.0, 900.0);
        let bar_h = 46.0;
        let gap = 26.0;
        let bottom = 34.0;
        let container_h = bar_h + gap + list_h + bottom;
        let container_y = ((height - container_h) / 2.0).max(0.0);

        let natural_w = 841.0f32;
        let scale = ((width - 24.0).min(natural_w) / natural_w).clamp(0.3, 1.0);
        let sw = |value: f32| value * scale;
        let bar_w = sw(natural_w);
        let bar_x = (width - bar_w) / 2.0;
        let mut x = bar_x + sw(12.0);
        let mid28 = container_y + (bar_h - 28.0) / 2.0;
        let mid30 = container_y + (bar_h - 30.0) / 2.0;
        let mid34 = container_y + (bar_h - 34.0) / 2.0;
        let sep_y = container_y + 13.0;

        let label = Rect {
            x,
            y: mid28,
            w: sw(86.0),
            h: 28.0,
        };
        x += sw(86.0) + sw(8.0);

        let mut separators = [Rect::default(); 4];
        separators[0] = Rect {
            x,
            y: sep_y,
            w: 1.0,
            h: 20.0,
        };
        x += 1.0 + sw(8.0);

        let grid_button = Rect {
            x,
            y: mid34,
            w: sw(34.0).max(18.0),
            h: 34.0,
        };
        x += grid_button.w + sw(8.0);

        let refresh = Rect {
            x,
            y: mid30,
            w: sw(30.0).max(18.0),
            h: 30.0,
        };
        x += refresh.w + sw(8.0);

        let random = Rect {
            x,
            y: mid30,
            w: sw(30.0).max(18.0),
            h: 30.0,
        };
        x += random.w + sw(8.0);

        let theme = Rect {
            x,
            y: mid28,
            w: sw(90.0),
            h: 28.0,
        };
        x += theme.w + sw(8.0);

        separators[1] = Rect {
            x,
            y: sep_y,
            w: 1.0,
            h: 20.0,
        };
        x += 1.0 + sw(8.0);

        let mut dots = [Rect::default(); 10];
        let dot_step = sw(23.0);
        let dot_size = sw(18.0);
        for (index, dot) in dots.iter_mut().enumerate() {
            *dot = Rect {
                x: x + index as f32 * dot_step,
                y: container_y + (bar_h - 18.0) / 2.0,
                w: dot_size,
                h: 18.0,
            };
        }
        x += dot_step * 10.0 + sw(8.0) - (dot_step - dot_size);

        separators[2] = Rect {
            x,
            y: sep_y,
            w: 1.0,
            h: 20.0,
        };
        x += 1.0 + sw(8.0);

        let search = Rect {
            x,
            y: mid28,
            w: sw(200.0),
            h: 28.0,
        };
        x += search.w + sw(8.0);

        separators[3] = Rect {
            x,
            y: sep_y,
            w: 1.0,
            h: 20.0,
        };
        x += 1.0 + sw(8.0);

        let close = Rect {
            x,
            y: mid30,
            w: sw(30.0).max(18.0),
            h: 30.0,
        };

        let bar = BarLayout {
            rect: Rect {
                x: bar_x,
                y: container_y,
                w: bar_w,
                h: bar_h,
            },
            label,
            separators,
            grid_button,
            refresh,
            random,
            theme,
            dots,
            search,
            close,
        };

        let carousel_y = container_y + bar_h + gap;
        let carousel = CarouselLayout {
            y: carousel_y,
            height: list_h,
            left: (width - current_w) / 2.0,
            current_w,
            slice_w: 135.0,
            spacing: 6.0,
            skew: 30.0,
        };

        let grid_w = (width - 120.0).clamp(100.0, 1500.0);
        let cols = 5usize;
        let cell_w = ((grid_w - 48.0) / cols as f32).floor().max(1.0);
        let content_w = (cols as f32 * cell_w - 12.0).max(1.0);
        let grid_x = (width - grid_w) / 2.0 + ((grid_w - content_w) / 2.0).max(0.0);
        let grid_h = (height - container_y - 72.0 - 50.0).max(200.0);
        let cell_h = (cell_w * 9.0 / 16.0).floor() + 34.0;
        let tile_h = (cell_h - 12.0).max(1.0);
        let rows_visible = if grid_h >= tile_h {
            (((grid_h - tile_h) / cell_h).floor() as usize) + 1
        } else {
            1
        };
        let grid = GridLayout {
            rect: Rect {
                x: grid_x,
                y: carousel_y,
                w: content_w,
                h: grid_h,
            },
            cell_w,
            cell_h,
            cols,
            rows_visible: rows_visible.max(1),
            scroll_row: self.scroll_row,
        };

        let retry = Rect {
            x: width / 2.0 - 48.0,
            y: carousel_y + 150.0,
            w: 96.0,
            h: 34.0,
        };

        Frame {
            width,
            bar,
            carousel,
            grid,
            retry,
            grid_scroll: None,
        }
    }

    pub fn hit_with<F>(&self, frame: &Frame, x: f32, y: f32, card_x: F) -> Hover
    where
        F: Fn(u64, i32) -> f32,
    {
        if !self.query.is_empty() && search_clear_rect(frame).contains(x, y) {
            return Hover::SearchClear;
        }
        if let Some(hover) = frame.bar_hover(x, y) {
            return hover;
        }

        match self.view {
            ViewMode::Carousel => {
                for (index, delta) in self.visible_carousel() {
                    let Some(&item_index) = self.filtered.get(index) else {
                        continue;
                    };
                    let item = &self.all[item_index];
                    let cx = card_x(item.cache_key, delta);
                    if frame.carousel.contains_at(delta, cx, x, y) {
                        return Hover::Card(index);
                    }
                }
            }
            ViewMode::Grid => {
                if frame.grid.rect.contains(x, y)
                    && frame.grid.cell_w > 0.0
                    && frame.grid.cell_h > 0.0
                {
                    let visual = frame.grid_scroll.unwrap_or(frame.grid.scroll_row as f32);
                    let local_x = x - frame.grid.rect.x;
                    let local_y = y - frame.grid.rect.y;
                    if local_x >= 0.0 && local_y >= 0.0 {
                        let col = (local_x / frame.grid.cell_w).floor() as usize;
                        let row_f = local_y / frame.grid.cell_h + visual;
                        if row_f >= 0.0 && col < frame.grid.cols {
                            let row = row_f.floor() as usize;
                            let index = row * frame.grid.cols + col;
                            if index < self.filtered.len() {
                                let tile_x = frame.grid.rect.x + col as f32 * frame.grid.cell_w;
                                let tile_y =
                                    frame.grid.rect.y + (row as f32 - visual) * frame.grid.cell_h;
                                let tile_w = frame.grid.cell_w - 12.0;
                                let tile_h = frame.grid.cell_h - 12.0;
                                if x >= tile_x
                                    && x < tile_x + tile_w
                                    && y >= tile_y
                                    && y < tile_y + tile_h
                                {
                                    return Hover::Tile(index);
                                }
                            }
                        }
                    }
                }
            }
        }

        if self.filtered.is_empty() && frame.retry.contains(x, y) {
            return Hover::Retry;
        }

        Hover::None
    }

    #[allow(dead_code)]
    pub fn hit(&self, frame: &Frame, x: f32, y: f32) -> Hover {
        self.hit_with(frame, x, y, |_id, delta| frame.carousel.card_x(delta))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(i: usize) -> Item {
        Item {
            path: PathBuf::from(format!("/tmp/wallpapers/{i:02}.jpg")),
            name: format!("{i:02}.jpg"),
            sort_key: format!("{i:02}.jpg"),
            thumb: PathBuf::from(format!("/tmp/thumbs/{i:02}.jpg")),
            cache_key: i as u64,
            modified: (100 - i) as u64,
            category: (i % 9) + 1,
            classified: true,
        }
    }

    fn ui_with(n: usize) -> UiState {
        let mut ui = UiState::new();
        ui.all = (0..n).map(item).collect();
        ui.rebuild(None);
        ui
    }

    #[test]
    fn capsule_fits_narrow_screens() {
        for (w, h) in [(1920u32, 1080u32), (1366, 768), (800, 600), (720, 1280)] {
            let ui = ui_with(18);
            let frame = ui.frame(w, h);
            assert!(frame.bar.rect.x >= 0.0, "{w}x{h} bar x");
            assert!(frame.bar.rect.right() <= w as f32, "{w}x{h} bar right");
            assert!(frame.bar.close.right() <= w as f32, "{w}x{h} close");
            assert!(frame.bar.close.x >= 0.0, "{w}x{h} close x");
        }
        let frame = ui_with(18).frame(1920, 1080);
        assert!((frame.bar.rect.w - 841.0).abs() < 0.01);
        assert!((frame.bar.rect.x - 539.5).abs() < 0.01);
    }

    #[test]
    fn grid_hit_does_not_use_area_below_grid() {
        let mut ui = ui_with(18);
        ui.view = ViewMode::Grid;
        let frame = ui.frame(1366, 768);
        let hit = ui.hit(&frame, 100.0, frame.grid.rect.bottom() + 10.0);
        assert_eq!(hit, Hover::None);
        assert!(!frame.content_contains(100.0, frame.grid.rect.bottom() + 10.0, ui.view));
        let inside = ui.hit(&frame, frame.grid.rect.x + 40.0, frame.grid.rect.y + 40.0);
        assert_eq!(inside, Hover::Tile(0));
    }

    #[test]
    fn grid_gaps_are_content_not_close() {
        let mut ui = ui_with(18);
        ui.view = ViewMode::Grid;
        let frame = ui.frame(1920, 1080);
        let gap_x = frame.grid.rect.x + frame.grid.cell_w - 6.0;
        let gap_y = frame.grid.rect.y + 40.0;
        assert_eq!(ui.hit(&frame, gap_x, gap_y), Hover::None);
        assert!(frame.content_contains(gap_x, gap_y, ViewMode::Grid));
        assert!(!frame.content_contains(10.0, 10.0, ViewMode::Grid));
    }

    #[test]
    fn ensure_grid_visible_clamps_after_filter_shrink() {
        let mut ui = ui_with(40);
        ui.view = ViewMode::Grid;
        ui.scroll_row = 5;
        ui.selected = 0;
        ui.filtered.truncate(11);
        let frame = ui.frame(1920, 1080);
        ui.ensure_grid_visible(&frame.grid);
        let total_rows = 11usize.div_ceil(frame.grid.cols);
        let max_top = total_rows.saturating_sub(frame.grid.rows_visible);
        assert!(
            ui.scroll_row <= max_top,
            "scroll_row={} max_top={max_top}",
            ui.scroll_row
        );
        assert_eq!(ui.scroll_row, 0);
    }

    #[test]
    fn grid_hit_uses_visual_scroll_offset() {
        let mut ui = ui_with(40);
        ui.view = ViewMode::Grid;
        ui.selected = 6;
        let mut frame = ui.frame(1920, 1080);
        frame.grid_scroll = Some(0.5);
        let x = frame.grid.rect.x + 20.0;
        let y = frame.grid.rect.y + frame.grid.cell_h * 0.5 + 20.0;
        let hit = ui.hit(&frame, x, y);
        assert_eq!(hit, Hover::Tile(frame.grid.cols));
    }

    #[test]
    fn grid_tile_rect_underflow_is_safe() {
        let ui = ui_with(18);
        let mut frame = ui.frame(1920, 1080);
        frame.grid.scroll_row = 2;
        assert!(frame.grid.tile_rect(0).is_none());
    }

    #[test]
    fn rows_visible_counts_partial_tile() {
        let ui = ui_with(18);
        let frame = ui.frame(800, 600);
        assert_eq!(frame.grid.rows_visible, 4);
    }

    #[test]
    fn selection_survives_empty_filter() {
        let mut ui = ui_with(18);
        ui.selected = 12;
        ui.remember_selection();
        ui.set_query("zzz-no-match".into());
        assert!(ui.filtered.is_empty());
        assert_eq!(ui.selected, 0);
        ui.set_query(String::new());
        assert_eq!(ui.selected, 12);
    }

    #[test]
    fn grid_down_on_incomplete_row_stays_valid() {
        let mut ui = ui_with(18);
        ui.view = ViewMode::Grid;
        ui.selected = 13;
        ui.move_grid(0, 1, 5);
        assert_eq!(ui.selected, 17);
        ui.move_grid(0, 1, 5);
        assert_eq!(ui.selected, 17);
    }

    #[test]
    fn search_clear_button_only_when_query() {
        let mut ui = ui_with(18);
        let frame = ui.frame(1920, 1080);
        let clear = search_clear_rect(&frame);
        let (cx, cy) = clear.center();
        assert_eq!(ui.hit(&frame, cx, cy), Hover::Search);
        ui.set_query("blue".into());
        assert_eq!(ui.hit(&frame, cx, cy), Hover::SearchClear);
    }

    #[test]
    fn grid_page_moves_by_visible_rows() {
        let mut ui = ui_with(48);
        ui.view = ViewMode::Grid;
        let frame = ui.frame(1920, 1080);
        let rows = frame.grid.rows_visible;
        ui.selected = 0;
        ui.grid_page(1, frame.grid.cols, rows);
        assert_eq!(ui.selected, rows * frame.grid.cols);
        ui.grid_page(-1, frame.grid.cols, rows);
        assert_eq!(ui.selected, 0);
        ui.grid_page(-1, frame.grid.cols, rows);
        assert_eq!(ui.selected, 0);
    }

    #[test]
    fn set_query_clears_selection() {
        let mut ui = ui_with(18);
        ui.selection = Some((0, 2));
        ui.selection_anchor = Some(0);
        ui.set_query_at("ab".into(), 1);
        assert!(ui.selection.is_none());
        assert!(ui.selection_anchor.is_none());
        assert_eq!(ui.caret, 1);
    }

    #[test]
    fn tooltip_targets_expand_small_controls() {
        let frame = ui_with(18).frame(1920, 1080);
        let dot = frame.bar.dots[3];
        let (cx, cy) = dot.center();
        // A few pixels above the 18px circle still hit the dot (12px reach).
        assert_eq!(frame.bar_hover(cx, cy + 11.0), Some(Hover::Dot(3)));
        assert_eq!(frame.bar_hover(cx, cy + 16.0), Some(Hover::None));
    }

    #[test]
    fn favorites_and_tag_filters() {
        let mut ui = ui_with(6);
        ui.favorites.insert("02.jpg".to_string());
        ui.tags.insert(
            "04.jpg".to_string(),
            vec!["sky".to_string(), "blue".to_string()],
        );
        ui.set_query("#fav".into());
        assert_eq!(ui.filtered, vec![2]);
        ui.set_query("#sky".into());
        assert_eq!(ui.filtered, vec![4]);
        ui.set_query("#fav #sky".into());
        assert!(ui.filtered.is_empty());
        ui.set_query("03".into());
        assert_eq!(ui.filtered, vec![3]);
    }

    #[test]
    fn sort_modes_order_items() {
        let mut ui = ui_with(5);
        ui.sort = SortMode::NameDesc;
        ui.rebuild(None);
        assert_eq!(ui.filtered, vec![4, 3, 2, 1, 0]);
        ui.sort = SortMode::Recent;
        ui.rebuild(None);
        assert_eq!(ui.filtered, vec![0, 1, 2, 3, 4]);
        ui.favorites.insert("03.jpg".to_string());
        ui.sort = SortMode::Favorites;
        ui.rebuild(None);
        assert_eq!(ui.filtered[0], 3);
        assert_eq!(ui.filtered.len(), 5);
    }

    #[test]
    fn carousel_visible_no_duplicates() {
        for n in [0usize, 1, 2, 3, 5, 8, 9, 18] {
            let ui = ui_with(n);
            let vis = ui.visible_carousel();
            let mut indices: Vec<usize> = vis.iter().map(|(i, _)| *i).collect();
            indices.sort_unstable();
            indices.dedup();
            assert_eq!(indices.len(), vis.len(), "duplicates for n={n}");
            assert!(vis.iter().all(|(_, d)| d.abs() <= 4));
        }
    }
}
