use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub fn home() -> PathBuf {
    if let Some(value) = std::env::var_os("HOME") {
        let path = PathBuf::from(value);
        if path.is_absolute() {
            return path;
        }
    }
    let uid = unsafe { libc::getuid() };
    if let Ok(text) = std::fs::read_to_string("/etc/passwd") {
        for line in text.lines() {
            let parts: Vec<&str> = line.split(':').collect();
            if parts.len() >= 6 && parts[2].parse::<u32>().ok() == Some(uid) {
                let path = PathBuf::from(parts[5]);
                if path.is_absolute() {
                    return path;
                }
            }
        }
    }
    PathBuf::from(".")
}

fn xdg_dir(variable: &str, fallback: &str) -> PathBuf {
    if let Some(value) = std::env::var_os(variable) {
        let path = PathBuf::from(value);
        if path.is_absolute() {
            return path;
        }
    }
    home().join(fallback)
}

pub fn config_home() -> PathBuf {
    xdg_dir("XDG_CONFIG_HOME", ".config")
}

pub fn state_home() -> PathBuf {
    xdg_dir("XDG_STATE_HOME", ".local/state")
}

pub fn cache_dir() -> PathBuf {
    xdg_dir("XDG_CACHE_HOME", ".cache")
}

pub fn runtime_dir() -> Option<PathBuf> {
    if let Some(value) = std::env::var_os("XDG_RUNTIME_DIR") {
        let path = PathBuf::from(value);
        if path.is_absolute() && path.is_dir() {
            return Some(path);
        }
    }
    let uid = unsafe { libc::getuid() };
    let fallback = PathBuf::from(format!("/run/user/{uid}"));
    if fallback.is_dir() {
        Some(fallback)
    } else {
        None
    }
}

pub fn socket_path() -> Option<PathBuf> {
    runtime_dir().map(|dir| dir.join("wallpaper-picker-rs.sock"))
}

pub fn palette_path() -> PathBuf {
    config_home().join("noctalia/palettes/current.json")
}

pub fn noctalia_settings() -> PathBuf {
    state_home().join("noctalia/settings.toml")
}

pub fn noctalia_config() -> PathBuf {
    config_home().join("noctalia/config.toml")
}

pub fn log_dir() -> PathBuf {
    state_home().join("wallpaper-picker")
}

pub fn log_path() -> PathBuf {
    log_dir().join("daemon.log")
}

pub fn cache_thumbs_dir() -> PathBuf {
    cache_dir().join("wallpaper-picker/thumbs-rs")
}

pub fn log_event(level: &str, message: &str) {
    let path = log_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ =
            std::io::Write::write_fmt(&mut file, format_args!("[{level}] {seconds} {message}\n"));
    }
}

pub fn log_line(message: &str) {
    log_event("INFO", message);
}

pub fn log_warn(message: &str) {
    log_event("WARN", message);
}

pub fn log_error(message: &str) {
    log_event("ERROR", message);
}

/// Minimal TOML-ish reader: returns (section, key, value) for scalar strings.
/// Enough for Noctalia's settings.toml / config.toml which are flat scalar
/// assignments under bracketed sections.
fn read_toml_scalars(path: &Path) -> Vec<(String, String, String)> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut section = String::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line
                .trim_matches(|c| c == '[' || c == ']')
                .trim()
                .to_string();
            continue;
        }
        let Some((key, rest)) = line.split_once('=') else {
            continue;
        };
        let value = parse_toml_string(rest.trim());
        if let Some(value) = value {
            out.push((section.clone(), key.trim().to_string(), value));
        }
    }
    out
}

fn parse_toml_string(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    if bytes.first() == Some(&b'"') {
        let mut out = String::new();
        let mut escaped = false;
        for ch in input[1..].chars() {
            if escaped {
                match ch {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    other => out.push(other),
                }
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                return Some(out);
            } else {
                out.push(ch);
            }
        }
        return None;
    }
    if bytes.first() == Some(&b'\'') {
        return input[1..].split('\'').next().map(str::to_string);
    }
    let value = input.split('#').next().unwrap_or("").trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

fn expand_tilde(value: &str) -> String {
    if let Some(rest) = value.strip_prefix("~/") {
        format!("{}/{}", home().display(), rest)
    } else if value == "~" {
        home().display().to_string()
    } else {
        value.to_string()
    }
}

/// Runtime theme mode from settings.toml, then declarative config.toml.
pub fn read_theme_mode() -> Option<String> {
    for path in [noctalia_settings(), noctalia_config()] {
        let mut mode = None;
        for (section, key, value) in read_toml_scalars(&path) {
            if section == "theme" && key == "mode" {
                let value = value.to_ascii_lowercase();
                if value == "light" || value == "dark" {
                    mode = Some(value);
                }
            }
        }
        if mode.is_some() {
            return mode;
        }
    }
    None
}

pub fn wallpaper_dir() -> PathBuf {
    for path in [noctalia_settings(), noctalia_config()] {
        for (section, key, value) in read_toml_scalars(&path) {
            if section == "wallpaper" && key == "directory" {
                let expanded = expand_tilde(&value);
                let candidate = PathBuf::from(expanded);
                if candidate.is_absolute() && candidate.is_dir() {
                    return candidate;
                }
            }
        }
    }
    for candidate in [
        home().join("Pictures/Wallpapers"),
        home().join("Data/Pictures/Wallpapers"),
    ] {
        if candidate.is_dir() {
            return candidate;
        }
    }
    home().join("Data/Pictures/Wallpapers")
}

pub fn current_wallpaper() -> Option<PathBuf> {
    let entries = read_toml_scalars(&noctalia_settings());
    for prefix in ["wallpaper.last", "wallpaper.default"] {
        let mut best: Option<String> = None;
        for (section, key, value) in &entries {
            if key == "path" && (section == prefix || section.starts_with(&format!("{prefix}."))) {
                best = Some(value.clone());
            }
        }
        if let Some(value) = best {
            let expanded = expand_tilde(&value);
            let path = PathBuf::from(expanded);
            if path.is_absolute() {
                return Some(path);
            }
        }
    }
    None
}

fn user_name() -> String {
    std::env::var("USER").unwrap_or_else(|_| {
        home()
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("user")
            .to_string()
    })
}

fn noctalia_bin() -> OsString {
    if let Some(value) = std::env::var_os("NOCTALIA_BIN") {
        if !value.is_empty() {
            return value;
        }
    }
    let user = user_name();
    let candidates = [
        PathBuf::from(format!("/etc/profiles/per-user/{user}/bin/noctalia")),
        PathBuf::from("/run/current-system/sw/bin/noctalia"),
        home().join(".nix-profile/bin/noctalia"),
        home().join(".local/bin/noctalia"),
    ];
    for candidate in candidates {
        if candidate.is_file() {
            return candidate.into_os_string();
        }
    }
    OsString::from("noctalia")
}

fn run_timeout(mut cmd: Command, timeout: Duration) -> Result<String, String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|err| err.to_string())?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("noctalia command timed out".to_string());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(err.to_string());
            }
        }
    };
    let mut stdout = String::new();
    if let Some(mut pipe) = child.stdout.take() {
        let _ = pipe.read_to_string(&mut stdout);
    }
    let mut stderr = String::new();
    if let Some(mut pipe) = child.stderr.take() {
        let _ = pipe.read_to_string(&mut stderr);
    }
    if status.success() {
        Ok(stdout.trim().to_string())
    } else {
        let msg = stderr.trim();
        if msg.is_empty() {
            Err(format!("noctalia exited with {status}"))
        } else {
            Err(msg.to_string())
        }
    }
}

pub fn set_wallpaper(path: &Path) -> Result<(), String> {
    let mut cmd = Command::new(noctalia_bin());
    cmd.args(["msg", "wallpaper-set"]).arg(path);
    run_timeout(cmd, Duration::from_secs(3)).map(|_| ())
}

pub fn set_theme_mode(mode: &str) -> Result<(), String> {
    let mut cmd = Command::new(noctalia_bin());
    cmd.args(["msg", "theme-mode-set", mode]);
    run_timeout(cmd, Duration::from_secs(3)).map(|_| ())
}

pub fn validate_wallpaper_path(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err("empty path".to_string());
    }
    let canonical =
        std::fs::canonicalize(path).map_err(|err| format!("{}: {err}", path.display()))?;
    let root =
        std::fs::canonicalize(wallpaper_dir()).map_err(|err| format!("wallpaper dir: {err}"))?;
    if !canonical.starts_with(&root) {
        return Err("path is outside the wallpaper directory".to_string());
    }
    if !canonical.is_file() {
        return Err("not a regular file".to_string());
    }
    Ok(canonical)
}
