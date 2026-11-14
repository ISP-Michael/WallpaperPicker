use std::path::PathBuf;

use crate::config;
use crate::theme::Theme;
use crate::wallpapers::{self, Item};

#[derive(Clone, Copy, Debug)]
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

pub struct Layout {
    pub panel: Rect,
    pub search: Rect,
    pub theme_button: Rect,
    pub grid: Rect,
    pub card_w: f32,
    pub card_h: f32,
    pub gap: f32,
    pub cols: usize,
    pub rows_visible: usize,
    pub scroll_row: usize,
}

impl Layout {
    pub fn row_of(&self, index: usize) -> usize {
        index / self.cols.max(1)
    }

    pub fn visual_rect(&self, index: usize, selected: usize) -> Option<Rect> {
        let row = self.row_of(index);
        if row < self.scroll_row || row >= self.scroll_row + self.rows_visible {
            return None;
        }

        let col = index % self.cols.max(1);
        let x = self.grid.x + col as f32 * (self.card_w + self.gap);
        let y = self.grid.y + (row - self.scroll_row) as f32 * (self.card_h + self.gap);
        let mut rect = Rect {
            x,
            y,
            w: self.card_w,
            h: self.card_h,
        };

        if index == selected {
            let (cx, cy) = rect.center();
            let w = rect.w * 1.06;
            let h = rect.h * 1.06;
            rect = Rect {
                x: cx - w / 2.0,
                y: cy - h / 2.0,
                w,
                h,
            };
        }

        Some(rect)
    }

    pub fn hit(&self, x: f32, y: f32, selected: usize, count: usize) -> Option<usize> {
        (0..count).find(|&index| {
            self.visual_rect(index, selected)
                .map(|rect| rect.contains(x, y))
                .unwrap_or(false)
        })
    }
}

pub struct UiState {
    pub theme: Theme,
    pub all: Vec<Item>,
    pub filtered: Vec<usize>,
    pub selected: usize,
    pub query: String,
    pub current: Option<PathBuf>,
    pub scroll_row: usize,
    pub message: Option<String>,
}

impl UiState {
    pub fn new() -> Self {
        Self {
            theme: Theme::default(),
            all: Vec::new(),
            filtered: Vec::new(),
            selected: 0,
            query: String::new(),
            current: None,
            scroll_row: 0,
            message: None,
        }
    }

    pub fn reload(&mut self) {
        let previous = self.selected_item().map(|item| item.path.clone());
        self.theme = Theme::load();
        self.all = wallpapers::scan(&config::wallpaper_dir());
        self.current = config::current_wallpaper();
        self.rebuild(previous);
    }

    pub fn rebuild(&mut self, keep: Option<PathBuf>) {
        let needle = self.query.trim().to_lowercase();
        self.filtered = self
            .all
            .iter()
            .enumerate()
            .filter(|(_, item)| needle.is_empty() || item.name.to_lowercase().contains(&needle))
            .map(|(index, _)| index)
            .collect();

        self.selected = keep
            .and_then(|path| {
                self.filtered
                    .iter()
                    .position(|&index| self.all[index].path == path)
            })
            .unwrap_or(0);

        self.selected = self.selected.min(self.filtered.len().saturating_sub(1));
        self.scroll_row = 0;
    }

    pub fn set_query(&mut self, query: String) {
        self.query = query;
        let keep = self.selected_item().map(|item| item.path.clone());
        self.rebuild(keep);
    }

    pub fn selected_item(&self) -> Option<&Item> {
        let index = *self.filtered.get(self.selected)?;
        self.all.get(index)
    }

    pub fn selected_path(&self) -> Option<PathBuf> {
        self.selected_item().map(|item| item.path.clone())
    }

    pub fn move_selection(&mut self, dx: i32, dy: i32, cols: usize) {
        if self.filtered.is_empty() || cols == 0 {
            return;
        }

        let cols = cols as i32;
        let current = self.selected as i32;
        let mut row = current / cols;
        let mut col = current % cols;

        row = (row + dy).max(0);
        col = (col + dx).clamp(0, cols - 1);

        let index = (row * cols + col).clamp(0, self.filtered.len() as i32 - 1) as usize;
        self.selected = index;
    }

    pub fn ensure_visible(&mut self, layout: &Layout) {
        let row = layout.row_of(self.selected);
        if row < self.scroll_row {
            self.scroll_row = row;
        }
        if row >= self.scroll_row + layout.rows_visible {
            self.scroll_row = row + 1 - layout.rows_visible;
        }
    }

    pub fn layout(&self, width: u32, height: u32) -> Layout {
        let width = width as f32;
        let height = height as f32;

        let margin = (width * 0.09).clamp(48.0, 160.0);
        let panel_w = (width - margin * 2.0).clamp(560.0, 1240.0);

        let pad = 30.0;
        let gap = 14.0;
        let target = 180.0;
        let grid_w = panel_w - pad * 2.0;
        let cols = (((grid_w + gap) / (target + gap)).floor() as usize).clamp(2, 8);
        let card_w = (grid_w - gap * (cols as f32 - 1.0)) / cols as f32;
        let card_h = card_w * 9.0 / 16.0;

        let header = 66.0 + 44.0 + 22.0;
        let footer = 44.0;
        let max_panel_h = (height * 0.86).clamp(420.0, height - 60.0);
        let capacity_rows =
            (((max_panel_h - header - footer + gap) / (card_h + gap)).floor() as usize).max(1);

        let total_rows = ((self.all.len() + cols - 1) / cols).max(1);
        let content_rows = total_rows.min(capacity_rows);
        let content_h = content_rows as f32 * card_h
            + content_rows.saturating_sub(1) as f32 * gap;
        let panel_h = (header + content_h + footer + 10.0)
            .min(max_panel_h)
            .max(420.0);

        let panel = Rect {
            x: (width - panel_w) / 2.0,
            y: (height - panel_h) / 2.0,
            w: panel_w,
            h: panel_h,
        };

        let search_h = 44.0;
        let theme_w = 118.0;
        let search_w = (grid_w - theme_w - 12.0).min(420.0).max(180.0);
        let search = Rect {
            x: panel.x + pad,
            y: panel.y + 66.0,
            w: search_w,
            h: search_h,
        };
        let theme_button = Rect {
            x: panel.right() - pad - theme_w,
            y: search.y,
            w: theme_w,
            h: search_h,
        };

        let grid_top = panel.y + header;
        let filtered_rows = ((self.filtered.len() + cols - 1) / cols)
            .max(1)
            .min(capacity_rows);
        let grid_h = if self.filtered.is_empty() {
            (panel.bottom() - footer - grid_top).max(0.0)
        } else {
            filtered_rows as f32 * card_h + filtered_rows.saturating_sub(1) as f32 * gap
        };

        let grid = Rect {
            x: panel.x + pad,
            y: grid_top,
            w: grid_w,
            h: grid_h,
        };

        Layout {
            panel,
            search,
            theme_button,
            grid,
            card_w,
            card_h,
            gap,
            cols,
            rows_visible: capacity_rows,
            scroll_row: self.scroll_row,
        }
    }
}
