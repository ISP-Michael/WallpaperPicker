use std::path::PathBuf;

use crate::config;
use crate::theme::{Theme, CATEGORIES};
use crate::wallpapers::{self, Item};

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
        let width = if delta == 0 { self.current_w } else { self.slice_w };
        Rect {
            x,
            y: self.y,
            w: width,
            h: self.height,
        }
    }

    pub fn card_rect(&self, delta: i32) -> Rect {
        self.card_rect_at(delta, self.card_x(delta))
    }

    pub fn contains(&self, delta: i32, x: f32, y: f32) -> bool {
        let rect = self.card_rect(delta);
        if y < rect.y || y >= rect.bottom() {
            return false;
        }
        let t = (y - rect.y) / rect.h;
        let left = rect.x + self.skew * (1.0 - t);
        let right = rect.x + rect.w - self.skew * t;
        x >= left && x <= right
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
    pub fn tile_rect(&self, index: usize) -> Option<Rect> {
        let row = index / self.cols.max(1);
        let col = index % self.cols.max(1);
        let y = self.rect.y + (row - self.scroll_row) as f32 * self.cell_h;
        let h = self.cell_h - 12.0;
        if y + h <= self.rect.y || y >= self.rect.bottom() {
            return None;
        }
        Some(Rect {
            x: self.rect.x + col as f32 * self.cell_w,
            y,
            w: self.cell_w - 12.0,
            h,
        })
    }

    pub fn visible_range(&self, count: usize) -> std::ops::Range<usize> {
        let start = (self.scroll_row * self.cols).min(count);
        let rows = (self.rect.h / self.cell_h).ceil() as usize + 1;
        let end = ((self.scroll_row + rows) * self.cols).min(count);
        start..end
    }
}

pub struct Frame {
    pub width: f32,
    pub bar: BarLayout,
    pub carousel: CarouselLayout,
    pub grid: GridLayout,
    pub retry: Rect,
}

impl Frame {
    pub fn bar_hover(&self, x: f32, y: f32) -> Option<Hover> {
        let bar = &self.bar;
        if !bar.rect.contains(x, y) {
            return None;
        }
        if bar.label.contains(x, y) {
            return Some(Hover::Label);
        }
        if bar.grid_button.contains(x, y) {
            return Some(Hover::GridButton);
        }
        if bar.refresh.contains(x, y) {
            return Some(Hover::Refresh);
        }
        if bar.random.contains(x, y) {
            return Some(Hover::Random);
        }
        if bar.theme.contains(x, y) {
            return Some(Hover::Theme);
        }
        for (index, dot) in bar.dots.iter().enumerate() {
            if dot.contains(x, y) {
                return Some(Hover::Dot(index));
            }
        }
        if bar.search.contains(x, y) {
            return Some(Hover::Search);
        }
        if bar.close.contains(x, y) {
            return Some(Hover::Close);
        }
        Some(Hover::None)
    }
}

pub struct UiState {
    pub theme: Theme,
    pub all: Vec<Item>,
    pub filtered: Vec<usize>,
    pub selected: usize,
    pub query: String,
    pub caret: usize,
    pub color_filter: usize,
    pub current: Option<PathBuf>,
    pub view: ViewMode,
    pub focus: Focus,
    pub message: Option<String>,
    pub scroll_row: usize,
    pub hover: Hover,
}

impl UiState {
    pub fn new() -> Self {
        Self {
            theme: Theme::default(),
            all: Vec::new(),
            filtered: Vec::new(),
            selected: 0,
            query: String::new(),
            caret: 0,
            color_filter: 0,
            current: None,
            view: ViewMode::Carousel,
            focus: Focus::List,
            message: None,
            scroll_row: 0,
            hover: Hover::None,
        }
    }

    pub fn reset_for_open(&mut self) {
        self.query.clear();
        self.caret = 0;
        self.color_filter = 0;
        self.focus = Focus::List;
        self.message = None;
        self.hover = Hover::None;
        self.reload();
        self.select_current();
        self.scroll_row = 0;
    }

    pub fn reload(&mut self) {
        let keep = self.selected_path();
        self.theme = Theme::load();
        self.all = wallpapers::scan(&config::wallpaper_dir());
        self.current = config::current_wallpaper();
        self.rebuild(keep);
    }

    pub fn rebuild(&mut self, keep: Option<PathBuf>) {
        let previous = keep.or_else(|| self.selected_path());
        let needle = self.query.trim().to_lowercase();

        self.filtered = self
            .all
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                let color_ok = self.color_filter == 0 || item.category == self.color_filter;
                let text_ok = needle.is_empty() || item.name.to_lowercase().contains(&needle);
                color_ok && text_ok
            })
            .map(|(index, _)| index)
            .collect();

        let mut selected = previous.and_then(|path| {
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

        self.selected = selected.unwrap_or(0);
        self.selected = self.selected.min(self.filtered.len().saturating_sub(1));
        self.scroll_row = 0;
    }

    pub fn set_query(&mut self, query: String) {
        self.caret = query.chars().count();
        self.query = query;
        let keep = self.selected_path();
        self.rebuild(keep);
    }

    pub fn set_query_at(&mut self, query: String, caret: usize) {
        self.query = query;
        self.caret = caret.min(self.query.chars().count());
        let keep = self.selected_path();
        self.rebuild(keep);
    }

    pub fn set_filter(&mut self, index: usize) {
        if index == self.color_filter {
            return;
        }
        self.color_filter = index.min(CATEGORIES.len() - 1);
        let keep = self.selected_path();
        self.rebuild(keep);
    }

    pub fn cycle_filter(&mut self, direction: i32) {
        let len = CATEGORIES.len() as i32;
        let next = (self.color_filter as i32 + direction).rem_euclid(len) as usize;
        self.set_filter(next);
    }

    pub fn selected_item(&self) -> Option<&Item> {
        let index = *self.filtered.get(self.selected)?;
        self.all.get(index)
    }

    pub fn selected_path(&self) -> Option<PathBuf> {
        self.selected_item().map(|item| item.path.clone())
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
        }
    }

    pub fn step(&mut self, delta: i32) {
        let len = self.filtered.len();
        if len == 0 {
            return;
        }
        self.selected = (self.selected as i32 + delta).rem_euclid(len as i32) as usize;
    }

    pub fn toggle_view(&mut self) {
        self.view = match self.view {
            ViewMode::Carousel => ViewMode::Grid,
            ViewMode::Grid => ViewMode::Carousel,
        };
        self.focus = Focus::List;
    }

    pub fn move_grid(&mut self, dx: i32, dy: i32, cols: usize) {
        if self.filtered.is_empty() || cols == 0 {
            return;
        }
        let cols = cols as i32;
        let mut row = self.selected as i32 / cols;
        let mut col = self.selected as i32 % cols;
        row = (row + dy).max(0);
        col = (col + dx).clamp(0, cols - 1);
        let max = self.filtered.len() as i32 - 1;
        self.selected = (row * cols + col).clamp(0, max) as usize;
    }

    pub fn ensure_grid_visible(&mut self, grid: &GridLayout) {
        let row = self.selected / grid.cols.max(1);
        if row < grid.scroll_row {
            self.scroll_row = row;
        } else if row >= grid.scroll_row + grid.rows_visible {
            self.scroll_row = row + 1 - grid.rows_visible;
        }
    }

    pub fn scroll_grid(&mut self, direction: i32, grid: &GridLayout, count: usize) {
        let total_rows = (count + grid.cols.max(1) - 1) / grid.cols.max(1);
        let max_top = total_rows.saturating_sub(grid.rows_visible);
        self.scroll_row = (self.scroll_row as i32 + direction)
            .clamp(0, max_top as i32) as usize;
    }

    pub fn visible_carousel(&self) -> Vec<(usize, i32)> {
        let len = self.filtered.len();
        if len == 0 {
            return Vec::new();
        }

        let mut out = Vec::new();
        for index in 0..len {
            let mut delta = index as i32 - self.selected as i32;
            if len > 1 {
                let half = len as f32 / 2.0;
                if delta as f32 > half {
                    delta -= len as i32;
                }
                if (delta as f32) < -half {
                    delta += len as i32;
                }
            }
            if delta.abs() <= 4 {
                out.push((index, delta));
            }
        }
        out.sort_by_key(|(_, delta)| delta.abs());
        out
    }

    pub fn frame(&self, width: u32, height: u32) -> Frame {
        let width = width as f32;
        let height = height as f32;

        let list_h = (height - 250.0).clamp(220.0, 420.0);
        let current_w = (width - 120.0).clamp(320.0, 900.0);
        let bar_h = 46.0;
        let gap = 26.0;
        let bottom = 34.0;
        let container_h = bar_h + gap + list_h + bottom;
        let container_y = (height - container_h) / 2.0;

        let bar_w = 841.0;
        let bar_x = (width - bar_w) / 2.0;
        let mut x = bar_x + 12.0;
        let mid28 = container_y + (bar_h - 28.0) / 2.0;
        let mid30 = container_y + (bar_h - 30.0) / 2.0;
        let mid34 = container_y + (bar_h - 34.0) / 2.0;
        let sep_y = container_y + 13.0;

        let label = Rect {
            x,
            y: mid28,
            w: 86.0,
            h: 28.0,
        };
        x += 86.0 + 8.0;

        let mut separators = [Rect::default(); 4];
        separators[0] = Rect {
            x,
            y: sep_y,
            w: 1.0,
            h: 20.0,
        };
        x += 1.0 + 8.0;

        let grid_button = Rect {
            x,
            y: mid34,
            w: 34.0,
            h: 34.0,
        };
        x += 34.0 + 8.0;

        let refresh = Rect {
            x,
            y: mid30,
            w: 30.0,
            h: 30.0,
        };
        x += 30.0 + 8.0;

        let random = Rect {
            x,
            y: mid30,
            w: 30.0,
            h: 30.0,
        };
        x += 30.0 + 8.0;

        let theme = Rect {
            x,
            y: mid28,
            w: 90.0,
            h: 28.0,
        };
        x += 90.0 + 8.0;

        separators[1] = Rect {
            x,
            y: sep_y,
            w: 1.0,
            h: 20.0,
        };
        x += 1.0 + 8.0;

        let mut dots = [Rect::default(); 10];
        for (index, dot) in dots.iter_mut().enumerate() {
            *dot = Rect {
                x: x + index as f32 * 23.0,
                y: container_y + (bar_h - 18.0) / 2.0,
                w: 18.0,
                h: 18.0,
            };
        }
        x += 225.0 + 8.0;

        separators[2] = Rect {
            x,
            y: sep_y,
            w: 1.0,
            h: 20.0,
        };
        x += 1.0 + 8.0;

        let search = Rect {
            x,
            y: mid28,
            w: 200.0,
            h: 28.0,
        };
        x += 200.0 + 8.0;

        separators[3] = Rect {
            x,
            y: sep_y,
            w: 1.0,
            h: 20.0,
        };
        x += 1.0 + 8.0;

        let close = Rect {
            x,
            y: mid30,
            w: 30.0,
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

        let grid_w = (width - 120.0).min(1500.0);
        let grid_h = (height - container_y - 72.0 - 50.0).max(200.0);
        let cell_w = ((grid_w - 48.0) / 5.0).floor();
        let cell_h = (cell_w * 9.0 / 16.0).floor() + 34.0;
        let grid = GridLayout {
            rect: Rect {
                x: (width - grid_w) / 2.0,
                y: carousel_y,
                w: grid_w,
                h: grid_h,
            },
            cell_w,
            cell_h,
            cols: 5,
            rows_visible: (grid_h / cell_h).floor().max(1.0) as usize,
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
        }
    }

    pub fn hit(&self, frame: &Frame, x: f32, y: f32) -> Hover {
        if let Some(hover) = frame.bar_hover(x, y) {
            return hover;
        }

        match self.view {
            ViewMode::Carousel => {
                for (index, delta) in self.visible_carousel() {
                    if frame.carousel.contains(delta, x, y) {
                        return Hover::Card(index);
                    }
                }
            }
            ViewMode::Grid => {
                let local_x = x - frame.grid.rect.x;
                let local_y = y - frame.grid.rect.y + frame.grid.scroll_row as f32 * frame.grid.cell_h;
                if local_x >= 0.0 && local_y >= 0.0 {
                    let col = (local_x / frame.grid.cell_w).floor() as usize;
                    let row = (local_y / frame.grid.cell_h).floor() as usize;
                    if col < frame.grid.cols {
                        let index = row * frame.grid.cols + col;
                        if index < self.filtered.len() {
                            if let Some(rect) = frame.grid.tile_rect(index) {
                                if rect.contains(x, y) {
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
}
