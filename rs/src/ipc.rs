use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use crate::config;

const MAX_LINE: u64 = 4096;
const MAX_CLIENTS: usize = 8;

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

pub struct ThumbEntry {
    pub path: PathBuf,
    pub key: u64,
    pub result: Result<(tiny_skia::Pixmap, usize), String>,
}

pub enum Msg {
    Command {
        cmd: Cmd,
        reply: Sender<String>,
    },
    Thumbs {
        generation: u64,
        entries: Vec<ThumbEntry>,
    },
    Full {
        generation: u64,
        path: PathBuf,
        width: u32,
        height: u32,
        result: Result<tiny_skia::Pixmap, String>,
    },
    Background {
        generation: u64,
        path: PathBuf,
        width: u32,
        height: u32,
        hires: bool,
        result: Option<tiny_skia::Pixmap>,
    },
    ThemeModeDone {
        target: String,
        result: Result<(), String>,
    },
    ApplyDone {
        path: PathBuf,
        result: Result<(), String>,
        reply: Option<Sender<String>>,
    },
    FilesChanged,
    DirChanged,
}

pub fn parse(line: &str) -> Option<Cmd> {
    let line = line.trim_end_matches(['\r', '\n']);
    match line {
        "open" => return Some(Cmd::Open),
        "close" => return Some(Cmd::Close),
        "toggle" => return Some(Cmd::Toggle),
        "ping" => return Some(Cmd::Ping),
        "status" => return Some(Cmd::Status),
        "reload" => return Some(Cmd::Reload),
        "trim" => return Some(Cmd::Trim),
        "theme-toggle" => return Some(Cmd::ThemeToggle),
        "quit" => return Some(Cmd::Quit),
        _ => {}
    }
    if let Some(path) = line.strip_prefix("apply ") {
        if !path.is_empty() && !path.contains('\0') && !path.contains('\n') {
            return Some(Cmd::Apply(PathBuf::from(path)));
        }
    }
    None
}

pub fn send(line: &str) -> std::io::Result<String> {
    let path = config::socket_path()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no runtime dir"))?;
    let mut stream = UnixStream::connect(&path)?;
    stream.set_read_timeout(Some(Duration::from_secs(8)))?;
    stream.set_write_timeout(Some(Duration::from_secs(4)))?;
    stream.write_all(line.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()?;

    let mut reply = String::new();
    stream.take(1024 * 1024).read_to_string(&mut reply)?;
    let trimmed = reply.trim().to_string();
    if trimmed.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "empty reply from daemon",
        ));
    }
    Ok(trimmed)
}

fn peer_uid(stream: &UnixStream) -> Option<u32> {
    #[cfg(target_os = "linux")]
    {
        let fd = stream.as_raw_fd();
        let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let rc = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                &mut cred as *mut _ as *mut libc::c_void,
                &mut len,
            )
        };
        if rc == 0 { Some(cred.uid) } else { None }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = stream;
        Some(unsafe { libc::geteuid() })
    }
}

pub struct Server {
    socket: PathBuf,
    _lock: File,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.socket);
    }
}

fn acquire_lock(dir: &Path) -> Result<File, String> {
    let lock_path = dir.join("wallpaper-picker-rs.lock");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|err| format!("lock {}: {err}", lock_path.display()))?;
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc != 0 {
        return Err("another wallpaper-picker daemon is already running".to_string());
    }
    Ok(file)
}

pub fn serve(tx: calloop::channel::Sender<Msg>) -> Result<Server, String> {
    let dir =
        config::runtime_dir().ok_or_else(|| "XDG_RUNTIME_DIR is not available".to_string())?;
    let meta =
        std::fs::symlink_metadata(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    if !meta.is_dir() {
        return Err(format!("{} is not a directory", dir.display()));
    }
    let euid = unsafe { libc::geteuid() };
    if meta.uid() != euid {
        return Err(format!(
            "{} is not owned by the current user",
            dir.display()
        ));
    }
    let lock = acquire_lock(&dir)?;

    let socket = dir.join("wallpaper-picker-rs.sock");
    if let Ok(existing) = std::fs::symlink_metadata(&socket) {
        if existing.file_type().is_socket() {
            let _ = std::fs::remove_file(&socket);
        } else {
            return Err(format!("{} exists and is not a socket", socket.display()));
        }
    }
    let listener =
        UnixListener::bind(&socket).map_err(|err| format!("bind {}: {err}", socket.display()))?;
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600))
        .map_err(|err| format!("chmod {}: {err}", socket.display()))?;

    let active = Arc::new(AtomicUsize::new(0));
    thread::Builder::new()
        .name("ipc-accept".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
                    continue;
                };
                if active.load(Ordering::Relaxed) >= MAX_CLIENTS {
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                    continue;
                }
                active.fetch_add(1, Ordering::Relaxed);
                let tx = tx.clone();
                let active_thread = active.clone();
                if thread::Builder::new()
                    .name("ipc-client".into())
                    .spawn(move || {
                        let _ = handle_client(stream, &tx);
                        active_thread.fetch_sub(1, Ordering::Relaxed);
                    })
                    .is_err()
                {
                    active.fetch_sub(1, Ordering::Relaxed);
                }
            }
        })
        .map_err(|err| err.to_string())?;

    Ok(Server {
        socket,
        _lock: lock,
    })
}

fn write_error(stream: &mut UnixStream, message: &str) {
    let _ = stream.write_all(format!("error: {message}\n").as_bytes());
    let _ = stream.flush();
}

fn handle_client(
    mut stream: UnixStream,
    tx: &calloop::channel::Sender<Msg>,
) -> std::io::Result<()> {
    let euid = unsafe { libc::geteuid() };
    match peer_uid(&stream) {
        Some(uid) if uid == euid => {}
        _ => {
            write_error(&mut stream, "permission denied");
            return Ok(());
        }
    }
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;

    let reader_stream = stream.try_clone()?;
    let mut reader = BufReader::new(reader_stream);
    let mut line = String::new();
    {
        let mut limited = (&mut reader).take(MAX_LINE);
        limited.read_line(&mut line)?;
    }
    if line.len() as u64 >= MAX_LINE || !line.ends_with('\n') {
        write_error(&mut stream, "line too long or incomplete");
        return Ok(());
    }

    let Some(cmd) = parse(&line) else {
        write_error(&mut stream, "unknown command");
        return Ok(());
    };

    let (reply_tx, reply_rx) = std::sync::mpsc::channel();
    if tx
        .send(Msg::Command {
            cmd,
            reply: reply_tx,
        })
        .is_err()
    {
        write_error(&mut stream, "daemon is not running");
        return Ok(());
    }

    let reply = match reply_rx.recv_timeout(Duration::from_secs(12)) {
        Ok(reply) => reply,
        Err(_) => "error: daemon did not answer".to_string(),
    };
    stream.write_all(reply.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_commands() {
        assert!(matches!(parse("open\n"), Some(Cmd::Open)));
        assert!(matches!(parse("theme-toggle"), Some(Cmd::ThemeToggle)));
        assert!(
            matches!(parse("apply /tmp/a b.jpg"), Some(Cmd::Apply(path)) if path == Path::new("/tmp/a b.jpg"))
        );
        assert!(parse("apply ").is_none());
        assert!(parse("apply ").is_none());
        assert!(parse("nope").is_none());
    }

    #[test]
    fn parse_keeps_quotes_and_spaces_in_path() {
        let cmd = parse("apply  /tmp/ leading \"quoted\".jpg").unwrap();
        match cmd {
            Cmd::Apply(path) => assert_eq!(path, Path::new(" /tmp/ leading \"quoted\".jpg")),
            _ => panic!("wrong cmd"),
        }
    }

    #[test]
    fn parse_fuzz_no_panic_and_valid() {
        let alphabet: Vec<char> =
            "apply open close status theme-toggle quit\\n\\r\\0 /tmp/a.jpg\\tя"
                .chars()
                .collect();
        let mut seed = 0xdead_beef_1234_5678u64;
        for _ in 0..1000 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let len = (seed >> 33) as usize % 80;
            let mut line = String::new();
            for _ in 0..len {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                line.push(alphabet[(seed >> 33) as usize % alphabet.len()]);
            }
            if let Some(cmd) = parse(&line) {
                if let Cmd::Apply(path) = cmd {
                    let text = path.to_string_lossy();
                    assert!(!text.contains('\0') && !text.contains('\n') && !text.is_empty());
                }
            }
        }
    }
}
