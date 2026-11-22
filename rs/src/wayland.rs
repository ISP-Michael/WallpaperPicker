use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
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
            cursor_shape::CursorShapeManager, PointerEvent, PointerEventKind, PointerHandler,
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

use crate::config;
use crate::ipc::{Cmd, Msg};
use crate::render::Renderer;
use crate::theme::Theme;
use crate::ui::{Focus, Hover, UiState, ViewMode};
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

    width: u32,
    height: u32,
    fallback: (u32, u32),
    visible: bool,
    configured: bool,

    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    cursor_shape: Option<CursorShapeManager>,
    cursor_device: Option<WpCursorShapeDeviceV1>,
    pointer_serial: Option<u32>,

    ui: UiState,
    renderer: Renderer,
    thumbs: HashMap<PathBuf, Pixmap>,
    images: HashMap<PathBuf, Pixmap>,
    image_loading: HashSet<PathBuf>,
    background: Option<(PathBuf, u32, u32, Pixmap)>,
    background_fade: Option<(Instant, Pixmap)>,
    background_building: Option<PathBuf>,
    background_pending: Option<PathBuf>,
    card_anim: HashMap<PathBuf, CardAnimation>,
    frame_pending: bool,
    needs_redraw: bool,
    instant: bool,
    trace: bool,
    theme_busy: bool,
    theme_cache: HashMap<String, Theme>,

    shift: bool,
    wheel_accum: f64,
    last_wheel: Instant,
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

fn palette_surface() -> Option<String> {
    let text = std::fs::read_to_string(config::palette_path()).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value
        .get("dark")?
        .get("mSurface")?
        .as_str()
        .map(str::to_string)
}

impl Daemon {
    pub fn new(
        globals: &GlobalList,
        qh: &QueueHandle<Self>,
        tx: calloop::channel::Sender<Msg>,
    ) -> Self {
        let compositor =
            CompositorState::bind(globals, qh).expect("wl_compositor is not available");
        let layer_shell = LayerShell::bind(globals, qh).expect("wlr layer shell is not available");
        let shm = Shm::bind(globals, qh).expect("wl_shm is not available");
        let shm_format = if shm.formats().contains(&wl_shm::Format::Abgr8888) {
            wl_shm::Format::Abgr8888
        } else {
            wl_shm::Format::Argb8888
        };
        let cursor_shape = CursorShapeManager::bind(globals, qh).ok();

        let mut ui = UiState::new();
        ui.reload();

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
            width: 0,
            height: 0,
            fallback: (1920, 1080),
            visible: false,
            configured: false,
            keyboard: None,
            pointer: None,
            cursor_shape,
            cursor_device: None,
            pointer_serial: None,
            ui,
            renderer: Renderer::new(),
            thumbs: HashMap::new(),
            images: HashMap::new(),
            image_loading: HashSet::new(),
            background: None,
            background_fade: None,
            background_building: None,
            background_pending: None,
            card_anim: HashMap::new(),
            frame_pending: false,
            needs_redraw: false,
            instant: false,
            trace: std::env::var_os("WP_TRACE").is_some(),
            theme_busy: false,
            theme_cache: HashMap::new(),
            shift: false,
            wheel_accum: 0.0,
            last_wheel: Instant::now(),
        };

        daemon.load_thumbs();
        daemon.spawn_thumbs();
        daemon.remember_theme();
        daemon
    }

    fn remember_theme(&mut self) {
        let theme = self.ui.theme.clone();
        self.theme_cache.insert(theme.mode.clone(), theme);
    }

    pub fn handle_msg(&mut self, msg: Msg) {
        match msg {
            Msg::ThumbsReady => {
                if self.visible {
                    self.load_thumbs();
                    self.invalidate_background();
                    self.schedule_redraw();
                }
            }
            Msg::ThemeReady { ok } => {
                self.theme_busy = false;
                if ok {
                    self.ui.reload();
                    self.remember_theme();
                    self.invalidate_background();
                    self.renderer.clear_cache();
                    self.ui.message = None;
                }
                self.schedule_redraw();
            }
            Msg::Background { path, pixmap } => {
                if !self.visible {
                    self.background_building = None;
                    return;
                }
                if self.background_building.as_ref() == Some(&path) {
                    self.background_building = None;
                }
                if self.ui.selected_path().as_deref() == Some(path.as_path()) {
                    let old = self.background.take();
                    if !self.animating() && !self.instant {
                        if let Some((_, _, _, old_pixmap)) = old {
                            self.background_fade = Some((Instant::now(), old_pixmap));
                        }
                    }
                    self.background = Some((path.clone(), self.width, self.height, pixmap));
                    self.schedule_redraw();
                }
                if let Some(next) = self.background_pending.take() {
                    if self.ui.selected_path().as_deref() == Some(next.as_path()) {
                        self.start_background_build(next);
                    }
                }
            }
            Msg::FullImage { path, image } => {
                self.image_loading.remove(&path);
                if !self.visible {
                    return;
                }
                if let Some(image) = image {
                    self.images.insert(path.clone(), image);
                    if self.images.len() > 3 {
                        let selected = self.ui.selected_path();
                        self.images.retain(|candidate, _| {
                            candidate == &path || Some(candidate) == selected.as_ref()
                        });
                    }
                    if self.ui.selected_path().as_deref() == Some(path.as_path()) {
                        self.schedule_redraw();
                    }
                }
            }
            Msg::Command { cmd, reply } => {
                let answer = match cmd {
                    Cmd::Ping => "pong".to_string(),
                    Cmd::Status => format!(
                        "size={}x{} visible={} view={} items={} filtered={} selected={} current={} theme={} busy={} images={} format={:?} cursor={}",
                        self.width,
                        self.height,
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
                        self.theme_busy,
                        self.images.len(),
                        self.shm_format,
                        self.cursor_shape.is_some()
                    ),
                    Cmd::Open => {
                        self.open();
                        "ok".to_string()
                    }
                    Cmd::Close => {
                        self.close();
                        "ok".to_string()
                    }
                    Cmd::Toggle => {
                        if self.visible {
                            self.close();
                        } else {
                            self.open();
                        }
                        "ok".to_string()
                    }
                    Cmd::Reload => {
                        self.reload_items();
                        "ok".to_string()
                    }
                    Cmd::Apply(path) => self.apply(path),
                    Cmd::ThemeToggle => {
                        self.toggle_theme();
                        "ok".to_string()
                    }
                    Cmd::Trim => {
                        unsafe {
                            libc::malloc_trim(0);
                        }
                        "ok".to_string()
                    }
                    Cmd::Quit => {
                        let _ = reply.send("ok".into());
                        std::thread::sleep(Duration::from_millis(50));
                        std::process::exit(0);
                    }
                };
                let _ = reply.send(answer);
            }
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
            self.pool = Some(SlotPool::new(1920 * 1080 * 4, &self.shm).expect("shm pool"));
        }
        self.ui.reset_for_open();
        self.remember_theme();
        self.load_thumbs();
        self.spawn_thumbs();
        self.visible = true;
        self.configured = false;
        self.wheel_accum = 0.0;
        self.background = None;
        self.frame_pending = false;
        self.needs_redraw = false;
        self.card_anim.clear();
        self.background_fade = None;
        self.background_building = None;
        self.background_pending = None;
    }

    fn close(&mut self) {
        if !self.visible {
            return;
        }

        self.visible = false;
        self.configured = false;
        self.frame_pending = false;
        self.needs_redraw = false;
        self.card_anim.clear();
        self.background_fade = None;
        self.background = None;
        self.background_building = None;
        self.background_pending = None;
        self.layer.take();
        self.pool = None;
        self.images.clear();
        self.thumbs.clear();
        self.renderer.clear_cache();
        unsafe {
            libc::malloc_trim(0);
        }
    }

    fn apply(&mut self, path: PathBuf) -> String {
        match config::set_wallpaper(&path) {
            Ok(()) => {
                self.ui.current = Some(path);
                self.ui.message = None;
                self.close();
                "ok".to_string()
            }
            Err(err) => {
                self.ui.message = Some(format!("Could not apply wallpaper: {err}"));
                if self.visible {
                    self.schedule_redraw();
                }
                format!("error: {err}")
            }
        }
    }

    fn load_thumbs(&mut self) {
        let mut classified = false;

        for index in 0..self.ui.all.len() {
            let path = self.ui.all[index].path.clone();
            if self.thumbs.contains_key(&path) {
                continue;
            }
            if !self.ui.all[index].thumb.is_file() {
                continue;
            }

            let was_classified = self.ui.all[index].classified;
            if let Some(pixmap) = wallpapers::load_thumb(&mut self.ui.all[index]) {
                if !was_classified && self.ui.all[index].classified {
                    classified = true;
                }
                self.thumbs.insert(path, pixmap);
            }
        }

        if classified {
            let keep = self.ui.selected_path();
            self.ui.rebuild(keep);
        }
    }

    fn spawn_thumbs(&self) {
        let pending: Vec<_> = self
            .ui
            .all
            .iter()
            .filter(|item| !item.thumb.is_file())
            .cloned()
            .collect();
        if pending.is_empty() {
            return;
        }

        let tx = self.tx.clone();
        std::thread::spawn(move || {
            for item in pending {
                wallpapers::ensure_thumb(&item);
            }
            let _ = tx.send(Msg::ThumbsReady);
        });
    }

    fn draw(&mut self) {
        if !self.visible || !self.configured || self.width == 0 || self.height == 0 {
            return;
        }
        let draw_started = Instant::now();

        self.ensure_background();
        self.request_full_image();
        if self.ui.view == ViewMode::Carousel {
            let current_image = self.ui.selected_path().and_then(|path| self.images.get(&path));
            self.renderer.prewarm_cards(
                self.width,
                self.height,
                &self.ui,
                &self.thumbs,
                current_image,
            );
        }
        if !self.instant {
            self.start_card_animation();
        }

        let width = self.width;
        let height = self.height;
        let stride = (width * 4) as i32;
        let background = self.background.as_ref().map(|(_, _, _, pixmap)| pixmap);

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
                (pixmap, eased)
            })
        };

        let card_x = self.card_positions();
        let current_image = self.ui.selected_path().and_then(|path| self.images.get(&path));
        let scene = crate::render::Scene {
            thumbs: &self.thumbs,
            current_image,
            background,
            background_fade: fade,
            card_x: Some(&card_x),
        };
        let pixmap = self.renderer.render(width, height, &self.ui, &scene);

        if fade_elapsed >= Duration::from_millis(200) {
            self.background_fade = None;
        }
        self.instant = false;

        if self.animating() {
            self.request_frame();
        }

        let Some(layer) = self.layer.as_ref() else {
            return;
        };
        let Some(pool) = self.pool.as_mut() else {
            return;
        };

        let (buffer, canvas) = match pool
            .create_buffer(width as i32, height as i32, stride, self.shm_format)
        {
            Ok(pair) => pair,
            Err(err) => {
                eprintln!("wallpaper-picker: could not create buffer: {err}");
                return;
            }
        };

        if self.shm_format == wl_shm::Format::Abgr8888 {
            canvas.copy_from_slice(pixmap.data());
        } else {
            for (dst, src) in canvas.chunks_exact_mut(4).zip(pixmap.data().chunks_exact(4)) {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
                dst[3] = src[3];
            }
        }

        let surface = layer.wl_surface();
        surface.damage_buffer(0, 0, width as i32, height as i32);
        if buffer.attach_to(surface).is_err() {
            return;
        }
        layer.commit();
        if self.trace {
            eprintln!(
                "draw {:.1} ms",
                draw_started.elapsed().as_secs_f64() * 1000.0
            );
        }
    }

    fn draw_static(&mut self) {
        self.card_anim.clear();
        self.background_fade = None;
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

        let frame = self.ui.frame(self.width, self.height);
        let now = Instant::now();
        let mut visible = Vec::new();

        for (index, delta) in self.ui.visible_carousel() {
            let Some(&item_index) = self.ui.filtered.get(index) else {
                continue;
            };
            let path = self.ui.all[item_index].path.clone();
            let target = frame.carousel.card_x(delta);
            visible.push(path.clone());

            if delta == 0 {
                self.card_anim.insert(
                    path,
                    CardAnimation {
                        from: target,
                        to: target,
                        start: now,
                    },
                );
            } else {
                match self.card_anim.get_mut(&path) {
                    Some(animation) if (animation.to - target).abs() > 0.1 => {
                        let current = animation.value(now);
                        animation.from = current;
                        animation.to = target;
                        animation.start = now;
                    }
                    Some(_) => {}
                    None => {
                        self.card_anim.insert(
                            path,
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

        self.card_anim.retain(|path, _| visible.contains(path));
    }

    fn card_positions(&self) -> HashMap<PathBuf, f32> {
        let frame = self.ui.frame(self.width, self.height);
        let now = Instant::now();

        self.ui
            .visible_carousel()
            .into_iter()
            .filter_map(|(index, delta)| {
                let item_index = *self.ui.filtered.get(index)?;
                let path = &self.ui.all[item_index].path;
                let target = frame.carousel.card_x(delta);
                let x = if delta == 0 {
                    target
                } else {
                    self.card_anim
                        .get(path)
                        .map(|animation| animation.value(now))
                        .unwrap_or(target)
                };
                Some((path.clone(), x))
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
            || self
                .card_anim
                .values()
                .any(|animation| animation.running(now))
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

    fn ensure_background(&mut self) {
        let Some(path) = self.ui.selected_path() else {
            self.background = None;
            return;
        };

        if let Some((current, width, height, _)) = &self.background {
            if current == &path && *width == self.width && *height == self.height {
                return;
            }
        }

        if self.background_building.as_ref() == Some(&path) {
            return;
        }

        if self.background_building.is_none() {
            self.start_background_build(path);
        } else {
            self.background_pending = Some(path);
        }
    }

    fn start_background_build(&mut self, path: PathBuf) {
        self.background_building = Some(path.clone());
        let source = self.thumbs.get(&path).cloned();
        let theme = self.ui.theme.clone();
        let width = self.width;
        let height = self.height;
        let tx = self.tx.clone();

        std::thread::spawn(move || {
            let pixmap = Renderer::build_background(source.as_ref(), width, height, &theme);
            let _ = tx.send(Msg::Background { path, pixmap });
        });
    }

    fn request_full_image(&mut self) {
        let Some(path) = self.ui.selected_path() else {
            return;
        };
        if self.images.contains_key(&path)
            || self.image_loading.contains(&path)
            || self.image_loading.len() >= 3
            || !self.image_loading.insert(path.clone())
        {
            return;
        }

        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let image = wallpapers::load_full(&path);
            let _ = tx.send(Msg::FullImage { path, image });
        });
    }

    fn invalidate_background(&mut self) {
        self.background = None;
        self.background_fade = None;
        self.background_building = None;
        self.background_pending = None;
    }

    fn reload_items(&mut self) {
        self.ui.reload();
        self.remember_theme();
        self.invalidate_background();
        self.load_thumbs();
        self.spawn_thumbs();
        self.schedule_redraw();
    }

    fn apply_random(&mut self) {
        let len = self.ui.filtered.len();
        if len == 0 {
            return;
        }

        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.subsec_nanos() as usize)
            .unwrap_or(0);
        let mut index = nanos % len;
        if len > 1 && index == self.ui.selected {
            index = (index + 1) % len;
        }

        self.ui.selected = index;
        if let Some(path) = self.ui.selected_path() {
            self.apply(path);
        }
    }

    fn on_key(&mut self, event: KeyEvent) {
        if !self.visible {
            return;
        }

        if self.ui.focus == Focus::Search {
            self.on_key_search(event);
        } else {
            self.on_key_list(event);
        }
    }

    fn on_key_search(&mut self, event: KeyEvent) {
        if event.keysym == Keysym::Escape {
            if !self.ui.query.is_empty() {
                self.ui.set_query_at(String::new(), 0);
            } else {
                self.ui.focus = Focus::List;
            }
            self.draw_static();
            return;
        }

        if event.keysym == Keysym::Return || event.keysym == Keysym::KP_Enter {
            if let Some(path) = self.ui.selected_path() {
                self.apply(path);
            }
            return;
        }

        if event.keysym == Keysym::Down {
            self.ui.focus = Focus::List;
            self.ui.hover = Hover::None;
            self.schedule_redraw();
            return;
        }

        let len = self.ui.query.chars().count();
        let mut caret = self.ui.caret.min(len);
        let mut query: Vec<char> = self.ui.query.chars().collect();

        if event.keysym == Keysym::Left {
            caret = caret.saturating_sub(1);
            self.ui.caret = caret;
            self.schedule_redraw();
            return;
        }
        if event.keysym == Keysym::Right {
            caret = (caret + 1).min(len);
            self.ui.caret = caret;
            self.schedule_redraw();
            return;
        }
        if event.keysym == Keysym::Home {
            self.ui.caret = 0;
            self.schedule_redraw();
            return;
        }
        if event.keysym == Keysym::End {
            self.ui.caret = len;
            self.schedule_redraw();
            return;
        }
        if event.keysym == Keysym::BackSpace {
            if caret > 0 {
                query.remove(caret - 1);
                caret -= 1;
                self.ui.set_query_at(query.into_iter().collect(), caret);
                self.ui.focus = Focus::Search;
                self.draw_static();
            }
            return;
        }
        if event.keysym == Keysym::Delete {
            if caret < len {
                query.remove(caret);
                self.ui.set_query_at(query.into_iter().collect(), caret);
                self.ui.focus = Focus::Search;
                self.draw_static();
            }
            return;
        }

        if let Some(text) = &event.utf8 {
            let mut changed = false;
            for ch in text.chars() {
                if ch.is_control() {
                    continue;
                }
                query.insert(caret, ch);
                caret += 1;
                changed = true;
            }
            if changed {
                self.ui.set_query_at(query.into_iter().collect(), caret);
                self.ui.focus = Focus::Search;
                self.draw_static();
            }
        }
    }

    fn on_key_list(&mut self, event: KeyEvent) {
        let frame = self.ui.frame(self.width, self.height);
        let cols = frame.grid.cols;

        if event.keysym == Keysym::Escape {
            self.close();
            return;
        }

        if event.keysym == Keysym::Return || event.keysym == Keysym::KP_Enter {
            if let Some(path) = self.ui.selected_path() {
                self.apply(path);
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
            if self.shift {
                self.ui.cycle_filter(direction);
                self.schedule_redraw();
            } else if self.ui.view == ViewMode::Carousel {
                self.ui.step(direction);
                self.schedule_redraw();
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

        let Some(text) = &event.utf8 else {
            return;
        };
        let lower = text.to_lowercase();

        if lower == "/" {
            self.ui.focus = Focus::Search;
            self.ui.caret = self.ui.query.chars().count();
            self.schedule_redraw();
            return;
        }

        if lower == "r" {
            self.apply_random();
            return;
        }

        if lower == "g" {
            self.ui.toggle_view();
            self.ui.hover = Hover::None;
            self.selection_changed();
            return;
        }

        if self.ui.view == ViewMode::Carousel {
            if lower == "h" || lower == "р" || lower == "k" || lower == "л" {
                self.ui.step(-1);
                self.schedule_redraw();
            } else if lower == "l" || lower == "д" || lower == "j" || lower == "о" {
                self.ui.step(1);
                self.schedule_redraw();
            }
        }
    }

    fn selection_changed(&mut self) {
        let frame = self.ui.frame(self.width, self.height);
        if self.ui.view == ViewMode::Grid {
            self.ui.ensure_grid_visible(&frame.grid);
        }
        self.schedule_redraw();
    }

    fn on_click(&mut self, x: f32, y: f32) {
        if !self.visible {
            return;
        }

        let frame = self.ui.frame(self.width, self.height);
        match self.ui.hit(&frame, x, y) {
            Hover::Label => {
                self.ui.set_filter(0);
                self.schedule_redraw();
            }
            Hover::GridButton => {
                self.ui.toggle_view();
                self.ui.hover = Hover::GridButton;
                self.selection_changed();
            }
            Hover::Refresh => self.reload_items(),
            Hover::Random => self.apply_random(),
            Hover::Theme => self.toggle_theme(),
            Hover::Dot(index) => {
                self.ui.set_filter(index);
                self.ui.hover = Hover::Dot(index);
                self.schedule_redraw();
            }
            Hover::Search => {
                self.ui.focus = Focus::Search;
                self.ui.caret = self.ui.query.chars().count();
                self.ui.hover = Hover::Search;
                self.schedule_redraw();
            }
            Hover::Close => self.close(),
            Hover::Card(index) => {
                if index == self.ui.selected {
                    if let Some(path) = self.ui.selected_path() {
                        self.apply(path);
                    }
                } else {
                    self.ui.selected = index;
                    self.ui.focus = Focus::List;
                    self.schedule_redraw();
                }
            }
            Hover::Tile(index) => {
                self.ui.selected = index;
                self.ui.focus = Focus::List;
                let frame = self.ui.frame(self.width, self.height);
                self.ui.ensure_grid_visible(&frame.grid);
                if let Some(path) = self.ui.selected_path() {
                    self.apply(path);
                }
            }
            Hover::Retry => self.reload_items(),
            Hover::None => {
                if !frame.bar.rect.contains(x, y) {
                    self.close();
                }
            }
        }
    }

    fn on_motion(&mut self, x: f32, y: f32) {
        if !self.visible {
            return;
        }

        let frame = self.ui.frame(self.width, self.height);
        let hover = self.ui.hit(&frame, x, y);
        if hover != self.ui.hover {
            self.ui.hover = hover;
            self.schedule_redraw();
        }
    }

    fn on_leave(&mut self) {
        if self.ui.hover != Hover::None {
            self.ui.hover = Hover::None;
            self.schedule_redraw();
        }
    }

    fn update_cursor(&self) {
        let Some(serial) = self.pointer_serial else {
            return;
        };
        let Some(device) = &self.cursor_device else {
            return;
        };

        let shape = match self.ui.hover {
            Hover::Search => Shape::Text,
            Hover::Label
            | Hover::GridButton
            | Hover::Refresh
            | Hover::Random
            | Hover::Theme
            | Hover::Dot(_)
            | Hover::Close
            | Hover::Card(_)
            | Hover::Tile(_)
            | Hover::Retry => Shape::Pointer,
            Hover::None => Shape::Default,
        };

        device.set_shape(serial, shape);
    }

    fn toggle_theme(&mut self) {
        if self.theme_busy {
            return;
        }

        let target = if self.ui.theme.mode == "light" {
            "dark"
        } else {
            "light"
        };

        let palette = config::palette_path();
        let old_mtime = std::fs::metadata(&palette)
            .and_then(|meta| meta.modified())
            .ok();
        let old_surface = palette_surface();

        match config::set_theme_mode(target) {
            Ok(()) => {
                self.remember_theme();
                let immediate = self
                    .theme_cache
                    .get(target)
                    .cloned()
                    .unwrap_or_else(|| Theme::instant_mode(target, &self.ui.theme));

                // Noctalia rewrites the palette ~1-1.5 s later. Switch the
                // picker immediately, then replace the approximation with the
                // exact wallpaper palette when the file settles.
                self.theme_busy = true;
                self.ui.theme = immediate;
                self.ui.message = None;
                self.schedule_redraw();

                let tx = self.tx.clone();
                let target = target.to_string();
                std::thread::spawn(move || {
                    let mut ok = false;
                    let mut last_mtime = None;
                    for _ in 0..50 {
                        std::thread::sleep(Duration::from_millis(50));
                        let mode = config::noctalia(&["theme-mode-get"]).unwrap_or_default();
                        let mtime = std::fs::metadata(&palette)
                            .and_then(|meta| meta.modified())
                            .ok();
                        let surface = palette_surface();
                        let changed = match (&old_surface, &surface) {
                            (Some(old), Some(new)) => old != new,
                            (_, Some(_)) => true,
                            _ => false,
                        };
                        let stable = last_mtime.is_some() && last_mtime == mtime;
                        let touched = match (old_mtime, mtime) {
                            (Some(old), Some(new)) => new > old,
                            (None, Some(_)) => true,
                            _ => false,
                        };
                        last_mtime = mtime;
                        if mode.trim() == target && touched && changed && stable {
                            ok = true;
                            break;
                        }
                    }
                    let _ = tx.send(Msg::ThemeReady { ok });
                });
            }
            Err(err) => {
                self.ui.theme = Theme::load();
                self.remember_theme();
                self.ui.message = Some(format!("Could not switch theme: {err}"));
                self.schedule_redraw();
            }
        }
    }

    fn on_axis(&mut self, horizontal120: i32, horizontal_abs: f64, vertical120: i32, vertical_abs: f64) {
        if !self.visible {
            return;
        }

        let discrete = vertical120 != 0 || horizontal120 != 0;
        let (step, threshold, cooldown) = if vertical120 != 0 {
            (vertical120 as f64, 120.0, Duration::from_millis(90))
        } else if horizontal120 != 0 {
            (-horizontal120 as f64, 120.0, Duration::from_millis(90))
        } else if vertical_abs.abs() >= horizontal_abs.abs() {
            (vertical_abs, 40.0, Duration::from_millis(80))
        } else {
            (-horizontal_abs, 40.0, Duration::from_millis(80))
        };
        if !discrete && step == 0.0 {
            return;
        }

        self.wheel_accum += step;
        if self.wheel_accum.abs() < threshold {
            return;
        }
        if self.last_wheel.elapsed() < cooldown {
            return;
        }

        let direction = if self.wheel_accum > 0.0 { -1 } else { 1 };
        self.ui.hover = Hover::None;
        if self.ui.view == ViewMode::Carousel {
            self.ui.step(direction);
            self.schedule_redraw();
        } else {
            let frame = self.ui.frame(self.width, self.height);
            self.ui
                .scroll_grid(-direction, &frame.grid, self.ui.filtered.len());
            self.schedule_redraw();
        }

        self.wheel_accum = 0.0;
        self.last_wheel = Instant::now();
    }
}

impl CompositorHandler for Daemon {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_factor: i32,
    ) {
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
        _surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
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

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.remember_output(&output);
    }

    fn output_destroyed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_output::WlOutput,
    ) {
    }
}

impl LayerShellHandler for Daemon {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.visible = false;
        self.configured = false;
        self.frame_pending = false;
        self.card_anim.clear();
        self.background_fade = None;
        self.layer.take();
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        self.width = if configure.new_size.0 == 0 {
            self.fallback.0
        } else {
            configure.new_size.0
        };
        self.height = if configure.new_size.1 == 0 {
            self.fallback.1
        } else {
            configure.new_size.1
        };
        self.configured = true;
        if self.visible {
            if self.ui.view == ViewMode::Grid {
                let frame = self.ui.frame(self.width, self.height);
                self.ui.ensure_grid_visible(&frame.grid);
            }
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
        _surface: &wl_surface::WlSurface,
        _: u32,
    ) {
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.on_key(event);
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.on_key(event);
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

            match &event.kind {
                PointerEventKind::Enter { serial } => {
                    self.pointer_serial = Some(*serial);
                    self.update_cursor();
                }
                PointerEventKind::Leave { .. } => {
                    self.pointer_serial = None;
                    self.on_leave();
                }
                PointerEventKind::Press { button, .. } if *button == 0x110 => {
                    let (x, y) = event.position;
                    self.on_click(x as f32, y as f32);
                    self.update_cursor();
                }
                PointerEventKind::Motion { .. } => {
                    let (x, y) = event.position;
                    self.on_motion(x as f32, y as f32);
                    self.update_cursor();
                }
                PointerEventKind::Axis {
                    horizontal, vertical, ..
                } => {
                    self.on_axis(
                        horizontal.value120,
                        horizontal.absolute,
                        vertical.value120,
                        vertical.absolute,
                    );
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

delegate_registry!(Daemon);

impl ProvidesRegistryState for Daemon {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

smithay_client_toolkit::delegate_dispatch2!(Daemon);
