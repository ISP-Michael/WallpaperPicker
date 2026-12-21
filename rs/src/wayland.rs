use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData},
    delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        pointer::{
            cursor_shape::CursorShapeManager, AxisScroll, PointerEvent, PointerEventKind,
            PointerHandler,
        },
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use tiny_skia::Pixmap;
use wayland_client::{
    globals::GlobalList,
    protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
    Connection, QueueHandle,
};
use smithay_client_toolkit::reexports::protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{
    Shape, WpCursorShapeDeviceV1,
};
use smithay_client_toolkit::reexports::protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{Event as FractionalScaleEvent, WpFractionalScaleV1},
};
use smithay_client_toolkit::reexports::protocols::wp::viewporter::client::{
    wp_viewport::WpViewport,
    wp_viewporter::WpViewporter,
};

use crate::config;
use crate::ipc::{Cmd, Msg, ThumbEntry};
use crate::library::Library;
use crate::render::Renderer;
use crate::theme::{Mode, PaletteSnapshot};
use crate::ui::{Focus, Frame, Hover, TagEdit, UiState, ViewMode, search_clear_rect};
use crate::wallpapers;

pub struct Daemon {
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    shm_format: wl_shm::Format,
    pool: Option<SlotPool>,
    layer: Option<LayerSurface>,
    qh: QueueHandle<Self>,
    tx: calloop::channel::Sender<Msg>,
    loop_handle: calloop::LoopHandle<'static, Daemon>,

    width: u32,
    height: u32,
    scale: i32,
    scale120: u32,
    fractional_received: bool,
    fallback: (u32, u32),
    fractional_manager: Option<WpFractionalScaleManagerV1>,
    viewporter: Option<WpViewporter>,
    fractional_scale: Option<WpFractionalScaleV1>,
    viewport: Option<WpViewport>,
    visible: bool,
    configured: bool,

    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    cursor_shape: Option<CursorShapeManager>,
    cursor_device: Option<WpCursorShapeDeviceV1>,
    pointer_serial: Option<u32>,
    cursor_current: Option<Shape>,

    ui: UiState,
    renderer: Renderer,
    thumbs: HashMap<PathBuf, Pixmap>,
    thumb_keys: HashMap<PathBuf, u64>,
    images: HashMap<PathBuf, Arc<Pixmap>>,
    background: Option<BackgroundLayer>,
    background_fade: Option<(Instant, Arc<Pixmap>)>,
    bg_job: Option<BackgroundJob>,
    bg_gen: u64,
    card_anim: HashMap<u64, CardAnimation>,
    grid_scroll_anim: Option<GridScrollAnimation>,
    grid_scroll_target: f32,
    frame_pending: bool,
    needs_redraw: bool,
    instant: bool,
    frame_buf: Option<Pixmap>,
    trace: bool,
    palette: PaletteSnapshot,
    library: Library,
    theme_job: Option<String>,
    apply_job: Option<(PathBuf, Option<Sender<String>>)>,
    thumbs_gen: u64,
    thumbs_job: Option<u64>,
    full_gen: u64,
    full_job: Option<(u64, PathBuf, u32, u32)>,
    full_failed: HashMap<PathBuf, u64>,
    thumb_failed: HashMap<PathBuf, u64>,
    watcher_stop: Arc<AtomicBool>,
    shift: bool,
    ctrl: bool,
    alt: bool,
    wheel_accum: f64,
    last_wheel: Instant,
    last_pointer: Option<(f32, f32)>,
    pressed: Option<(f32, f32)>,
    quit: bool,
    search_gen: u64,
    search_keep: Option<PathBuf>,
    search_drag: Option<usize>,
    toast_gen: u64,
    hover_anim: Option<Instant>,
    select_anim: Option<Instant>,
    last_hover: Hover,
    last_selected: usize,
    last_filter: usize,
}

struct BackgroundLayer {
    path: PathBuf,
    width: u32,
    height: u32,
    hires: bool,
    pixmap: Arc<Pixmap>,
}

struct BackgroundJob {
    generation: u64,
    path: PathBuf,
    width: u32,
    height: u32,
    hires: bool,
}

struct CardAnimation {
    from: f32,
    to: f32,
    start: Instant,
}

impl CardAnimation {
    fn value(&self, now: Instant) -> f32 {
        let elapsed = now.duration_since(self.start).as_secs_f32();
        let t = (elapsed / 0.110).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        self.from + (self.to - self.from) * eased
    }

    fn running(&self, now: Instant) -> bool {
        now.duration_since(self.start).as_secs_f32() < 0.110 && (self.from - self.to).abs() > 0.1
    }
}

#[derive(Clone, Copy)]
struct GridScrollAnimation {
    from: f32,
    to: f32,
    start: Instant,
}

impl GridScrollAnimation {
    const DURATION: f32 = 0.16;

    fn value(&self, now: Instant) -> f32 {
        let elapsed = now.duration_since(self.start).as_secs_f32();
        let t = (elapsed / Self::DURATION).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        self.from + (self.to - self.from) * eased
    }

    fn running(&self, now: Instant) -> bool {
        now.duration_since(self.start).as_secs_f32() < Self::DURATION
            && (self.from - self.to).abs() > 0.005
    }
}

fn file_stamp(path: &Path) -> u64 {
    let Ok(meta) = std::fs::metadata(path) else {
        return 0;
    };
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok());
    let (secs, nanos) = match modified {
        Some(duration) => (duration.as_secs(), duration.subsec_nanos()),
        None => (0, 0),
    };
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in secs
        .to_le_bytes()
        .into_iter()
        .chain(nanos.to_le_bytes())
        .chain(meta.len().to_le_bytes())
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn prev_word(chars: &[char], mut caret: usize) -> usize {
    caret = caret.min(chars.len());
    while caret > 0 && chars[caret - 1].is_whitespace() {
        caret -= 1;
    }
    while caret > 0 && !chars[caret - 1].is_whitespace() {
        caret -= 1;
    }
    caret
}

fn next_word(chars: &[char], mut caret: usize) -> usize {
    let len = chars.len();
    caret = caret.min(len);
    while caret < len && !chars[caret].is_whitespace() {
        caret += 1;
    }
    while caret < len && chars[caret].is_whitespace() {
        caret += 1;
    }
    caret
}

impl Daemon {
    pub fn new(
        globals: &GlobalList,
        qh: &QueueHandle<Self>,
        tx: calloop::channel::Sender<Msg>,
        loop_handle: calloop::LoopHandle<'static, Daemon>,
    ) -> Result<Self, String> {
        let compositor = CompositorState::bind(globals, qh)
            .map_err(|err| format!("wl_compositor is not available: {err}"))?;
        let layer_shell = LayerShell::bind(globals, qh)
            .map_err(|err| format!("wlr_layer_shell is not available: {err}"))?;
        let shm =
            Shm::bind(globals, qh).map_err(|err| format!("wl_shm is not available: {err}"))?;
        let formats = shm.formats();
        let shm_format = if formats.contains(&wl_shm::Format::Abgr8888) {
            wl_shm::Format::Abgr8888
        } else {
            wl_shm::Format::Argb8888
        };
        let cursor_shape = CursorShapeManager::bind(globals, qh).ok();
        let fractional_manager = globals
            .bind::<WpFractionalScaleManagerV1, Self, ()>(qh, 1..=1, ())
            .ok();
        let viewporter = globals.bind::<WpViewporter, Self, ()>(qh, 1..=1, ()).ok();

        let palette = PaletteSnapshot::load();
        let library = Library::load();
        let mut ui = UiState::new();
        ui.theme = palette.active();
        ui.favorites = library.favorites.clone();
        ui.tags = library.tags.clone();
        ui.sort = library.sort;

        let mut daemon = Self {
            registry_state: RegistryState::new(globals),
            seat_state: SeatState::new(globals, qh),
            output_state: OutputState::new(globals, qh),
            compositor,
            layer_shell,
            shm,
            shm_format,
            pool: None,
            layer: None,
            qh: qh.clone(),
            tx,
            loop_handle,
            width: 0,
            height: 0,
            scale: 1,
            scale120: 120,
            fractional_received: false,
            fallback: (1920, 1080),
            fractional_manager,
            viewporter,
            fractional_scale: None,
            viewport: None,
            visible: false,
            configured: false,
            keyboard: None,
            pointer: None,
            cursor_shape,
            cursor_device: None,
            pointer_serial: None,
            cursor_current: None,
            ui,
            renderer: Renderer::new(),
            thumbs: HashMap::new(),
            thumb_keys: HashMap::new(),
            images: HashMap::new(),
            background: None,
            background_fade: None,
            bg_job: None,
            bg_gen: 0,
            card_anim: HashMap::new(),
            grid_scroll_anim: None,
            grid_scroll_target: 0.0,
            frame_pending: false,
            needs_redraw: false,
            instant: false,
            frame_buf: None,
            trace: std::env::var_os("WP_TRACE").is_some(),
            palette,
            library,
            theme_job: None,
            apply_job: None,
            thumbs_gen: 0,
            thumbs_job: None,
            full_gen: 0,
            full_job: None,
            full_failed: HashMap::new(),
            thumb_failed: HashMap::new(),
            watcher_stop: Arc::new(AtomicBool::new(false)),
            shift: false,
            ctrl: false,
            alt: false,
            wheel_accum: 0.0,
            last_wheel: Instant::now(),
            last_pointer: None,
            pressed: None,
            quit: false,
            search_gen: 0,
            search_keep: None,
            search_drag: None,
            toast_gen: 0,
            hover_anim: None,
            select_anim: None,
            last_hover: Hover::None,
            last_selected: 0,
            last_filter: 0,
        };
        daemon.reload_library(true);
        daemon.start_watcher();
        Ok(daemon)
    }

    fn start_watcher(&self) {
        let tx = self.tx.clone();
        let stop = self.watcher_stop.clone();
        let settings = config::noctalia_settings();
        let palette = config::palette_path();
        let dir = config::wallpaper_dir();
        let _ = std::thread::Builder::new()
            .name("file-watcher".into())
            .spawn(move || {
                let files_stamp = || file_stamp(&settings) ^ file_stamp(&palette).rotate_left(17);
                let mut last_files = files_stamp();
                let mut last_dir = file_stamp(&dir);
                let mut pending_dir: Option<Instant> = None;
                loop {
                    for _ in 0..4 {
                        if stop.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    let now_files = files_stamp();
                    if now_files != last_files {
                        last_files = now_files;
                        if tx.send(Msg::FilesChanged).is_err() {
                            return;
                        }
                    }
                    let now_dir = file_stamp(&dir);
                    if now_dir != last_dir {
                        last_dir = now_dir;
                        // Debounce batches (copying many wallpapers): wait until
                        // the directory stays quiet for 400 ms.
                        pending_dir = Some(Instant::now());
                    }
                    if let Some(changed) = pending_dir {
                        if changed.elapsed() >= Duration::from_millis(400) {
                            pending_dir = None;
                            if tx.send(Msg::DirChanged).is_err() {
                                return;
                            }
                        }
                    }
                }
            });
    }

    fn status_line(&self) -> String {
        let jobs = usize::from(self.theme_job.is_some())
            + usize::from(self.apply_job.is_some())
            + usize::from(self.thumbs_job.is_some())
            + usize::from(self.bg_job.is_some())
            + usize::from(self.full_job.is_some());
        format!(
            "size={}x{} scale={} render_scale={:.2} fractional={} visible={} view={} items={} filtered={} selected={} current={} theme={} busy={} loading={} jobs={} images={} font_ok={} text_cache={} thumb_errors={} decode_failed={} format={:?} cursor={} sort={} favorites={} tags={} damage={} palette_degraded={} palette_errors={} scan_error={}",
            self.width,
            self.height,
            self.scale,
            self.render_scale(),
            self.fractional_active(),
            self.visible,
            match self.ui.view {
                ViewMode::Carousel => "carousel",
                ViewMode::Grid => "grid",
            },
            self.ui.all.len(),
            self.ui.filtered.len(),
            self.ui.selected,
            self.ui
                .current
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "-".into()),
            self.ui.theme.mode,
            self.theme_job.is_some() || self.apply_job.is_some(),
            self.ui.loading,
            jobs,
            self.images.len(),
            self.renderer.text.font_ok(),
            self.renderer.text.cache_len(),
            self.thumb_failed.len(),
            self.full_failed.len(),
            self.shm_format,
            self.cursor_shape.is_some(),
            self.ui.sort.as_str(),
            self.ui.favorites.len(),
            self.library.tag_count(),
            if self.renderer.damage_enabled() {
                "on"
            } else {
                "off"
            },
            self.palette.degraded,
            self.palette.errors.len(),
            self.ui.scan_error.is_some()
        )
    }

    fn reconcile_media(&mut self) {
        let wanted: HashMap<PathBuf, u64> = self
            .ui
            .all
            .iter()
            .map(|item| (item.path.clone(), item.cache_key))
            .collect();
        let keys = self.thumb_keys.clone();
        self.thumbs
            .retain(|path, _| wanted.get(path) == keys.get(path));
        self.thumb_keys
            .retain(|path, key| wanted.get(path) == Some(key));
        self.images.retain(|path, _| wanted.contains_key(path));
        self.full_failed.retain(|path, _| wanted.contains_key(path));
        self.thumb_failed
            .retain(|path, _| wanted.contains_key(path));
        self.full_job = None;
        self.full_gen += 1;
    }

    fn reload_library(&mut self, select_current: bool) {
        let snapshot = PaletteSnapshot::load();
        self.palette = snapshot;
        let theme = self.palette.active();
        let dir = config::wallpaper_dir();
        let scan = wallpapers::scan(&dir);
        self.ui.apply_library(
            theme,
            dir.display().to_string(),
            scan,
            config::current_wallpaper(),
            select_current,
        );
        self.reconcile_media();
    }

    fn after_filter_change(&mut self) {
        let frame = self.ui_frame();
        if self.ui.view == ViewMode::Grid {
            self.ui.ensure_grid_visible(&frame.grid);
        }
        self.sync_grid_scroll_animation();
        if self.visible {
            self.ensure_background();
        }
        self.schedule_redraw();
    }

    fn spawn_thumb_worker(&mut self) {
        if self.thumbs_job.is_some() {
            return;
        }
        let pending: Vec<wallpapers::Item> = self
            .ui
            .all
            .iter()
            .filter(|item| {
                if self.thumb_failed.get(&item.path) == Some(&item.cache_key) {
                    return false;
                }
                !self.thumbs.contains_key(&item.path)
                    || self.thumb_keys.get(&item.path) != Some(&item.cache_key)
            })
            .cloned()
            .collect();
        if pending.is_empty() {
            return;
        }
        self.thumbs_gen += 1;
        let generation = self.thumbs_gen;
        self.thumbs_job = Some(generation);
        let tx = self.tx.clone();
        let spawned = std::thread::Builder::new()
            .name("thumbs".into())
            .spawn(move || {
                let mut entries = Vec::with_capacity(pending.len());
                for item in pending {
                    let result =
                        wallpapers::ensure_thumb(&item).and_then(|_| wallpapers::load_thumb(&item));
                    entries.push(ThumbEntry {
                        path: item.path.clone(),
                        key: item.cache_key,
                        result,
                    });
                }
                let _ = tx.send(Msg::Thumbs {
                    generation,
                    entries,
                });
            });
        if spawned.is_err() {
            self.thumbs_job = None;
            self.thumbs_gen += 1;
        }
    }

    pub fn quit_requested(&self) -> bool {
        self.quit
    }

    pub fn request_quit(&mut self) {
        self.quit = true;
        self.watcher_stop.store(true, Ordering::Relaxed);
    }

    pub fn shutdown(&mut self) {
        self.request_quit();
        self.teardown_window();
    }

    fn teardown_window(&mut self) {
        self.visible = false;
        self.configured = false;
        self.frame_buf = None;
        self.search_drag = None;
        if let Some(viewport) = self.viewport.take() {
            viewport.destroy();
        }
        if let Some(fractional) = self.fractional_scale.take() {
            fractional.destroy();
            self.fractional_received = false;
        }
        self.frame_pending = false;
        self.needs_redraw = true;
        self.search_gen += 1;
        self.search_keep = None;
        self.search_drag = None;
        self.hover_anim = None;
        self.select_anim = None;
        self.last_hover = Hover::None;
        self.ui.hover_t = 1.0;
        self.ui.select_t = 1.0;
        self.card_anim.clear();
        self.grid_scroll_anim = None;
        self.grid_scroll_target = 0.0;
        self.background_fade = None;
        self.background = None;
        self.bg_job = None;
        self.bg_gen += 1;
        self.layer.take();
        self.pool = None;
        self.images.clear();
        self.full_job = None;
        self.full_gen += 1;
        self.thumbs.clear();
        self.thumb_keys.clear();
        self.thumbs_gen += 1;
        self.thumbs_job = None;
        self.full_failed.clear();
        self.renderer.clear_cache();
        self.pointer_serial = None;
        self.cursor_current = None;
        self.ui.hover = Hover::None;
        self.ui.theme_busy = self.theme_job.is_some();
        self.shift = false;
        self.ctrl = false;
        self.alt = false;
        self.pressed = None;
        self.last_pointer = None;
        self.wheel_accum = 0.0;
        unsafe {
            libc::malloc_trim(0);
        }
    }

    pub fn handle_msg(&mut self, msg: Msg) {
        match msg {
            Msg::Thumbs {
                generation,
                entries,
            } => {
                if generation != self.thumbs_gen {
                    return;
                }
                self.thumbs_job = None;
                for entry in entries {
                    let current_key = self
                        .ui
                        .all
                        .iter()
                        .find(|item| item.path == entry.path)
                        .map(|item| item.cache_key);
                    if current_key != Some(entry.key) {
                        continue;
                    }
                    match entry.result {
                        Ok((pixmap, category)) => {
                            if let Some(item) =
                                self.ui.all.iter_mut().find(|item| {
                                    item.path == entry.path && item.cache_key == entry.key
                                })
                            {
                                item.category = category;
                                item.classified = true;
                            }
                            self.thumbs.insert(entry.path.clone(), pixmap);
                            self.thumb_keys.insert(entry.path, entry.key);
                        }
                        Err(err) => {
                            eprintln!("wallpaper-picker: thumb {}: {err}", entry.path.display());
                            config::log_warn(&format!("thumb {}: {err}", entry.path.display()));
                            self.thumb_failed.insert(entry.path, entry.key);
                        }
                    }
                }
                let keep = self
                    .ui
                    .remembered
                    .clone()
                    .or_else(|| self.ui.selected_path());
                self.ui.rebuild(keep);
                let frame = self.ui_frame();
                if self.ui.view == ViewMode::Grid {
                    self.ui.ensure_grid_visible(&frame.grid);
                }
                self.sync_grid_scroll_animation();
                self.spawn_thumb_worker();
                self.schedule_redraw();
            }
            Msg::Full {
                generation,
                path,
                width,
                height,
                result,
            } => {
                if generation != self.full_gen {
                    return;
                }
                self.full_job = None;
                if self.ui.selected_path().as_deref() != Some(path.as_path()) {
                    self.schedule_redraw();
                    return;
                }
                if self.physical_size() != (width, height) {
                    self.schedule_redraw();
                    return;
                }
                match result {
                    Ok(pixmap) => {
                        if self.physical_size() != (width, height) {
                            return;
                        }
                        self.images.insert(path.clone(), Arc::new(pixmap));
                        if self.images.len() > 2 {
                            let selected = self.ui.selected_path();
                            self.images.retain(|candidate, _| {
                                candidate == &path || Some(candidate) == selected.as_ref()
                            });
                        }
                        self.refresh_background();
                        self.schedule_redraw();
                    }
                    Err(err) => {
                        eprintln!("wallpaper-picker: full {}: {err}", path.display());
                        config::log_warn(&format!("full {}: {err}", path.display()));
                        let key = self
                            .ui
                            .all
                            .iter()
                            .find(|item| item.path == path)
                            .map(|item| item.cache_key)
                            .unwrap_or(0);
                        self.full_failed.insert(path, key);
                        self.show_message(format!("Could not decode preview: {err}"));
                    }
                }
            }
            Msg::Background {
                generation,
                path,
                width,
                height,
                hires,
                result,
            } => {
                if generation != self.bg_gen {
                    return;
                }
                if let Some(job) = self.bg_job.take() {
                    if job.generation != generation {
                        return;
                    }
                }
                if self.ui.selected_path().as_deref() != Some(path.as_path()) {
                    return;
                }
                if self.physical_size() != (width, height) {
                    return;
                }
                let Some(pixmap) = result else {
                    return;
                };
                let old = self.background.take();
                let new_pixmap = Arc::new(pixmap);
                if let Some(old) = old {
                    let same = Arc::ptr_eq(&old.pixmap, &new_pixmap);
                    if !same && !self.instant {
                        self.background_fade = Some((Instant::now(), old.pixmap));
                    }
                }
                self.background = Some(BackgroundLayer {
                    path,
                    width,
                    height,
                    hires,
                    pixmap: new_pixmap,
                });
                self.schedule_redraw();
            }
            Msg::ThemeModeDone { target, result } => {
                self.theme_job = None;
                self.ui.theme_busy = false;
                let mut snapshot = PaletteSnapshot::load();
                match result {
                    Ok(()) => {
                        snapshot.mode = Mode::parse(&target).unwrap_or(snapshot.mode);
                    }
                    Err(err) => {
                        self.show_message(format!("Could not switch theme: {err}"));
                    }
                }
                self.palette = snapshot;
                let new_theme = self.palette.active();
                let changed = new_theme != self.ui.theme;
                self.ui.theme = new_theme;
                if changed {
                    self.renderer.clear_cache();
                    self.refresh_background();
                }
                self.schedule_redraw();
            }
            Msg::ApplyDone {
                path,
                result,
                reply,
            } => {
                self.apply_job = None;
                match result {
                    Ok(()) => {
                        self.ui.current = Some(path);
                        self.ui.message = None;
                        if let Some(reply) = reply {
                            let _ = reply.send("ok".to_string());
                        }
                        self.close();
                    }
                    Err(err) => {
                        self.show_message(format!("Could not apply wallpaper: {err}"));
                        if let Some(reply) = reply {
                            let _ = reply.send(format!("error: {err}"));
                        }
                        self.schedule_redraw();
                    }
                }
            }
            Msg::FilesChanged => self.on_files_changed(),
            Msg::DirChanged => {
                if self.visible {
                    self.reload_items();
                } else {
                    self.reload_library(false);
                }
            }
            Msg::Command { cmd, reply } => self.handle_command(cmd, reply),
        }
    }

    fn on_files_changed(&mut self) {
        let snapshot = PaletteSnapshot::load();
        let mut dirty = false;
        if snapshot.fingerprint != self.palette.fingerprint && self.theme_job.is_none() {
            let new_theme = snapshot.active();
            let mode_changed = new_theme.mode != self.ui.theme.mode;
            self.palette = snapshot;
            if new_theme != self.ui.theme {
                self.ui.theme = new_theme;
                self.renderer.clear_cache();
                if mode_changed {
                    self.refresh_background();
                }
                dirty = true;
            }
        }
        let current = config::current_wallpaper();
        if current != self.ui.current {
            self.ui.current = current;
            dirty = true;
        }
        if dirty {
            self.schedule_redraw();
        }
    }

    fn handle_command(&mut self, cmd: Cmd, reply: Sender<String>) {
        let answer: Result<String, String> = match cmd {
            Cmd::Ping => Ok("pong".to_string()),
            Cmd::Status => Ok(self.status_line()),
            Cmd::Open => {
                self.open();
                Ok("ok".to_string())
            }
            Cmd::Close => {
                self.close();
                Ok("ok".to_string())
            }
            Cmd::Toggle => {
                self.toggle();
                Ok("ok".to_string())
            }
            Cmd::Reload => {
                self.reload_items();
                match self.ui.scan_error.clone() {
                    Some(err) => Err(err),
                    None => Ok("ok".to_string()),
                }
            }
            Cmd::Apply(path) => {
                self.start_apply(path, Some(reply));
                return;
            }
            Cmd::ThemeToggle => match self.start_theme_toggle() {
                Ok(()) => Ok("ok".to_string()),
                Err(err) => Err(err),
            },
            Cmd::Trim => {
                self.renderer.clear_cache();
                self.images.clear();
                self.full_failed.clear();
                self.thumb_failed.clear();
                unsafe {
                    libc::malloc_trim(0);
                }
                Ok("ok".to_string())
            }
            Cmd::Quit => {
                self.request_quit();
                Ok("ok".to_string())
            }
        };
        let text = match answer {
            Ok(value) => value,
            Err(err) => format!("error: {err}"),
        };
        let _ = reply.send(text);
    }

    fn toggle(&mut self) {
        if self.visible {
            self.close();
        } else {
            self.open();
        }
    }

    fn fractional_active(&self) -> bool {
        self.fractional_scale.is_some() && self.viewport.is_some()
    }

    fn render_scale(&self) -> f32 {
        if self.fractional_active() {
            (self.scale120 as f32 / 120.0).clamp(0.5, 4.0)
        } else {
            self.scale as f32
        }
    }

    fn physical_size(&self) -> (u32, u32) {
        crate::render::render_canvas_size(
            self.width.max(1),
            self.height.max(1),
            self.render_scale(),
        )
    }

    fn ui_size(&self) -> (u32, u32) {
        crate::render::ui_canvas_size(self.width.max(1), self.height.max(1), self.render_scale())
    }

    fn grid_scroll_visual(&self) -> Option<f32> {
        let now = Instant::now();
        self.grid_scroll_anim
            .as_ref()
            .filter(|animation| animation.running(now))
            .map(|animation| animation.value(now))
    }

    fn ui_frame(&self) -> Frame {
        let (width, height) = self.ui_size();
        let mut frame = self.ui.frame(width, height);
        frame.grid_scroll = self.grid_scroll_visual();
        frame
    }

    fn map_pointer(&self, x: f32, y: f32) -> (f32, f32) {
        let (ui_w, ui_h) = self.ui_size();
        let width = self.width.max(1) as f32;
        let height = self.height.max(1) as f32;
        (x * ui_w as f32 / width, y * ui_h as f32 / height)
    }

    fn on_fractional_scale(&mut self, scale120: u32) {
        let scale120 = scale120.clamp(30, 480);
        self.fractional_received = true;
        if scale120 == self.scale120 {
            return;
        }
        self.scale120 = scale120;
        self.renderer.clear_cache();
        self.card_anim.clear();
        self.grid_scroll_anim = None;
        self.grid_scroll_target = self.ui.scroll_row as f32;
        self.background_fade = None;
        self.background = None;
        self.bg_job = None;
        self.bg_gen += 1;
        self.full_job = None;
        self.full_gen += 1;
        self.images.clear();
        self.full_failed.clear();
        if self.visible && self.width > 0 && self.height > 0 {
            self.prepare_initial_background();
            self.needs_redraw = true;
            self.schedule_redraw();
        }
    }

    fn remember_output(&mut self, output: &wl_output::WlOutput) {
        if let Some(info) = self.output_state.info(output) {
            if let Some((width, height)) = info.logical_size {
                if width > 0 && height > 0 {
                    self.fallback = (width as u32, height as u32);
                }
            }
        }
    }

    fn ensure_layer(&mut self) {
        if self.layer.is_some() {
            return;
        }

        let surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(
            &self.qh,
            surface,
            Layer::Overlay,
            Some("wallpaper-picker"),
            None,
        );
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        layer.set_size(0, 0);
        if let Some(viewporter) = &self.viewporter {
            if let Some(manager) = &self.fractional_manager {
                let fractional = manager.get_fractional_scale(layer.wl_surface(), &self.qh, ());
                self.fractional_scale = Some(fractional);
                self.fractional_received = false;
            }
            let viewport = viewporter.get_viewport(layer.wl_surface(), &self.qh, ());
            self.viewport = Some(viewport);
        }
        let buffer_scale = if self.fractional_active() {
            1
        } else {
            self.scale
        };
        layer.wl_surface().set_buffer_scale(buffer_scale);
        layer.commit();
        self.layer = Some(layer);
        self.configured = false;
    }

    fn open(&mut self) {
        if self.visible {
            return;
        }

        self.ensure_layer();
        if self.pool.is_none() {
            let (pw, ph) = crate::render::physical_size(
                self.fallback.0.max(1),
                self.fallback.1.max(1),
                self.render_scale(),
            );
            let capacity = (pw as usize)
                .saturating_mul(ph as usize)
                .saturating_mul(4)
                .min(8192 * 8192 * 4);
            self.pool = SlotPool::new(capacity, &self.shm).ok();
        }
        self.ui.clear_for_open();
        self.reload_library(true);
        self.grid_scroll_anim = None;
        self.grid_scroll_target = self.ui.scroll_row as f32;
        self.last_selected = self.ui.selected;
        self.last_filter = self.ui.color_filter;
        self.visible = true;
        self.configured = false;
        self.wheel_accum = 0.0;
        self.last_wheel = Instant::now();
        self.frame_pending = false;
        self.needs_redraw = true;
        self.search_gen += 1;
        self.search_keep = None;
        self.search_drag = None;
        self.hover_anim = None;
        self.select_anim = None;
        self.last_hover = Hover::None;
        self.ui.hover_t = 1.0;
        self.ui.select_t = 1.0;
        self.card_anim.clear();
        self.grid_scroll_anim = None;
        self.grid_scroll_target = 0.0;
        self.background_fade = None;
        self.background = None;
        self.bg_job = None;
        self.bg_gen += 1;
        self.pressed = None;
        self.last_pointer = None;
        self.shift = false;
        self.ctrl = false;
        self.alt = false;
        self.ui.theme_busy = self.theme_job.is_some() || self.apply_job.is_some();
        self.spawn_thumb_worker();
        if self.width > 0 && self.height > 0 {
            self.prepare_initial_background();
        }
    }

    fn close(&mut self) {
        if !self.visible {
            return;
        }
        self.teardown_window();
    }

    fn start_apply(&mut self, path: PathBuf, reply: Option<Sender<String>>) {
        let reply_main = reply.clone();
        if self.apply_job.is_some() {
            if let Some(reply) = reply {
                let _ = reply.send("error: apply already in progress".to_string());
            }
            return;
        }
        let fail = |this: &mut Self, err: String, reply: Option<Sender<String>>| {
            if let Some(reply) = reply {
                let _ = reply.send(format!("error: {err}"));
            } else {
                this.show_message(format!("Could not apply wallpaper: {err}"));
            }
        };
        let validated = match config::validate_wallpaper_path(&path) {
            Ok(path) => path,
            Err(err) => {
                fail(self, err, reply);
                return;
            }
        };
        if !wallpapers::is_wallpaper(&validated) {
            fail(self, "unsupported file type".to_string(), reply);
            return;
        }
        self.ui.message = None;
        self.apply_job = Some((validated.clone(), reply));
        let tx = self.tx.clone();
        let spawn_path = validated.clone();
        let reply_thread = reply_main.clone();
        let spawned = std::thread::Builder::new()
            .name("apply".into())
            .spawn(move || {
                let result = config::set_wallpaper(&spawn_path);
                let _ = tx.send(Msg::ApplyDone {
                    path: spawn_path,
                    result,
                    reply: reply_thread,
                });
            });
        if spawned.is_err() {
            self.apply_job = None;
            fail(self, "could not start apply worker".to_string(), reply_main);
        }
    }

    fn start_theme_toggle(&mut self) -> Result<(), String> {
        if self.theme_job.is_some() {
            return Err("theme switch already in progress".to_string());
        }
        let snapshot = PaletteSnapshot::load();
        let target = snapshot.mode.opposite();
        let target_str = target.as_str().to_string();
        let new_theme = snapshot.theme_for(&target_str);
        let changed = new_theme != self.ui.theme;
        self.palette = snapshot;
        self.ui.theme = new_theme;
        self.ui.theme_busy = true;
        self.ui.message = None;
        if changed {
            self.renderer.clear_cache();
            self.refresh_background();
        }
        self.schedule_redraw();

        let tx = self.tx.clone();
        let target_for_thread = target_str.clone();
        self.theme_job = Some(target_str);
        let spawned = std::thread::Builder::new()
            .name("theme-set".into())
            .spawn(move || {
                let result = config::set_theme_mode(&target_for_thread);
                let _ = tx.send(Msg::ThemeModeDone {
                    target: target_for_thread,
                    result,
                });
            });
        if spawned.is_err() {
            self.theme_job = None;
            self.ui.theme_busy = false;
            self.ui.theme = self.palette.active();
            self.show_message("Could not start theme switch".to_string());
            self.schedule_redraw();
            return Err("could not start theme worker".to_string());
        }
        Ok(())
    }

    fn select_random(&mut self) {
        let len = self.ui.filtered.len();
        if len == 0 {
            return;
        }
        let current = self.ui.current.clone();
        let mut pool: Vec<usize> = (0..len)
            .filter(|&pos| {
                let item = &self.ui.all[self.ui.filtered[pos]];
                Some(&item.path) != current.as_ref()
            })
            .collect();
        if pool.is_empty() {
            pool = (0..len).collect();
        }
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as usize)
            .unwrap_or(0);
        let mut pick = pool[nanos % pool.len()];
        if pool.len() > 1 && pick == self.ui.selected {
            if let Some(position) = pool.iter().position(|&value| value == pick) {
                pick = pool[(position + 1) % pool.len()];
            }
        }
        self.ui.selected = pick;
        self.ui.remember_selection();
        self.ui.focus = Focus::List;
        self.selection_changed();
    }

    fn reload_items(&mut self) {
        self.full_failed.clear();
        self.thumb_failed.clear();
        let snapshot = PaletteSnapshot::load();
        self.palette = snapshot;
        let theme = self.palette.active();
        let dir = config::wallpaper_dir();
        let scan = wallpapers::scan(&dir);
        self.ui.apply_library(
            theme,
            dir.display().to_string(),
            scan,
            config::current_wallpaper(),
            false,
        );
        self.reconcile_media();
        self.spawn_thumb_worker();
        let frame = self.ui_frame();
        if self.ui.view == ViewMode::Grid {
            self.ui.ensure_grid_visible(&frame.grid);
        }
        self.sync_grid_scroll_animation();
        self.schedule_redraw();
    }

    fn quick_thumb(&self, path: &Path) -> Option<Pixmap> {
        if let Some(pixmap) = self.thumbs.get(path) {
            return Some(pixmap.clone());
        }
        let item = self.ui.all.iter().find(|item| item.path == path)?;
        wallpapers::load_thumb_file(&item.thumb)
    }

    fn prepare_initial_background(&mut self) {
        if self.width == 0 || self.height == 0 {
            return;
        }
        let Some(path) = self.ui.selected_path() else {
            return;
        };
        let (width, height) = self.physical_size();
        if let Some(background) = &self.background {
            if background.path == path && background.width == width && background.height == height {
                return;
            }
        }
        let Some(thumb) = self.quick_thumb(&path) else {
            return;
        };
        if let Some(pixmap) =
            Renderer::build_background(Some(&thumb), width, height, &self.ui.theme)
        {
            self.background = Some(BackgroundLayer {
                path,
                width,
                height,
                hires: false,
                pixmap: Arc::new(pixmap),
            });
            self.background_fade = None;
        }
    }

    fn background_source(&self, path: &Path) -> Option<(Arc<Pixmap>, bool)> {
        if let Some(full) = self.images.get(path) {
            return Some((full.clone(), true));
        }
        if let Some(thumb) = self.thumbs.get(path) {
            return Some((Arc::new(thumb.clone()), false));
        }
        let item = self.ui.all.iter().find(|item| item.path == path)?;
        let thumb = wallpapers::load_thumb_file(&item.thumb)?;
        Some((Arc::new(thumb), false))
    }

    fn refresh_background(&mut self) {
        if self.width == 0 || self.height == 0 {
            return;
        }
        let Some(path) = self.ui.selected_path() else {
            return;
        };
        let (width, height) = self.physical_size();
        let Some((source, hires)) = self.background_source(&path) else {
            return;
        };
        if let Some(background) = &self.background {
            if background.path == path
                && background.width == width
                && background.height == height
                && background.hires == hires
            {
                return;
            }
        }
        if let Some(job) = &self.bg_job {
            if job.path == path && job.width == width && job.height == height && job.hires == hires
            {
                return;
            }
        }
        self.bg_gen += 1;
        let generation = self.bg_gen;
        self.bg_job = Some(BackgroundJob {
            generation,
            path: path.clone(),
            width,
            height,
            hires,
        });
        let theme = self.ui.theme.clone();
        let tx = self.tx.clone();
        let spawned = std::thread::Builder::new()
            .name("background".into())
            .spawn(move || {
                let result = Renderer::build_background(Some(&source), width, height, &theme);
                let _ = tx.send(Msg::Background {
                    generation,
                    path,
                    width,
                    height,
                    hires,
                    result,
                });
            });
        if spawned.is_err() {
            self.bg_job = None;
        }
    }

    fn ensure_background(&mut self) {
        if self.width == 0 || self.height == 0 {
            return;
        }
        let Some(path) = self.ui.selected_path() else {
            return;
        };
        let (width, height) = self.physical_size();
        let desired_hires = self.images.contains_key(&path);
        if let Some(background) = &self.background {
            if background.path == path
                && background.width == width
                && background.height == height
                && (background.hires || !desired_hires)
            {
                return;
            }
        }
        if let Some(job) = &self.bg_job {
            if job.path == path
                && job.width == width
                && job.height == height
                && job.hires == desired_hires
            {
                return;
            }
        }
        self.refresh_background();
    }

    fn request_full_image(&mut self) {
        if self.width == 0 || self.height == 0 {
            return;
        }
        let Some(path) = self.ui.selected_path() else {
            return;
        };
        let (width, height) = self.physical_size();
        let item_key = self
            .ui
            .all
            .iter()
            .find(|item| item.path == path)
            .map(|item| item.cache_key)
            .unwrap_or(0);
        if self.images.contains_key(&path) {
            return;
        }
        if self.full_failed.get(&path) == Some(&item_key) {
            return;
        }
        if self.full_job.is_some() {
            return;
        }
        self.full_gen += 1;
        let generation = self.full_gen;
        self.full_job = Some((generation, path.clone(), width, height));
        let tx = self.tx.clone();
        let job_path = path.clone();
        let spawned = std::thread::Builder::new()
            .name("full-image".into())
            .spawn(move || {
                let result = wallpapers::load_full(&job_path, width, height);
                let _ = tx.send(Msg::Full {
                    generation,
                    path: job_path,
                    width,
                    height,
                    result,
                });
            });
        if spawned.is_err() {
            self.full_job = None;
            self.full_failed.insert(path, item_key);
        }
    }

    fn draw(&mut self) {
        if !self.visible || !self.configured || self.width == 0 || self.height == 0 {
            return;
        }
        let draw_started = Instant::now();
        self.ui.theme_busy = self.theme_job.is_some() || self.apply_job.is_some();
        self.ui.loading = self.thumbs_job.is_some();
        let now = Instant::now();
        if self.ui.hover != self.last_hover {
            self.last_hover = self.ui.hover;
            self.hover_anim = Some(now);
        }
        let hover_t = self
            .hover_anim
            .map(|start| (now.duration_since(start).as_secs_f32() / 0.12).clamp(0.0, 1.0))
            .unwrap_or(1.0);
        if hover_t >= 1.0 {
            self.hover_anim = None;
        }
        self.ui.hover_t = hover_t;
        if self.ui.selected != self.last_selected || self.ui.color_filter != self.last_filter {
            self.last_selected = self.ui.selected;
            self.last_filter = self.ui.color_filter;
            self.select_anim = Some(now);
        }
        let select_t = self
            .select_anim
            .map(|start| (now.duration_since(start).as_secs_f32() / 0.18).clamp(0.0, 1.0))
            .unwrap_or(1.0);
        if select_t >= 1.0 {
            self.select_anim = None;
        }
        self.ui.select_t = select_t;
        let was_animating = self.animating() || self.background_fade.is_some();
        self.ensure_background();
        self.request_full_image();
        if self.ui.view == ViewMode::Carousel {
            let current_arc = self
                .ui
                .selected_path()
                .and_then(|path| self.images.get(&path).cloned());
            self.renderer.prewarm_cards(
                self.width,
                self.height,
                self.render_scale(),
                &self.ui,
                &self.thumbs,
                current_arc.as_deref(),
            );
        }
        if !self.instant {
            self.start_card_animation();
        }

        let width = self.width;
        let height = self.height;
        let (physical_w, physical_h) = self.physical_size();
        let render_scale = self.render_scale();
        let stride = (physical_w.saturating_mul(4)) as i32;
        let background = self.background.as_ref().map(|layer| layer.pixmap.as_ref());
        let fade_elapsed = self
            .background_fade
            .as_ref()
            .map(|(start, _)| start.elapsed())
            .unwrap_or(Duration::MAX);
        let fade = if self.instant || fade_elapsed >= Duration::from_millis(200) {
            None
        } else {
            self.background_fade.as_ref().map(|(_, pixmap)| {
                let t = (fade_elapsed.as_secs_f32() / 0.2).clamp(0.0, 1.0);
                let eased = 1.0 - (1.0 - t).powi(3);
                (pixmap.as_ref(), eased)
            })
        };

        let card_x = self.card_positions();
        let current_arc = self
            .ui
            .selected_path()
            .and_then(|path| self.images.get(&path).cloned());
        let now_anim = Instant::now();
        let card_animating = self
            .card_anim
            .values()
            .any(|animation| animation.running(now_anim));
        let grid_scroll = self
            .grid_scroll_anim
            .as_ref()
            .filter(|animation| animation.running(now_anim))
            .map(|animation| animation.value(now_anim));
        let scene = crate::render::Scene {
            thumbs: &self.thumbs,
            current_image: current_arc.as_deref(),
            background,
            background_fade: fade,
            card_x: Some(&card_x),
            animating: card_animating || grid_scroll.is_some(),
            grid_scroll,
        };
        if self
            .frame_buf
            .as_ref()
            .map(|pixmap| pixmap.width() != physical_w || pixmap.height() != physical_h)
            .unwrap_or(true)
        {
            self.frame_buf = Pixmap::new(physical_w, physical_h);
        }
        let Some(frame_buf) = self.frame_buf.as_mut() else {
            self.frame_pending = false;
            return;
        };
        let update =
            self.renderer
                .render_layered(frame_buf, width, height, render_scale, &self.ui, &scene);
        let Some(update) = update else {
            self.frame_pending = false;
            eprintln!("wallpaper-picker: render failed");
            config::log_error("render failed");
            return;
        };
        let damage_rects = match update {
            crate::render::FrameUpdate::Full => vec![crate::render::DamageRect {
                x: 0,
                y: 0,
                w: physical_w,
                h: physical_h,
            }],
            crate::render::FrameUpdate::Rects(rects) => rects,
            crate::render::FrameUpdate::Unchanged => {
                if fade_elapsed >= Duration::from_millis(200) {
                    self.background_fade = None;
                }
                self.instant = false;
                return;
            }
        };

        if fade_elapsed >= Duration::from_millis(200) {
            self.background_fade = None;
        }
        self.instant = false;

        let now_animating = self.animating() || self.background_fade.is_some();
        if now_animating {
            self.request_frame();
        }

        let Some(buffer_pair) = ({
            let Some(pool) = self.pool.as_mut() else {
                self.frame_pending = false;
                return;
            };
            match pool.create_buffer(
                physical_w as i32,
                physical_h as i32,
                stride,
                self.shm_format,
            ) {
                Ok(pair) => Some(pair),
                Err(err) => {
                    eprintln!("wallpaper-picker: could not create buffer: {err}");
                    config::log_error(&format!("create buffer: {err}"));
                    self.frame_pending = false;
                    self.needs_redraw = true;
                    None
                }
            }
        }) else {
            return;
        };
        let (buffer, canvas) = buffer_pair;
        let Some(frame_buf) = self.frame_buf.as_ref() else {
            self.frame_pending = false;
            return;
        };

        let swizzle = self.shm_format != wl_shm::Format::Abgr8888;
        let full_damage = damage_rects.len() == 1
            && damage_rects[0].x == 0
            && damage_rects[0].y == 0
            && damage_rects[0].w == physical_w
            && damage_rects[0].h == physical_h;
        if full_damage {
            if swizzle {
                crate::render::swizzle_argb(canvas, frame_buf.data());
            } else {
                canvas.copy_from_slice(frame_buf.data());
            }
        } else {
            crate::render::copy_damage_to_shm(
                canvas,
                frame_buf.data(),
                physical_w,
                &damage_rects,
                swizzle,
            );
        }

        let Some(layer) = self.layer.as_ref() else {
            self.frame_pending = false;
            return;
        };
        let surface = layer.wl_surface();
        if self.fractional_active() {
            surface.set_buffer_scale(1);
            if let Some(viewport) = &self.viewport {
                viewport.set_source(0.0, 0.0, physical_w as f64, physical_h as f64);
                viewport.set_destination(self.width as i32, self.height as i32);
            }
        } else {
            surface.set_buffer_scale(self.scale);
        }
        if full_damage {
            surface.damage_buffer(0, 0, physical_w as i32, physical_h as i32);
        } else {
            for rect in &damage_rects {
                surface.damage_buffer(rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32);
            }
        }
        if buffer.attach_to(surface).is_err() {
            eprintln!("wallpaper-picker: could not attach buffer");
            self.frame_pending = false;
            self.needs_redraw = true;
            return;
        }
        layer.commit();
        if was_animating && !now_animating {
            self.needs_redraw = true;
            self.schedule_redraw();
        }
        if self.trace {
            eprintln!(
                "draw {:.1} ms",
                draw_started.elapsed().as_secs_f64() * 1000.0
            );
        }
    }

    fn draw_static(&mut self) {
        self.card_anim.clear();
        self.instant = true;
        self.schedule_redraw();
    }

    fn schedule_redraw(&mut self) {
        self.needs_redraw = true;
        if self.visible && self.configured {
            let was_pending = self.frame_pending;
            self.request_frame();
            if !was_pending {
                if let Some(layer) = self.layer.as_ref() {
                    layer.wl_surface().damage_buffer(0, 0, 1, 1);
                    layer.commit();
                }
            }
        }
    }

    fn start_card_animation(&mut self) {
        if self.width == 0 || self.height == 0 {
            return;
        }

        let frame = self.ui_frame();
        let now = Instant::now();
        let mut visible = Vec::new();

        for (index, delta) in self.ui.visible_carousel() {
            let Some(&item_index) = self.ui.filtered.get(index) else {
                continue;
            };
            let id = self.ui.all[item_index].cache_key;
            let target = frame.carousel.card_x(delta);
            visible.push(id);

            if delta == 0 {
                self.card_anim.insert(
                    id,
                    CardAnimation {
                        from: target,
                        to: target,
                        start: now,
                    },
                );
            } else {
                match self.card_anim.get_mut(&id) {
                    Some(animation) if (animation.to - target).abs() > 0.1 => {
                        let current = animation.value(now);
                        animation.from = current;
                        animation.to = target;
                        animation.start = now;
                    }
                    Some(_) => {}
                    None => {
                        self.card_anim.insert(
                            id,
                            CardAnimation {
                                from: target,
                                to: target,
                                start: now,
                            },
                        );
                    }
                }
            }
        }

        self.card_anim.retain(|id, _| visible.contains(id));
    }

    fn card_positions(&self) -> HashMap<u64, f32> {
        let frame = self.ui_frame();
        let now = Instant::now();

        self.ui
            .visible_carousel()
            .into_iter()
            .filter_map(|(index, delta)| {
                let item_index = *self.ui.filtered.get(index)?;
                let id = self.ui.all[item_index].cache_key;
                let target = frame.carousel.card_x(delta);
                let x = if delta == 0 {
                    target
                } else {
                    self.card_anim
                        .get(&id)
                        .map(|animation| animation.value(now))
                        .unwrap_or(target)
                };
                Some((id, x))
            })
            .collect()
    }

    fn animating(&self) -> bool {
        let now = Instant::now();
        let fading = self
            .background_fade
            .as_ref()
            .map(|(start, _)| start.elapsed() < Duration::from_millis(200))
            .unwrap_or(false);
        fading
            || (self.visible && self.configured && self.thumbs_job.is_some())
            || self
                .hover_anim
                .map(|start| now.duration_since(start).as_secs_f32() < 0.12)
                .unwrap_or(false)
            || self
                .select_anim
                .map(|start| now.duration_since(start).as_secs_f32() < 0.18)
                .unwrap_or(false)
            || self
                .card_anim
                .values()
                .any(|animation| animation.running(now))
            || self
                .grid_scroll_anim
                .as_ref()
                .map(|animation| animation.running(now))
                .unwrap_or(false)
    }

    fn request_frame(&mut self) {
        if self.frame_pending || !self.configured {
            return;
        }
        let Some(layer) = self.layer.as_ref() else {
            return;
        };
        self.frame_pending = true;
        let surface = layer.wl_surface();
        surface.frame(&self.qh, FrameCallbackData(surface.clone()));
    }

    fn hit_at(&self, frame: &Frame, x: f32, y: f32) -> Hover {
        let positions = self.card_positions();
        self.ui.hit_with(frame, x, y, |id, delta| {
            positions
                .get(&id)
                .copied()
                .unwrap_or_else(|| frame.carousel.card_x(delta))
        })
    }

    fn recompute_hover(&mut self) {
        if !self.visible {
            return;
        }
        let Some((x, y)) = self.last_pointer else {
            return;
        };
        let frame = self.ui_frame();
        let hover = self.hit_at(&frame, x, y);
        if hover != self.ui.hover {
            self.ui.hover = hover;
            self.update_cursor();
            self.schedule_redraw();
        }
    }

    fn update_cursor(&mut self) {
        if !self.visible {
            return;
        }
        let Some(serial) = self.pointer_serial else {
            return;
        };
        let shape = match self.ui.hover {
            Hover::Search => Shape::Text,
            Hover::Label => Shape::Default,
            Hover::GridButton
            | Hover::Refresh
            | Hover::Random
            | Hover::Theme
            | Hover::Dot(_)
            | Hover::SearchClear
            | Hover::Close
            | Hover::Card(_)
            | Hover::Tile(_)
            | Hover::Retry => Shape::Pointer,
            Hover::None => Shape::Default,
        };
        if self.cursor_current == Some(shape) {
            return;
        }
        let Some(device) = &self.cursor_device else {
            return;
        };
        device.set_shape(serial, shape);
        self.cursor_current = Some(shape);
    }

    fn selection_changed(&mut self) {
        let frame = self.ui_frame();
        if self.ui.view == ViewMode::Grid {
            self.ui.ensure_grid_visible(&frame.grid);
        }
        self.sync_grid_scroll_animation();
        if self.visible {
            self.ensure_background();
        }
        self.schedule_redraw();
    }

    fn sync_grid_scroll_animation(&mut self) {
        if self.ui.view != ViewMode::Grid {
            self.grid_scroll_anim = None;
            self.grid_scroll_target = self.ui.scroll_row as f32;
            return;
        }
        let target = self.ui.scroll_row as f32;
        if (target - self.grid_scroll_target).abs() < 0.001 {
            return;
        }
        let now = Instant::now();
        let from = match self.grid_scroll_anim {
            Some(anim) if anim.running(now) => anim.value(now),
            _ => self.grid_scroll_target,
        };
        self.grid_scroll_target = target;
        if (from - target).abs() > 0.005 {
            self.grid_scroll_anim = Some(GridScrollAnimation {
                from,
                to: target,
                start: now,
            });
        } else {
            self.grid_scroll_anim = None;
        }
    }

    fn show_message(&mut self, message: String) {
        self.ui.message = Some(message);
        self.toast_gen += 1;
        let generation = self.toast_gen;
        let handle = self.loop_handle.clone();
        let _ = handle.insert_source(
            calloop::timer::Timer::from_duration(Duration::from_millis(4000)),
            move |_, _, daemon| {
                if daemon.toast_gen == generation {
                    daemon.ui.message = None;
                    daemon.schedule_redraw();
                }
                calloop::timer::TimeoutAction::Drop
            },
        );
        self.schedule_redraw();
    }

    fn schedule_search_filter(&mut self) {
        self.search_gen += 1;
        let generation = self.search_gen;
        let handle = self.loop_handle.clone();
        let _ = handle.insert_source(
            calloop::timer::Timer::from_duration(Duration::from_millis(100)),
            move |_, _, daemon| {
                if daemon.search_gen == generation {
                    daemon.finish_search_filter();
                }
                calloop::timer::TimeoutAction::Drop
            },
        );
    }

    fn finish_search_filter(&mut self) {
        let keep = self.search_keep.take();
        self.ui.rebuild(keep);
        let frame = self.ui_frame();
        if self.ui.view == ViewMode::Grid {
            self.ui.ensure_grid_visible(&frame.grid);
        }
        self.after_filter_change();
    }

    fn flush_search_filter(&mut self) {
        if self.search_keep.is_some() {
            self.finish_search_filter();
        }
    }

    fn search_edit(&mut self, query: String, caret: usize) {
        if self.search_keep.is_none() {
            self.search_keep = self
                .ui
                .selected_path()
                .or_else(|| self.ui.remembered.clone());
        }
        self.ui.caret = caret.min(query.chars().count());
        self.ui.query = query;
        self.ui.selection = None;
        self.ui.selection_anchor = None;
        self.schedule_search_filter();
        self.schedule_redraw();
    }

    fn search_selection(&self) -> Option<(usize, usize)> {
        let (a, b) = self.ui.selection?;
        let len = self.ui.query.chars().count();
        let start = a.min(b).min(len);
        let end = a.max(b).min(len);
        if start < end {
            Some((start, end))
        } else {
            None
        }
    }

    fn search_commit(&mut self, query: String, caret: usize) {
        self.search_gen += 1;
        self.search_keep = None;
        self.ui.set_query_at(query, caret);
        self.after_filter_change();
        self.draw_static();
    }

    fn search_replace(&mut self, start: usize, end: usize, insert: &str) {
        let len = self.ui.query.chars().count();
        let start = start.min(len);
        let end = end.min(len).max(start);
        let mut chars: Vec<char> = self.ui.query.chars().collect();
        let inserted: Vec<char> = insert.chars().collect();
        let max_chars = 256usize;
        let available = max_chars.saturating_sub(chars.len().saturating_sub(end - start));
        let take = inserted.len().min(available);
        chars.splice(start..end, inserted.into_iter().take(take));
        let new_query: String = chars.into_iter().collect();
        self.search_edit(new_query, start + take);
    }

    fn search_move_caret(&mut self, caret: usize, extend: bool) {
        let len = self.ui.query.chars().count();
        let old = self.ui.caret.min(len);
        let next = caret.min(len);
        if extend {
            let anchor = self.ui.selection_anchor.unwrap_or(old);
            self.ui.selection_anchor = Some(anchor);
            let (a, b) = if anchor <= next {
                (anchor, next)
            } else {
                (next, anchor)
            };
            self.ui.selection = if a == b { None } else { Some((a, b)) };
        } else {
            self.ui.selection = None;
            self.ui.selection_anchor = None;
        }
        self.ui.caret = next;
        self.schedule_redraw();
    }

    fn search_caret_from_x(&self, frame: &Frame, x: f32) -> usize {
        let len = self.ui.query.chars().count();
        if len == 0 {
            return 0;
        }
        let search = frame.bar.search;
        let scale = (search.w / 200.0).clamp(0.55, 1.0);
        let size = (14.0 * scale).max(9.0);
        let text_x = search.x + 32.0 * scale;
        let clip_x1 = search.right() - 24.0 * scale;
        let available = (clip_x1 - text_x).max(1.0);
        let prefix: String = self.ui.query.chars().take(self.ui.caret.min(len)).collect();
        let prefix_w = self.renderer.text.width(&prefix, size, false);
        let total_w = self.renderer.text.width(&self.ui.query, size, false);
        let scroll = if total_w <= available {
            0.0
        } else {
            (prefix_w - (available - 8.0)).clamp(0.0, (total_w - available).max(0.0))
        };
        let target = (x - text_x + scroll).max(0.0);
        let chars: Vec<char> = self.ui.query.chars().collect();
        let mut low = 0usize;
        let mut high = len;
        while low < high {
            let mid = (low + high).div_ceil(2);
            let candidate: String = chars[..mid].iter().collect();
            if self.renderer.text.width(&candidate, size, false) <= target {
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        low
    }

    fn search_drag_update(&mut self, x: f32, anchor: usize) {
        let frame = self.ui_frame();
        let caret = self.search_caret_from_x(&frame, x);
        let (start, end) = if anchor <= caret {
            (anchor, caret)
        } else {
            (caret, anchor)
        };
        self.ui.focus = Focus::Search;
        self.ui.caret = caret;
        self.ui.selection_anchor = Some(anchor);
        self.ui.selection = if start == end {
            None
        } else {
            Some((start, end))
        };
        self.schedule_redraw();
    }

    fn on_key(&mut self, event: KeyEvent, repeat: bool) {
        if !self.visible {
            return;
        }
        if self.ui.tag_edit.is_some() {
            self.on_key_tag(event, repeat);
            return;
        }
        if self.ui.show_help {
            let toggle = (event.keysym == Keysym::Escape && !repeat)
                || (!repeat
                    && ((event.raw_code == 53 && self.shift)
                        || event.utf8.as_deref() == Some("?")));
            if toggle {
                self.ui.show_help = false;
                self.schedule_redraw();
            }
            return;
        }
        if self.ui.focus == Focus::Search {
            self.on_key_search(event, repeat);
        } else {
            self.on_key_list(event, repeat);
        }
    }

    fn on_key_search(&mut self, event: KeyEvent, repeat: bool) {
        let len = self.ui.query.chars().count();
        let ctrl = self.ctrl;
        let shift = self.shift;

        if event.keysym == Keysym::Escape {
            if repeat {
                return;
            }
            if self.ui.selection.is_some() {
                self.ui.selection = None;
                self.ui.selection_anchor = None;
                self.schedule_redraw();
                return;
            }
            if !self.ui.query.is_empty() {
                self.search_commit(String::new(), 0);
            } else {
                self.ui.focus = Focus::List;
                self.schedule_redraw();
            }
            return;
        }
        if event.keysym == Keysym::Return || event.keysym == Keysym::KP_Enter {
            if repeat {
                return;
            }
            self.flush_search_filter();
            if let Some(path) = self.ui.selected_path() {
                self.start_apply(path, None);
            }
            return;
        }
        if event.keysym == Keysym::Down {
            self.ui.focus = Focus::List;
            self.ui.hover = Hover::None;
            self.schedule_redraw();
            return;
        }

        if ctrl {
            match event.keysym {
                Keysym::a | Keysym::A => {
                    if len > 0 {
                        self.ui.caret = len;
                        self.ui.selection = Some((0, len));
                        self.ui.selection_anchor = Some(0);
                        self.schedule_redraw();
                    }
                    return;
                }
                Keysym::c | Keysym::C => {
                    if let Some((start, end)) = self.search_selection() {
                        self.ui.clipboard = self
                            .ui
                            .query
                            .chars()
                            .skip(start)
                            .take(end - start)
                            .collect();
                    }
                    return;
                }
                Keysym::x | Keysym::X => {
                    if let Some((start, end)) = self.search_selection() {
                        let text: String = self
                            .ui
                            .query
                            .chars()
                            .skip(start)
                            .take(end - start)
                            .collect();
                        self.ui.clipboard = text;
                        self.search_replace(start, end, "");
                    }
                    return;
                }
                Keysym::v | Keysym::V => {
                    let clip = self.ui.clipboard.clone();
                    if !clip.is_empty() {
                        let (start, end) = self
                            .search_selection()
                            .unwrap_or((self.ui.caret.min(len), self.ui.caret.min(len)));
                        self.search_replace(start, end, &clip);
                    }
                    return;
                }
                Keysym::u | Keysym::U => {
                    if len > 0 {
                        self.search_commit(String::new(), 0);
                    }
                    return;
                }
                Keysym::BackSpace => {
                    if let Some((start, end)) = self.search_selection() {
                        self.search_replace(start, end, "");
                    } else {
                        let chars: Vec<char> = self.ui.query.chars().collect();
                        let caret = self.ui.caret.min(len);
                        let start = prev_word(&chars, caret);
                        self.search_replace(start, caret, "");
                    }
                    return;
                }
                Keysym::Delete => {
                    if let Some((start, end)) = self.search_selection() {
                        self.search_replace(start, end, "");
                    } else {
                        let chars: Vec<char> = self.ui.query.chars().collect();
                        let caret = self.ui.caret.min(len);
                        let end = next_word(&chars, caret);
                        self.search_replace(caret, end, "");
                    }
                    return;
                }
                Keysym::Left => {
                    let chars: Vec<char> = self.ui.query.chars().collect();
                    let target = prev_word(&chars, self.ui.caret.min(len));
                    self.search_move_caret(target, shift);
                    return;
                }
                Keysym::Right => {
                    let chars: Vec<char> = self.ui.query.chars().collect();
                    let target = next_word(&chars, self.ui.caret.min(len));
                    self.search_move_caret(target, shift);
                    return;
                }
                _ => return,
            }
        }

        if event.keysym == Keysym::Left {
            let caret = self.ui.caret.min(len).saturating_sub(1);
            self.search_move_caret(caret, shift);
            return;
        }
        if event.keysym == Keysym::Right {
            let caret = (self.ui.caret.min(len) + 1).min(len);
            self.search_move_caret(caret, shift);
            return;
        }
        if event.keysym == Keysym::Home {
            self.search_move_caret(0, shift);
            return;
        }
        if event.keysym == Keysym::End {
            self.search_move_caret(len, shift);
            return;
        }
        if event.keysym == Keysym::BackSpace {
            if let Some((start, end)) = self.search_selection() {
                self.search_replace(start, end, "");
            } else if self.ui.caret > 0 {
                let caret = self.ui.caret.min(len);
                self.search_replace(caret - 1, caret, "");
            }
            return;
        }
        if event.keysym == Keysym::Delete {
            if let Some((start, end)) = self.search_selection() {
                self.search_replace(start, end, "");
            } else if self.ui.caret < len {
                let caret = self.ui.caret;
                self.search_replace(caret, caret + 1, "");
            }
            return;
        }
        if self.alt {
            return;
        }
        if let Some(text) = &event.utf8 {
            let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
            if !filtered.is_empty() {
                if let Some((start, end)) = self.search_selection() {
                    self.search_replace(start, end, &filtered);
                } else {
                    let caret = self.ui.caret.min(len);
                    self.search_replace(caret, caret, &filtered);
                }
            }
        }
    }

    fn refresh_library_views(&mut self, keep: Option<PathBuf>) {
        self.ui.favorites = self.library.favorites.clone();
        self.ui.tags = self.library.tags.clone();
        self.ui.sort = self.library.sort;
        self.ui.rebuild(keep);
        let frame = self.ui_frame();
        if self.ui.view == ViewMode::Grid {
            self.ui.ensure_grid_visible(&frame.grid);
        }
        self.after_filter_change();
    }

    fn open_tag_editor(&mut self) {
        let Some(item) = self.ui.selected_item().cloned() else {
            return;
        };
        let tags = self.library.tags_for(&item.name).join(", ");
        let caret = tags.chars().count();
        self.ui.tag_edit = Some(TagEdit {
            name: item.name,
            input: tags,
            caret,
        });
        self.ui.focus = Focus::List;
        self.schedule_redraw();
    }

    fn on_key_tag(&mut self, event: KeyEvent, repeat: bool) {
        if event.keysym == Keysym::Escape {
            if !repeat {
                self.ui.tag_edit = None;
                self.schedule_redraw();
            }
            return;
        }
        if event.keysym == Keysym::Return || event.keysym == Keysym::KP_Enter {
            if repeat {
                return;
            }
            let Some(edit) = self.ui.tag_edit.take() else {
                return;
            };
            self.library.set_tags(&edit.name, &edit.input);
            let saved = self.library.save();
            let keep = self.ui.selected_path();
            self.refresh_library_views(keep);
            match saved {
                Ok(()) => self.show_message(format!("Tags saved: {}", edit.name)),
                Err(err) => self.show_message(format!("Could not save tags: {err}")),
            }
            return;
        }
        let len = self
            .ui
            .tag_edit
            .as_ref()
            .map(|edit| edit.input.chars().count())
            .unwrap_or(0);
        if self.ctrl {
            if matches!(event.keysym, Keysym::u | Keysym::U) {
                if let Some(edit) = self.ui.tag_edit.as_mut() {
                    edit.input.clear();
                    edit.caret = 0;
                }
                self.schedule_redraw();
            }
            return;
        }
        if self.alt {
            return;
        }
        let mut changed = false;
        if let Some(edit) = self.ui.tag_edit.as_mut() {
            let caret = edit.caret.min(len);
            match event.keysym {
                Keysym::Left => {
                    edit.caret = caret.saturating_sub(1);
                }
                Keysym::Right => {
                    edit.caret = (caret + 1).min(len);
                }
                Keysym::Home => {
                    edit.caret = 0;
                }
                Keysym::End => {
                    edit.caret = len;
                }
                Keysym::BackSpace => {
                    if caret > 0 {
                        let mut chars: Vec<char> = edit.input.chars().collect();
                        chars.remove(caret - 1);
                        edit.input = chars.into_iter().collect();
                        edit.caret = caret - 1;
                        changed = true;
                    }
                }
                Keysym::Delete => {
                    if caret < len {
                        let mut chars: Vec<char> = edit.input.chars().collect();
                        chars.remove(caret);
                        edit.input = chars.into_iter().collect();
                        changed = true;
                    }
                }
                _ => {
                    if let Some(text) = &event.utf8 {
                        let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
                        if !filtered.is_empty() && len < 160 {
                            let take = (160 - len).min(filtered.chars().count());
                            let mut chars: Vec<char> = edit.input.chars().collect();
                            let insert: Vec<char> = filtered.chars().take(take).collect();
                            chars.splice(caret..caret, insert.iter().copied());
                            edit.input = chars.into_iter().collect();
                            edit.caret = caret + insert.len();
                            changed = true;
                        }
                    }
                }
            }
        }
        if changed
            || !matches!(
                event.keysym,
                Keysym::Left | Keysym::Right | Keysym::Home | Keysym::End
            )
        {
            self.schedule_redraw();
        }
    }

    fn on_key_list(&mut self, event: KeyEvent, repeat: bool) {
        let frame = self.ui_frame();
        let cols = frame.grid.cols;

        if event.keysym == Keysym::Escape {
            if !repeat {
                if self.ui.show_help {
                    self.ui.show_help = false;
                    self.schedule_redraw();
                } else {
                    self.close();
                }
            }
            return;
        }

        if event.keysym == Keysym::Return || event.keysym == Keysym::KP_Enter {
            if repeat {
                return;
            }
            if let Some(path) = self.ui.selected_path() {
                self.start_apply(path, None);
            }
            return;
        }

        if event.keysym == Keysym::Home || event.keysym == Keysym::End {
            if self.ui.view == ViewMode::Grid {
                self.ui.grid_home_end(cols, event.keysym == Keysym::End);
                self.selection_changed();
            } else if !self.ui.filtered.is_empty() {
                self.ui.selected = if event.keysym == Keysym::End {
                    self.ui.filtered.len() - 1
                } else {
                    0
                };
                self.ui.remember_selection();
                self.selection_changed();
            }
            return;
        }
        if event.keysym == Keysym::Prior || event.keysym == Keysym::Next {
            let direction = if event.keysym == Keysym::Prior { -1 } else { 1 };
            if self.ui.view == ViewMode::Grid {
                self.ui.grid_page(direction, cols, frame.grid.rows_visible);
                self.selection_changed();
            } else if !self.ui.filtered.is_empty() {
                let len = self.ui.filtered.len();
                self.ui.selected = if direction < 0 {
                    self.ui.selected.saturating_sub(4)
                } else {
                    (self.ui.selected + 4).min(len - 1)
                };
                self.ui.remember_selection();
                self.selection_changed();
            }
            return;
        }

        let horizontal = if event.keysym == Keysym::Left {
            Some(-1)
        } else if event.keysym == Keysym::Right {
            Some(1)
        } else {
            None
        };

        if let Some(direction) = horizontal {
            if self.shift && self.ui.view == ViewMode::Carousel {
                self.ui.cycle_filter(direction);
                self.after_filter_change();
            } else if self.ui.view == ViewMode::Carousel {
                self.ui.step(direction);
                self.selection_changed();
            } else {
                self.ui.move_grid(direction, 0, cols);
                self.selection_changed();
            }
            return;
        }

        if event.keysym == Keysym::Up || event.keysym == Keysym::Down {
            if self.ui.view == ViewMode::Grid {
                let direction = if event.keysym == Keysym::Up { -1 } else { 1 };
                self.ui.move_grid(0, direction, cols);
                self.selection_changed();
            }
            return;
        }

        if self.ctrl || self.alt {
            return;
        }

        let mut key = event
            .utf8
            .as_ref()
            .and_then(|text| text.chars().next())
            .map(|ch| ch.to_ascii_lowercase());
        if event.raw_code == 53 && self.shift {
            key = Some('?');
        } else {
            match event.raw_code {
                19 => key = Some('r'),
                34 => key = Some('g'),
                53 => key = Some('/'),
                35 => key = Some('h'),
                36 => key = Some('j'),
                37 => key = Some('k'),
                38 => key = Some('l'),
                33 => key = Some('f'),
                31 => key = Some('s'),
                20 => key = Some('t'),
                _ => {}
            }
        }
        let Some(lower) = key else {
            return;
        };

        match lower {
            '/' => {
                if repeat {
                    return;
                }
                self.ui.focus = Focus::Search;
                self.ui.caret = self.ui.query.chars().count();
                self.schedule_redraw();
            }
            'r' => {
                if repeat {
                    return;
                }
                self.select_random();
            }
            'g' => {
                if repeat {
                    return;
                }
                self.ui.toggle_view();
                self.ui.hover = Hover::None;
                self.after_filter_change();
            }
            '?' => {
                if repeat {
                    return;
                }
                self.ui.show_help = !self.ui.show_help;
                self.schedule_redraw();
            }
            'f' => {
                if repeat {
                    return;
                }
                let Some(item) = self.ui.selected_item().cloned() else {
                    return;
                };
                let added = self.library.toggle_favorite(&item.name);
                let saved = self.library.save();
                let keep = self.ui.selected_path();
                self.refresh_library_views(keep);
                match saved {
                    Ok(()) => self.show_message(if added {
                        format!("★ Added to favorites: {}", item.name)
                    } else {
                        format!("Removed from favorites: {}", item.name)
                    }),
                    Err(err) => self.show_message(format!("Could not save favorites: {err}")),
                }
            }
            's' => {
                if repeat {
                    return;
                }
                self.library.sort = self.library.sort.next();
                let saved = self.library.save();
                let keep = self.ui.selected_path();
                self.refresh_library_views(keep);
                match saved {
                    Ok(()) => self.show_message(format!("Sort: {}", self.library.sort.label())),
                    Err(err) => self.show_message(format!("Could not save sort: {err}")),
                }
            }
            't' => {
                if repeat {
                    return;
                }
                self.open_tag_editor();
            }
            'h' => {
                if self.ui.view == ViewMode::Carousel {
                    self.ui.step(-1);
                } else {
                    self.ui.move_grid(-1, 0, cols);
                }
                self.selection_changed();
            }
            'l' => {
                if self.ui.view == ViewMode::Carousel {
                    self.ui.step(1);
                } else {
                    self.ui.move_grid(1, 0, cols);
                }
                self.selection_changed();
            }
            'k' => {
                if self.ui.view == ViewMode::Carousel {
                    self.ui.step(-1);
                } else {
                    self.ui.move_grid(0, -1, cols);
                }
                self.selection_changed();
            }
            'j' => {
                if self.ui.view == ViewMode::Carousel {
                    self.ui.step(1);
                } else {
                    self.ui.move_grid(0, 1, cols);
                }
                self.selection_changed();
            }
            _ => {}
        }
    }

    fn on_click(&mut self, x: f32, y: f32) {
        if !self.visible {
            return;
        }
        if self.ui.tag_edit.is_some() {
            return;
        }
        if self.ui.show_help {
            self.ui.show_help = false;
            self.schedule_redraw();
            return;
        }
        self.last_pointer = Some((x, y));
        let frame = self.ui_frame();
        let hover = self.hit_at(&frame, x, y);
        let mut redraw = false;
        match hover {
            Hover::Label => {
                self.ui.focus = Focus::List;
                self.ui.set_filter(0);
                redraw = true;
            }
            Hover::GridButton => {
                self.ui.toggle_view();
                self.ui.hover = Hover::GridButton;
                self.after_filter_change();
            }
            Hover::Refresh => {
                self.ui.focus = Focus::List;
                self.reload_items();
                return;
            }
            Hover::Random => {
                self.ui.focus = Focus::List;
                self.select_random();
                return;
            }
            Hover::Theme => {
                self.ui.focus = Focus::List;
                if let Err(err) = self.start_theme_toggle() {
                    self.show_message(format!("Could not switch theme: {err}"));
                }
                redraw = true;
            }
            Hover::Dot(index) => {
                self.ui.focus = Focus::List;
                self.ui.set_filter(index);
                redraw = true;
            }
            Hover::Search => {
                self.ui.focus = Focus::Search;
                self.ui.caret = self.search_caret_from_x(&frame, x);
                self.ui.selection = None;
                self.ui.selection_anchor = None;
                self.ui.hover = Hover::Search;
                redraw = true;
            }
            Hover::SearchClear => {
                self.search_commit(String::new(), 0);
                self.recompute_hover();
                self.update_cursor();
                return;
            }
            Hover::Close => {
                self.close();
                return;
            }
            Hover::Card(index) | Hover::Tile(index) => {
                if index < self.ui.filtered.len() {
                    self.ui.selected = index;
                    self.ui.remember_selection();
                    self.ui.focus = Focus::List;
                    self.ui.hover = hover;
                    self.selection_changed();
                }
            }
            Hover::Retry => {
                self.ui.focus = Focus::List;
                let filtering = self.ui.color_filter != 0 || !self.ui.query.trim().is_empty();
                if filtering {
                    self.ui.reset_filters();
                    self.after_filter_change();
                } else {
                    self.reload_items();
                }
                return;
            }
            Hover::None => {
                if !frame.content_contains(x, y, self.ui.view) {
                    self.close();
                    return;
                }
                redraw = true;
            }
        }
        if !self.visible {
            return;
        }
        if redraw {
            self.schedule_redraw();
        }
        self.recompute_hover();
        self.update_cursor();
    }

    fn on_motion(&mut self, x: f32, y: f32) {
        if !self.visible {
            return;
        }
        self.last_pointer = Some((x, y));
        self.recompute_hover();
    }

    fn on_leave(&mut self) {
        self.pointer_serial = None;
        self.last_pointer = None;
        self.search_drag = None;
        if self.ui.hover != Hover::None {
            self.ui.hover = Hover::None;
            self.schedule_redraw();
        }
    }

    fn on_axis(
        &mut self,
        horizontal: AxisScroll,
        vertical: AxisScroll,
        source: Option<wl_pointer::AxisSource>,
        x: f32,
        y: f32,
    ) {
        if !self.visible || self.ui.tag_edit.is_some() || self.ui.show_help {
            return;
        }
        self.last_pointer = Some((x, y));
        let frame = self.ui_frame();
        if frame.bar.rect.contains(x, y) {
            return;
        }
        if vertical.stop || horizontal.stop {
            self.wheel_accum = 0.0;
            return;
        }
        let finger = matches!(
            source,
            Some(wl_pointer::AxisSource::Finger | wl_pointer::AxisSource::Continuous)
        );
        let vertical_axis = vertical.value120 != 0
            || vertical.absolute != 0.0
            || horizontal.value120 == 0 && horizontal.absolute == 0.0;
        if self.ui.view == ViewMode::Grid && !vertical_axis {
            return;
        }
        let (step, threshold, cooldown) = if finger {
            let value = if vertical.absolute.abs() >= horizontal.absolute.abs() {
                vertical.absolute
            } else if self.ui.view == ViewMode::Carousel {
                horizontal.absolute
            } else {
                0.0
            };
            (value, 40.0, Duration::from_millis(80))
        } else if vertical.value120 != 0 || vertical.absolute != 0.0 {
            let value = if vertical.value120 != 0 {
                f64::from(vertical.value120)
            } else {
                vertical.absolute
            };
            (value, 120.0, Duration::from_millis(90))
        } else {
            let value = if horizontal.value120 != 0 {
                f64::from(horizontal.value120)
            } else {
                horizontal.absolute
            };
            (value, 120.0, Duration::from_millis(90))
        };
        if step == 0.0 {
            return;
        }
        if self.last_wheel.elapsed() < cooldown {
            self.wheel_accum = 0.0;
            return;
        }
        self.wheel_accum += step;
        if self.wheel_accum.abs() < threshold {
            return;
        }
        let direction = if self.wheel_accum > 0.0 { 1 } else { -1 };
        self.wheel_accum = 0.0;
        self.last_wheel = Instant::now();
        if self.ui.view == ViewMode::Carousel {
            self.ui.step(direction);
            self.ui.hover = Hover::None;
            self.selection_changed();
        } else {
            self.ui
                .scroll_grid(direction, &frame.grid, self.ui.filtered.len());
            self.sync_grid_scroll_animation();
            self.ui.hover = Hover::None;
            self.schedule_redraw();
        }
        self.recompute_hover();
        self.update_cursor();
    }
}

impl CompositorHandler for Daemon {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        new_factor: i32,
    ) {
        let current = self
            .layer
            .as_ref()
            .map(|layer| layer.wl_surface() == surface)
            .unwrap_or(false);
        if !current {
            return;
        }
        let factor = new_factor.clamp(1, 4);
        if self.fractional_active() {
            self.scale = factor;
            if !self.fractional_received {
                let target = factor as u32 * 120;
                if target != self.scale120 {
                    self.scale120 = target;
                    self.renderer.clear_cache();
                    self.card_anim.clear();
                    self.background_fade = None;
                    self.background = None;
                    self.bg_job = None;
                    self.bg_gen += 1;
                    self.full_job = None;
                    self.full_gen += 1;
                    self.images.clear();
                    self.full_failed.clear();
                    if self.visible && self.width > 0 && self.height > 0 {
                        self.prepare_initial_background();
                        self.needs_redraw = true;
                        self.schedule_redraw();
                    }
                }
            }
            return;
        }
        if factor == self.scale {
            return;
        }
        self.scale = factor;
        surface.set_buffer_scale(factor);
        self.renderer.clear_cache();
        self.card_anim.clear();
        self.grid_scroll_anim = None;
        self.grid_scroll_target = self.ui.scroll_row as f32;
        self.background_fade = None;
        self.background = None;
        self.bg_job = None;
        self.bg_gen += 1;
        self.full_job = None;
        self.full_gen += 1;
        self.images.clear();
        self.full_failed.clear();
        self.thumb_failed.clear();
        if self.visible && self.width > 0 && self.height > 0 {
            self.prepare_initial_background();
            self.needs_redraw = true;
            self.schedule_redraw();
        }
    }

    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
        let current = self
            .layer
            .as_ref()
            .map(|layer| layer.wl_surface() == surface)
            .unwrap_or(false);
        if !current {
            return;
        }
        self.frame_pending = false;
        if !self.visible || !self.configured {
            self.needs_redraw = false;
            return;
        }
        if self.needs_redraw || self.animating() || self.instant {
            self.needs_redraw = false;
            self.draw();
        }
    }

    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for Daemon {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.remember_output(&output);
    }

    fn update_output(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.remember_output(&output);
    }

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl LayerShellHandler for Daemon {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        let current = self
            .layer
            .as_ref()
            .map(|current| current == layer)
            .unwrap_or(false);
        if !current {
            return;
        }
        self.teardown_window();
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        let current = self
            .layer
            .as_ref()
            .map(|current| current == layer)
            .unwrap_or(false);
        if !current {
            return;
        }
        let width = if configure.new_size.0 == 0 {
            self.fallback.0
        } else {
            configure.new_size.0
        };
        let height = if configure.new_size.1 == 0 {
            self.fallback.1
        } else {
            configure.new_size.1
        };
        if width == 0 || height == 0 || width > 16_384 || height > 16_384 {
            return;
        }
        let resized = width != self.width || height != self.height;
        self.width = width;
        self.height = height;
        self.configured = true;
        if resized {
            self.renderer.clear_cache();
            self.background_fade = None;
            self.background = None;
            self.bg_job = None;
            self.bg_gen += 1;
            self.full_job = None;
            self.full_gen += 1;
            self.prepare_initial_background();
        }
        if self.visible {
            if self.ui.view == ViewMode::Grid {
                let frame = self.ui_frame();
                self.ui.ensure_grid_visible(&frame.grid);
            }
            self.sync_grid_scroll_animation();
            if !resized && !self.needs_redraw && !self.frame_pending && self.background.is_some() {
                return;
            }
            self.needs_redraw = false;
            self.frame_pending = false;
            self.draw();
        }
    }
}

impl SeatHandler for Daemon {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}

    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            if let Ok(keyboard) = self.seat_state.get_keyboard(qh, &seat, None) {
                self.keyboard = Some(keyboard);
            }
        }

        if capability == Capability::Pointer && self.pointer.is_none() {
            if let Ok(pointer) = self.seat_state.get_pointer(qh, &seat) {
                if let Some(manager) = &self.cursor_shape {
                    self.cursor_device = Some(manager.get_shape_device(&pointer, qh));
                }
                self.pointer = Some(pointer);
            }
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard {
            if let Some(keyboard) = self.keyboard.take() {
                keyboard.release();
            }
        }
        if capability == Capability::Pointer {
            if let Some(pointer) = self.pointer.take() {
                pointer.release();
            }
            self.cursor_device = None;
            self.pointer_serial = None;
            self.cursor_current = None;
            self.pressed = None;
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for Daemon {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        if self
            .layer
            .as_ref()
            .map(|layer| layer.wl_surface() == surface)
            .unwrap_or(false)
        {
            self.ui.message = None;
        }
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        _: u32,
    ) {
        if self
            .layer
            .as_ref()
            .map(|layer| layer.wl_surface() == surface)
            .unwrap_or(false)
        {
            self.shift = false;
            self.ctrl = false;
            self.alt = false;
            self.pressed = None;
        }
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.on_key(event, false);
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.on_key(event, true);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        self.shift = modifiers.shift;
        self.ctrl = modifiers.ctrl;
        self.alt = modifiers.alt;
    }
}

impl PointerHandler for Daemon {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            let on_our_surface = self
                .layer
                .as_ref()
                .map(|layer| layer.wl_surface() == &event.surface)
                .unwrap_or(false);
            if !on_our_surface {
                continue;
            }

            let (raw_x, raw_y) = event.position;
            let (mapped_x, mapped_y) = self.map_pointer(raw_x as f32, raw_y as f32);
            let x = mapped_x as f64;
            let y = mapped_y as f64;
            match &event.kind {
                PointerEventKind::Enter { serial } => {
                    self.pointer_serial = Some(*serial);
                    self.last_pointer = Some((x as f32, y as f32));
                    self.recompute_hover();
                    self.update_cursor();
                }
                PointerEventKind::Leave { .. } => {
                    self.on_leave();
                }
                PointerEventKind::Press { button, .. } if *button == 0x110 => {
                    self.pressed = Some((x as f32, y as f32));
                    self.last_pointer = Some((x as f32, y as f32));
                    let frame = self.ui_frame();
                    let clear_hit = !self.ui.query.is_empty()
                        && search_clear_rect(&frame).contains(x as f32, y as f32);
                    let modal = self.ui.tag_edit.is_some() || self.ui.show_help;
                    if !modal && !clear_hit && frame.bar.search.contains(x as f32, y as f32) {
                        let caret = self.search_caret_from_x(&frame, x as f32);
                        self.ui.focus = Focus::Search;
                        self.ui.caret = caret;
                        self.ui.selection_anchor = Some(caret);
                        self.ui.selection = None;
                        self.search_drag = Some(caret);
                        self.ui.hover = Hover::Search;
                        self.schedule_redraw();
                    } else {
                        self.recompute_hover();
                    }
                    self.update_cursor();
                }
                PointerEventKind::Release { button, .. } if *button == 0x110 => {
                    if let Some(anchor) = self.search_drag.take() {
                        self.pressed = None;
                        self.search_drag_update(x as f32, anchor);
                    } else if let Some((press_x, press_y)) = self.pressed.take() {
                        if (x as f32 - press_x).abs() <= 8.0 && (y as f32 - press_y).abs() <= 8.0 {
                            self.on_click(x as f32, y as f32);
                        }
                    }
                }
                PointerEventKind::Motion { .. } => {
                    if let Some(anchor) = self.search_drag {
                        self.last_pointer = Some((x as f32, y as f32));
                        self.search_drag_update(x as f32, anchor);
                    } else {
                        self.on_motion(x as f32, y as f32);
                    }
                    self.update_cursor();
                }
                PointerEventKind::Axis {
                    horizontal,
                    vertical,
                    source,
                    ..
                } => {
                    self.on_axis(*horizontal, *vertical, *source, x as f32, y as f32);
                }
                _ => {}
            }
        }
    }
}

impl ShmHandler for Daemon {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl wayland_client::Dispatch<WpFractionalScaleManagerV1, ()> for Daemon {
    fn event(
        _: &mut Self,
        _: &WpFractionalScaleManagerV1,
        _: <WpFractionalScaleManagerV1 as wayland_client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl wayland_client::Dispatch<WpViewporter, ()> for Daemon {
    fn event(
        _: &mut Self,
        _: &WpViewporter,
        _: <WpViewporter as wayland_client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl wayland_client::Dispatch<WpViewport, ()> for Daemon {
    fn event(
        _: &mut Self,
        _: &WpViewport,
        _: <WpViewport as wayland_client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl wayland_client::Dispatch<WpFractionalScaleV1, ()> for Daemon {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: <WpFractionalScaleV1 as wayland_client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let FractionalScaleEvent::PreferredScale { scale } = event {
            state.on_fractional_scale(scale);
        }
    }
}

delegate_registry!(Daemon);

impl ProvidesRegistryState for Daemon {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

smithay_client_toolkit::delegate_dispatch2!(Daemon);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_scroll_animation_eases() {
        let start = Instant::now();
        let anim = GridScrollAnimation {
            from: 0.0,
            to: 2.0,
            start,
        };
        assert!((anim.value(start) - 0.0).abs() < 0.001);
        let mid = start + Duration::from_millis(80);
        let value = anim.value(mid);
        assert!(value > 1.0 && value < 2.0);
        let end = start + Duration::from_millis(200);
        assert!((anim.value(end) - 2.0).abs() < 0.001);
        assert!(!anim.running(end));
    }

    #[test]
    fn word_boundaries() {
        let chars: Vec<char> = "one two".chars().collect();
        assert_eq!(prev_word(&chars, 7), 4);
        assert_eq!(prev_word(&chars, 4), 0);
        assert_eq!(next_word(&chars, 0), 4);
        assert_eq!(next_word(&chars, 4), 7);
        assert_eq!(prev_word(&chars, 0), 0);
        assert_eq!(next_word(&chars, 7), 7);
    }
}
