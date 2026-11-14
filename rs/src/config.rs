use std::path::{Path, PathBuf};
use std::process::Command;

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/home/Michael"))
}

pub fn cache_dir() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(".cache"))
}

pub fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

pub fn socket_path() -> PathBuf {
    runtime_dir().join("wallpaper-picker-rs.sock")
}

pub fn palette_path() -> PathBuf {
    home().join(".config/noctalia/palettes/current.json")
}

pub fn noctalia_settings() -> PathBuf {
    home().join(".local/state/noctalia/settings.toml")
}

fn run_trim(mut cmd: Command) -> Option<String> {
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

pub fn noctalia(args: &[&str]) -> Option<String> {
    let mut cmd = Command::new("noctalia");
    cmd.arg("msg").args(args);
    run_trim(cmd)
}

pub fn wallpaper_dir() -> PathBuf {
    if let Some(value) = noctalia(&["config-get", "wallpaper.directory"]) {
        let value = value.trim().trim_matches(|c| c == '"' || c == '\'').to_string();
        if !value.is_empty() {
            return PathBuf::from(value);
        }
    }

    let pictures = home().join("Pictures/Wallpapers");
    if pictures.is_dir() {
        return pictures;
    }

    home().join("Data/Pictures/Wallpapers")
}

pub fn current_wallpaper() -> Option<PathBuf> {
    if let Some(value) = noctalia(&["wallpaper-get"]) {
        let value = value.trim().trim_matches('"').to_string();
        if value.starts_with('/') {
            return Some(PathBuf::from(value));
        }
    }

    let text = std::fs::read_to_string(noctalia_settings()).ok()?;
    for key in ["[wallpaper.last]", "[wallpaper.default]"] {
        let Some(start) = text.find(key) else {
            continue;
        };

        for line in text[start + key.len()..].lines().take(8) {
            let line = line.trim();
            if line.starts_with('[') {
                break;
            }
            let Some(rest) = line.strip_prefix("path") else {
                continue;
            };
            let value = rest.trim_start().trim_start_matches('=').trim().trim_matches('"');
            if value.starts_with('/') {
                return Some(PathBuf::from(value));
            }
        }
    }

    None
}

pub fn set_wallpaper(path: &Path) -> Result<(), String> {
    let out = Command::new("noctalia")
        .args(["msg", "wallpaper-set"])
        .arg(path)
        .output()
        .map_err(|err| err.to_string())?;

    if out.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if stderr.is_empty() {
        Err(format!("noctalia exited with {}", out.status))
    } else {
        Err(stderr)
    }
}

pub fn set_theme_mode(mode: &str) -> Result<(), String> {
    let commands: [&[&str]; 3] = [
        &["theme-mode-set", mode],
        &["color-scheme-set", "wallpaper", "m3-content"],
        &["templates-apply"],
    ];

    for args in commands {
        let out = Command::new("noctalia")
            .arg("msg")
            .args(args)
            .output()
            .map_err(|err| err.to_string())?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(if stderr.is_empty() {
                format!("noctalia exited with {}", out.status)
            } else {
                stderr
            });
        }
    }

    Ok(())
}
