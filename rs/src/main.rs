mod config;
mod ipc;
mod library;
mod render;
mod text;
mod theme;
mod ui;
mod wallpapers;
mod wayland;

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use render::{Renderer, Scene};
use theme::{CATEGORIES, PaletteSnapshot};
use ui::{UiState, ViewMode};

const USAGE: &str = "\
wallpaper-picker — нативный пикер обоев для Hyprland и Noctalia

usage:
  wallpaper-picker [toggle|open|close|reload|ping|status|quit]
  wallpaper-picker apply <path>
  wallpaper-picker theme-toggle
  wallpaper-picker trim
  wallpaper-picker daemon                 запустить демон на переднем плане
  wallpaper-picker render --out FILE      отрисовать кадр в PNG без Wayland
                          [--width N] [--height N] [--scale N] [--grid]
                          [--filter ID] [--query TEXT] [--select N]
                          [--bench N]
";

const RENDER_USAGE: &str = "\
usage: wallpaper-picker render --out FILE
       [--width N] [--height N] [--scale N] [--grid] [--filter ID]
       [--query TEXT] [--select N] [--bench N]
";

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let message = format!("panic: {info}");
        config::log_error(&message);
        eprintln!("wallpaper-picker: {message}");
    }));
}

fn main() {
    #[cfg(target_env = "gnu")]
    unsafe {
        // Keep glibc from creating many per-thread arenas that are never
        // returned to the OS after short-lived worker threads exit.
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
    install_panic_hook();
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let first = args
        .first()
        .and_then(|value| value.to_str())
        .unwrap_or("toggle");

    match first {
        "help" | "-h" | "--help" => print!("{USAGE}"),
        "--version" | "-V" => println!("wallpaper-picker {}", env!("CARGO_PKG_VERSION")),
        "daemon" => {
            if let Err(err) = run_daemon() {
                config::log_error(&format!("daemon error: {err}"));
                eprintln!("wallpaper-picker: {err}");
                std::process::exit(1);
            }
        }
        "render" => {
            if let Err(err) = render_cli(&args[1..]) {
                eprintln!("wallpaper-picker: {err}");
                std::process::exit(1);
            }
        }
        _ => match client_line(&args) {
            Ok(line) => run_client(&line),
            Err(err) => {
                eprintln!("wallpaper-picker: {err}");
                std::process::exit(1);
            }
        },
    }
}

fn client_line(args: &[OsString]) -> Result<String, String> {
    let Some(first) = args.first() else {
        return Ok("toggle".to_string());
    };
    let first = first.to_str().ok_or("invalid UTF-8 argument")?;
    match first {
        "open" | "close" | "toggle" | "ping" | "status" | "reload" | "trim" | "theme-toggle"
        | "quit" => Ok(first.to_string()),
        "apply" => {
            if args.len() != 2 {
                return Err("usage: wallpaper-picker apply <path>".to_string());
            }
            let path = args[1].to_str().ok_or("apply: invalid UTF-8 path")?;
            if path.is_empty() || path.contains('\n') || path.contains('\0') {
                return Err("apply: invalid path".to_string());
            }
            Ok(format!("apply {path}"))
        }
        other => Err(format!("unknown command: {other}")),
    }
}

fn run_client(line: &str) {
    if let Ok(reply) = ipc::send(line) {
        report_reply(&reply);
        return;
    }

    let Ok(exe) = std::env::current_exe() else {
        eprintln!("wallpaper-picker: cannot find own executable");
        std::process::exit(1);
    };
    let log_path = config::log_path();
    if let Some(parent) = log_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .ok();

    let mut command = Command::new(exe);
    command
        .arg("daemon")
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    if let Some(file) = log {
        if let Ok(stderr) = file.try_clone() {
            command.stderr(Stdio::from(stderr));
        }
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            eprintln!("wallpaper-picker: cannot start daemon: {err}");
            std::process::exit(1);
        }
    };

    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            eprintln!("wallpaper-picker: daemon exited early ({status})");
            std::process::exit(1);
        }
        if let Ok(reply) = ipc::send(line) {
            report_reply(&reply);
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
    eprintln!(
        "wallpaper-picker: daemon did not start (see {})",
        log_path.display()
    );
    std::process::exit(1);
}

fn report_reply(reply: &str) {
    if reply.is_empty() {
        eprintln!("wallpaper-picker: empty reply from daemon");
        std::process::exit(1);
    }
    if reply.starts_with("error") {
        eprintln!("wallpaper-picker: {reply}");
        std::process::exit(1);
    }
    if reply != "ok" && reply != "pong" {
        println!("{reply}");
    }
}

fn run_daemon() -> Result<(), Box<dyn std::error::Error>> {
    let connection = wayland_client::Connection::connect_to_env()?;
    let (globals, event_queue) = wayland_client::globals::registry_queue_init(&connection)?;
    let qh = event_queue.handle();

    let (tx, rx) = calloop::channel::channel();
    let mut event_loop: calloop::EventLoop<wayland::Daemon> = calloop::EventLoop::try_new()?;
    let handle = event_loop.handle();
    let mut daemon = wayland::Daemon::new(&globals, &qh, tx.clone(), handle.clone())?;
    let server = ipc::serve(tx)?;
    config::log_line("daemon started");

    let source = calloop_wayland_source::WaylandSource::new(connection, event_queue);
    handle.insert_source(source, |_, queue, daemon| {
        match queue.dispatch_pending(daemon) {
            Ok(count) => Ok(count),
            Err(err) => {
                config::log_error(&format!("wayland dispatch failed: {err}"));
                eprintln!("wallpaper-picker: wayland dispatch failed: {err}");
                daemon.request_quit();
                Ok(0)
            }
        }
    })?;
    handle.insert_source(rx, |event, _, daemon| {
        if let calloop::channel::Event::Msg(msg) = event {
            daemon.handle_msg(msg);
        }
    })?;

    loop {
        event_loop.dispatch(None, &mut daemon)?;
        if daemon.quit_requested() {
            break;
        }
    }
    daemon.shutdown();
    drop(server);
    std::thread::sleep(Duration::from_millis(20));
    Ok(())
}

fn take_value(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    *index += 1;
    let Some(value) = args.get(*index) else {
        return Err(format!("{flag}: missing value"));
    };
    if value.starts_with("--") {
        return Err(format!("{flag}: missing value"));
    }
    Ok(value.clone())
}

fn render_cli(raw_args: &[OsString]) -> Result<(), Box<dyn std::error::Error>> {
    let mut args = Vec::new();
    for arg in raw_args {
        args.push(
            arg.to_str()
                .ok_or("render: invalid UTF-8 argument")?
                .to_string(),
        );
    }
    let mut out: Option<PathBuf> = None;
    let mut width: u32 = 1920;
    let mut height: u32 = 1080;
    let mut scale: f32 = 1.0;
    let mut grid = false;
    let mut query: Option<String> = None;
    let mut filter: Option<String> = None;
    let mut select: Option<usize> = None;
    let mut bench: Option<usize> = None;
    let mut index = 0;

    while index < args.len() {
        match args[index].as_str() {
            "--help" | "-h" => {
                print!("{RENDER_USAGE}");
                return Ok(());
            }
            "--out" => {
                out = Some(PathBuf::from(take_value(&args, &mut index, "--out")?));
            }
            "--width" => {
                let value: u32 = take_value(&args, &mut index, "--width")?
                    .parse()
                    .map_err(|_| "--width: expected integer")?;
                if !(1..=8192).contains(&value) {
                    return Err("--width: out of range 1..=8192".into());
                }
                width = value;
            }
            "--height" => {
                let value: u32 = take_value(&args, &mut index, "--height")?
                    .parse()
                    .map_err(|_| "--height: expected integer")?;
                if !(1..=8192).contains(&value) {
                    return Err("--height: out of range 1..=8192".into());
                }
                height = value;
            }
            "--scale" => {
                let value: f32 = take_value(&args, &mut index, "--scale")?
                    .parse()
                    .map_err(|_| "--scale: expected number")?;
                if !(0.5..=4.0).contains(&value) {
                    return Err("--scale: out of range 0.5..=4".into());
                }
                scale = value;
            }
            "--grid" => grid = true,
            "--query" => {
                query = Some(take_value(&args, &mut index, "--query")?);
            }
            "--filter" => {
                filter = Some(take_value(&args, &mut index, "--filter")?);
            }
            "--select" => {
                let value: usize = take_value(&args, &mut index, "--select")?
                    .parse()
                    .map_err(|_| "--select: expected integer")?;
                select = Some(value);
            }
            "--bench" => {
                let value: usize = take_value(&args, &mut index, "--bench")?
                    .parse()
                    .map_err(|_| "--bench: expected integer")?;
                if value == 0 {
                    return Err("--bench: must be > 0".into());
                }
                bench = Some(value);
            }
            other => return Err(format!("unknown render argument: {other}").into()),
        }
        index += 1;
    }

    if bench.is_none() && out.is_none() {
        return Err("render: --out FILE is required".into());
    }

    let snapshot = PaletteSnapshot::load();
    let theme = snapshot.active();
    let dir = config::wallpaper_dir();
    let mut outcome = wallpapers::scan(&dir);
    for item in &outcome.items {
        if let Err(err) = wallpapers::ensure_thumb(item) {
            eprintln!("wallpaper-picker: thumb {}: {err}", item.name);
        }
    }
    let mut thumbs = HashMap::new();
    for item in &mut outcome.items {
        match wallpapers::load_thumb(item) {
            Ok((pixmap, category)) => {
                item.category = category;
                item.classified = true;
                thumbs.insert(item.path.clone(), pixmap);
            }
            Err(err) => eprintln!("wallpaper-picker: thumb {}: {err}", item.name),
        }
    }

    let mut ui = UiState::new();
    ui.apply_library(
        theme,
        dir.display().to_string(),
        outcome,
        config::current_wallpaper(),
        true,
    );
    if let Some(query) = query {
        ui.set_query(query);
    }
    if let Some(filter) = filter {
        let Some(position) = CATEGORIES.iter().position(|category| category.id == filter) else {
            return Err(format!("--filter: unknown category {filter}").into());
        };
        ui.set_filter(position);
    }
    if let Some(position) = select {
        if ui.filtered.is_empty() || position >= ui.filtered.len() {
            return Err("--select: index out of range".into());
        }
        ui.selected = position;
        ui.remember_selection();
    }
    if grid {
        ui.view = ViewMode::Grid;
    }

    let (ui_width, ui_height) = render::ui_canvas_size(width, height, scale);
    let layout = ui.frame(ui_width, ui_height);
    if ui.view == ViewMode::Grid {
        ui.ensure_grid_visible(&layout.grid);
    }

    let mut renderer = Renderer::new();
    let (physical_w, physical_h) = render::render_canvas_size(width, height, scale);
    let current_image = ui
        .selected_path()
        .and_then(|path| wallpapers::load_full(&path, physical_w, physical_h).ok());
    let background =
        Renderer::build_background(current_image.as_ref(), physical_w, physical_h, &ui.theme);
    let scene = Scene {
        thumbs: &thumbs,
        current_image: current_image.as_ref(),
        background: background.as_ref(),
        background_fade: None,
        card_x: None,
        animating: false,
        grid_scroll: None,
    };

    if let Some(bench) = bench {
        let mut shm_backing = vec![0u8; (physical_w as usize) * (physical_h as usize) * 4];
        let _ = renderer.render_scaled(width, height, scale, &ui, &scene);
        let mut durations = Vec::with_capacity(bench);
        for _ in 0..bench {
            let start = Instant::now();
            if let Some(pixmap) = renderer.render_scaled(width, height, scale, &ui, &scene) {
                if shm_backing.len() == pixmap.data().len() {
                    render::swizzle_argb(&mut shm_backing, pixmap.data());
                }
            }
            durations.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        durations.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let min = durations.first().copied().unwrap_or(0.0);
        let max = durations.last().copied().unwrap_or(0.0);
        let median = durations[durations.len() / 2];
        let p95 = durations[((durations.len() as f64 * 0.95) as usize).min(durations.len() - 1)];
        let avg: f64 = durations.iter().sum::<f64>() / durations.len() as f64;
        println!(
            "{} frames, min {:.2} median {:.2} p95 {:.2} max {:.2} avg {:.2} ms/frame (render + ARGB swizzle; {}x{} logical, {}x{} px, scale {:.2}x, {})",
            bench,
            min,
            median,
            p95,
            max,
            avg,
            width,
            height,
            physical_w,
            physical_h,
            scale,
            if grid { "grid" } else { "carousel" }
        );
        return Ok(());
    }

    let out = out.ok_or("render: --out FILE is required")?;
    let pixmap = renderer
        .render_scaled(width, height, scale, &ui, &scene)
        .ok_or("render failed")?;
    if let Some(parent) = Path::new(&out).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    pixmap.save_png(&out)?;
    println!("{}", out.display());
    Ok(())
}
