use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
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

use crate::config;
use crate::ipc::{Cmd, Msg};
use crate::render::Renderer;
use crate::ui::UiState;
use crate::wallpapers;

pub struct Daemon {
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    shm: Shm,
    pool: SlotPool,
    layer: LayerSurface,
    tx: calloop::channel::Sender<Msg>,

    width: u32,
    height: u32,
    fallback: (u32, u32),
    visible: bool,

    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,

    ui: UiState,
    renderer: Renderer,
    thumbs: HashMap<PathBuf, Pixmap>,

    wheel_accum: f64,
    last_wheel: Instant,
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
        let pool = SlotPool::new(1920 * 1080 * 4, &shm).expect("failed to create shm pool");

        let surface = compositor.create_surface(qh);
        let layer = layer_shell.create_layer_surface(
            qh,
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

        let mut ui = UiState::new();
        ui.reload();

        let mut daemon = Self {
            registry_state: RegistryState::new(globals),
            seat_state: SeatState::new(globals, qh),
            output_state: OutputState::new(globals, qh),
            shm,
            pool,
            layer,
            tx,
            width: 0,
            height: 0,
            fallback: (1920, 1080),
            visible: false,
            keyboard: None,
            pointer: None,
            ui,
            renderer: Renderer::new(),
            thumbs: HashMap::new(),
            wheel_accum: 0.0,
            last_wheel: Instant::now(),
        };

        daemon.load_thumbs();
        daemon.spawn_thumbs();
        daemon
    }

    pub fn handle_msg(&mut self, msg: Msg) {
        match msg {
            Msg::ThumbsReady => {
                if self.visible {
                    self.load_thumbs();
                    self.draw();
                }
            }
            Msg::Command { cmd, reply } => {
                let answer = match cmd {
                    Cmd::Ping => "pong".to_string(),
                    Cmd::Status => format!(
                        "size={}x{} visible={} items={} selected={} current={} theme={}",
                        self.width,
                        self.height,
                        self.visible,
                        self.ui.all.len(),
                        self.ui.selected,
                        self.ui
                            .current
                            .as_ref()
                            .map(|path| path.display().to_string())
                            .unwrap_or_else(|| "-".into()),
                        self.ui.theme.mode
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
                        self.ui.reload();
                        self.load_thumbs();
                        self.spawn_thumbs();
                        if self.visible {
                            self.draw();
                        }
                        "ok".to_string()
                    }
                    Cmd::Apply(path) => self.apply(path),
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

    fn open(&mut self) {
        if self.visible {
            return;
        }

        self.ui.query.clear();
        self.ui.reload();
        self.ui.message = None;
        self.load_thumbs();
        self.spawn_thumbs();
        self.visible = true;
        self.wheel_accum = 0.0;
        self.draw();
    }

    fn close(&mut self) {
        if !self.visible {
            return;
        }

        self.visible = false;
        self.layer.wl_surface().attach(None, 0, 0);
        self.layer.commit();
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
                self.ui.message = Some(format!("Не удалось применить: {err}"));
                if self.visible {
                    self.draw();
                }
                format!("error: {err}")
            }
        }
    }

    fn load_thumbs(&mut self) {
        for item in &self.ui.all {
            if self.thumbs.contains_key(&item.path) {
                continue;
            }
            if item.thumb.is_file() {
                if let Some(pixmap) = wallpapers::load_thumb(item) {
                    self.thumbs.insert(item.path.clone(), pixmap);
                }
            }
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
        if !self.visible || self.width == 0 || self.height == 0 {
            return;
        }

        let width = self.width;
        let height = self.height;
        let stride = (width * 4) as i32;
        let pixmap = self.renderer.render(width, height, &self.ui, &self.thumbs);

        let (buffer, canvas) = match self
            .pool
            .create_buffer(width as i32, height as i32, stride, wl_shm::Format::Argb8888)
        {
            Ok(pair) => pair,
            Err(err) => {
                eprintln!("wallpaper-picker: could not create buffer: {err}");
                return;
            }
        };

        for (dst, src) in canvas.chunks_exact_mut(4).zip(pixmap.data().chunks_exact(4)) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
        }

        let surface = self.layer.wl_surface();
        surface.damage_buffer(0, 0, width as i32, height as i32);
        if buffer.attach_to(surface).is_err() {
            return;
        }
        self.layer.commit();
    }

    fn after_selection_change(&mut self) {
        let layout = self.ui.layout(self.width, self.height);
        self.ui.ensure_visible(&layout);
        self.draw();
    }

    fn on_key(&mut self, event: KeyEvent) {
        if !self.visible {
            return;
        }

        let layout = self.ui.layout(self.width, self.height);
        let cols = layout.cols;

        if event.keysym == Keysym::Escape {
            if !self.ui.query.is_empty() {
                self.ui.set_query(String::new());
                self.draw();
            } else {
                self.close();
            }
            return;
        }

        if event.keysym == Keysym::Return || event.keysym == Keysym::KP_Enter {
            if let Some(path) = self.ui.selected_path() {
                self.apply(path);
            }
            return;
        }

        if event.keysym == Keysym::BackSpace {
            let mut query = self.ui.query.clone();
            query.pop();
            self.ui.set_query(query);
            self.after_selection_change();
            return;
        }

        if event.keysym == Keysym::Left {
            self.ui.move_selection(-1, 0, cols);
            self.after_selection_change();
            return;
        }
        if event.keysym == Keysym::Right {
            self.ui.move_selection(1, 0, cols);
            self.after_selection_change();
            return;
        }
        if event.keysym == Keysym::Up {
            self.ui.move_selection(0, -1, cols);
            self.after_selection_change();
            return;
        }
        if event.keysym == Keysym::Down {
            self.ui.move_selection(0, 1, cols);
            self.after_selection_change();
            return;
        }
        if event.keysym == Keysym::Home {
            self.ui.selected = 0;
            self.after_selection_change();
            return;
        }
        if event.keysym == Keysym::End {
            self.ui.selected = self.ui.filtered.len().saturating_sub(1);
            self.after_selection_change();
            return;
        }

        if let Some(text) = &event.utf8 {
            let mut changed = false;
            let mut query = self.ui.query.clone();
            for ch in text.chars() {
                if ch.is_control() {
                    continue;
                }
                if ch == '/' && query.is_empty() {
                    continue;
                }
                query.push(ch);
                changed = true;
            }
            if changed {
                self.ui.set_query(query);
                self.after_selection_change();
            }
        }
    }

    fn on_click(&mut self, x: f32, y: f32) {
        if !self.visible {
            return;
        }

        let layout = self.ui.layout(self.width, self.height);
        if layout.theme_button.contains(x, y) {
            self.toggle_theme();
            return;
        }
        if layout.search.contains(x, y) {
            return;
        }
        if !layout.panel.contains(x, y) {
            self.close();
            return;
        }

        let count = self.ui.filtered.len();
        if let Some(index) = layout.hit(x, y, self.ui.selected, count) {
            if index == self.ui.selected {
                if let Some(path) = self.ui.selected_path() {
                    self.apply(path);
                }
            } else {
                self.ui.selected = index;
                self.after_selection_change();
            }
        }
    }

    fn toggle_theme(&mut self) {
        let target = if self.ui.theme.mode == "light" {
            "dark"
        } else {
            "light"
        };

        match config::set_theme_mode(target) {
            Ok(()) => {
                self.ui.reload();
                self.load_thumbs();
                self.ui.message = None;
            }
            Err(err) => {
                self.ui.message = Some(format!("Не удалось переключить тему: {err}"));
            }
        }

        self.draw();
    }

    fn on_axis(&mut self, value120: i32, absolute: f64) {        if !self.visible {
            return;
        }

        let (step, threshold) = if value120 != 0 {
            (value120 as f64, 120.0)
        } else {
            (absolute, 60.0)
        };
        if step == 0.0 {
            return;
        }

        self.wheel_accum += step;
        if self.wheel_accum.abs() < threshold {
            return;
        }
        if self.last_wheel.elapsed() < Duration::from_millis(140) {
            return;
        }

        let direction = if self.wheel_accum > 0.0 { -1 } else { 1 };
        let layout = self.ui.layout(self.width, self.height);
        self.ui.move_selection(0, direction, layout.cols);
        self.wheel_accum = 0.0;
        self.last_wheel = Instant::now();
        self.after_selection_change();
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
        if self.visible {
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
        if surface == self.layer.wl_surface() {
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
        _: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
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
            if &event.surface != self.layer.wl_surface() {
                continue;
            }

            match &event.kind {
                PointerEventKind::Press { button, .. } if *button == 0x110 => {
                    let (x, y) = event.position;
                    self.on_click(x as f32, y as f32);
                }
                PointerEventKind::Axis {
                    vertical, ..
                } => {
                    self.on_axis(vertical.value120, vertical.absolute);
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
