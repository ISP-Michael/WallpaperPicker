mod config;
mod ipc;
mod render;
mod text;
mod theme;
mod ui;
mod wallpapers;
mod wayland;

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use render::{Renderer, Scene};
use ui::{UiState, ViewMode};

const USAGE: &str = "\
wallpaper-picker — нативный пикер обоев для Hyprland и Noctalia

usage:
  wallpaper-picker [toggle|open|close|reload|ping|status|quit]
  wallpaper-picker apply <path>
  wallpaper-picker daemon                 запустить демон в форграунде
  wallpaper-picker render --out FILE      отрисовать кадр в PNG без Wayland
                          [--width N] [--height N]
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first().map(String::as_str).unwrap_or("toggle");

    match first {
        "help" | "-h" | "--help" => print!("{USAGE}"),
        "--version" | "-V" => println!("wallpaper-picker {}", env!("CARGO_PKG_VERSION")),
        "daemon" => {
            if let Err(err) = run_daemon() {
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
        _ => run_client(&args.join(" ")),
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

    let _ = Command::new(exe)
        .arg("daemon")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();

    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(50));
        if let Ok(reply) = ipc::send(line) {
            report_reply(&reply);
            return;
        }
    }

    eprintln!("wallpaper-picker: daemon did not start");
    std::process::exit(1);
}

fn report_reply(reply: &str) {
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
    ipc::serve(tx.clone())?;

    let mut daemon = wayland::Daemon::new(&globals, &qh, tx);
    let mut event_loop: calloop::EventLoop<wayland::Daemon> = calloop::EventLoop::try_new()?;
    let handle = event_loop.handle();

    let source = calloop_wayland_source::WaylandSource::new(connection, event_queue);
    handle.insert_source(source, |_, queue, daemon| {
        match queue.dispatch_pending(daemon) {
            Ok(count) => Ok(count),
            Err(err) => {
                eprintln!("wallpaper-picker: wayland dispatch failed: {err}");
                std::process::exit(1);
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
    }
}

fn render_cli(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let mut out: Option<PathBuf> = None;
    let mut width: u32 = 1920;
    let mut height: u32 = 1080;
    let mut grid = false;
    let mut query: Option<String> = None;
    let mut filter: Option<String> = None;
    let mut select: Option<usize> = None;
    let mut bench: usize = 0;
    let mut index = 0;

    while index < args.len() {
        match args[index].as_str() {
            "--out" => {
                index += 1;
                out = args.get(index).map(PathBuf::from);
            }
            "--width" => {
                index += 1;
                if let Some(value) = args.get(index) {
                    width = value.parse()?;
                }
            }
            "--height" => {
                index += 1;
                if let Some(value) = args.get(index) {
                    height = value.parse()?;
                }
            }
            "--grid" => grid = true,
            "--query" => {
                index += 1;
                query = args.get(index).cloned();
            }
            "--filter" => {
                index += 1;
                filter = args.get(index).cloned();
            }
            "--select" => {
                index += 1;
                select = args.get(index).and_then(|value| value.parse().ok());
            }
            "--bench" => {
                index += 1;
                bench = args.get(index).and_then(|value| value.parse().ok()).unwrap_or(0);
            }
            other => return Err(format!("unknown render argument: {other}").into()),
        }
        index += 1;
    }

    let Some(out) = out else {
        return Err("render: --out FILE is required".into());
    };

    let mut ui = UiState::new();
    ui.reload();

    for item in &ui.all {
        wallpapers::ensure_thumb(item);
    }

    let mut thumbs = HashMap::new();
    for index in 0..ui.all.len() {
        if let Some(pixmap) = wallpapers::load_thumb(&mut ui.all[index]) {
            thumbs.insert(ui.all[index].path.clone(), pixmap);
        }
    }
    ui.rebuild(ui.selected_path());

    if let Some(query) = query {
        ui.set_query(query);
    }
    if let Some(filter) = filter {
        if let Some(position) = crate::theme::CATEGORIES
            .iter()
            .position(|category| category.id == filter)
        {
            ui.set_filter(position);
        }
    }
    if let Some(position) = select {
        ui.selected = position.min(ui.filtered.len().saturating_sub(1));
    }
    if grid {
        ui.view = ViewMode::Grid;
    }

    let layout = ui.frame(width, height);
    ui.ensure_grid_visible(&layout.grid);

    let mut renderer = Renderer::new();
    let current_image = ui
        .selected_path()
        .and_then(|path| wallpapers::load_full(&path));
    let background = Renderer::build_background(current_image.as_ref(), width, height, &ui.theme);
    let scene = Scene {
        thumbs: &thumbs,
        current_image: current_image.as_ref(),
        background: Some(&background),
        background_fade: None,
        card_x: None,
    };

    if bench > 0 {
        let _ = renderer.render(width, height, &ui, &scene);
        let start = std::time::Instant::now();
        for _ in 0..bench {
            let _ = renderer.render(width, height, &ui, &scene);
        }
        let elapsed = start.elapsed();
        println!(
            "{} frames, {:.2} ms/frame",
            bench,
            elapsed.as_secs_f64() * 1000.0 / bench as f64
        );
        return Ok(());
    }

    let pixmap = renderer.render(width, height, &ui, &scene);
    pixmap.save_png(&out)?;
    println!("{}", out.display());
    Ok(())
}
