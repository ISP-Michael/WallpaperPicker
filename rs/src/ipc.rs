use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::Duration;

use crate::config;

#[derive(Debug, Clone)]
pub enum Cmd {
    Open,
    Close,
    Toggle,
    Ping,
    Status,
    Reload,
    Apply(PathBuf),
    ThemeToggle,
    Trim,
    Quit,
}

pub enum Msg {
    Command { cmd: Cmd, reply: Sender<String> },
    ThumbsReady,
    Background { path: PathBuf, pixmap: tiny_skia::Pixmap },
    FullImage { path: PathBuf, image: Option<tiny_skia::Pixmap> },
    ThemeReady { ok: bool },
}

pub fn parse(line: &str) -> Option<Cmd> {
    let line = line.trim();
    if line == "open" {
        return Some(Cmd::Open);
    }
    if line == "close" {
        return Some(Cmd::Close);
    }
    if line == "toggle" {
        return Some(Cmd::Toggle);
    }
    if line == "ping" {
        return Some(Cmd::Ping);
    }
    if line == "status" {
        return Some(Cmd::Status);
    }
    if line == "reload" {
        return Some(Cmd::Reload);
    }
    if line == "trim" {
        return Some(Cmd::Trim);
    }
    if line == "theme-toggle" {
        return Some(Cmd::ThemeToggle);
    }
    if line == "quit" {
        return Some(Cmd::Quit);
    }
    if let Some(path) = line.strip_prefix("apply ") {
        let path = path.trim().trim_matches('"');
        if !path.is_empty() {
            return Some(Cmd::Apply(PathBuf::from(path)));
        }
    }
    None
}

pub fn send(line: &str) -> std::io::Result<String> {
    let mut stream = UnixStream::connect(config::socket_path())?;
    stream.write_all(line.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()?;

    let mut reply = String::new();
    stream.read_to_string(&mut reply)?;
    Ok(reply.trim().to_string())
}

pub fn serve(tx: calloop::channel::Sender<Msg>) -> std::io::Result<()> {
    let path = config::socket_path();
    if path.exists() && UnixStream::connect(&path).is_ok() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AddrInUse,
            "another wallpaper-picker daemon is already running",
        ));
    }
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }

    let listener = UnixListener::bind(&path)?;
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                continue;
            };
            let _ = handle_client(stream, &tx);
        }
    });

    Ok(())
}

fn handle_client(mut stream: UnixStream, tx: &calloop::channel::Sender<Msg>) -> std::io::Result<()> {
    let mut line = String::new();
    {
        let mut reader = BufReader::new(&stream);
        reader.read_line(&mut line)?;
    }

    let Some(cmd) = parse(&line) else {
        let _ = stream.write_all(b"error: unknown command\n");
        return Ok(());
    };

    let (reply_tx, reply_rx) = std::sync::mpsc::channel();
    if tx.send(Msg::Command { cmd, reply: reply_tx }).is_err() {
        let _ = stream.write_all(b"error: daemon is not running\n");
        return Ok(());
    }

    let reply = reply_rx
        .recv_timeout(Duration::from_secs(15))
        .unwrap_or_else(|_| "error: daemon did not answer".into());
    stream.write_all(reply.as_bytes())?;
    stream.write_all(b"\n")?;
    Ok(())
}
