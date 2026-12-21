use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::config;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SortMode {
    #[default]
    Name,
    NameDesc,
    Recent,
    Favorites,
}

impl SortMode {
    #[cfg(test)]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "name" | "az" => Some(Self::Name),
            "name_desc" | "za" => Some(Self::NameDesc),
            "recent" | "new" => Some(Self::Recent),
            "favorites" | "fav" => Some(Self::Favorites),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::NameDesc => "name_desc",
            Self::Recent => "recent",
            Self::Favorites => "favorites",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name A-Z",
            Self::NameDesc => "Name Z-A",
            Self::Recent => "Recently modified",
            Self::Favorites => "Favorites first",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Name => Self::NameDesc,
            Self::NameDesc => Self::Recent,
            Self::Recent => Self::Favorites,
            Self::Favorites => Self::Name,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Library {
    #[serde(default)]
    pub favorites: HashSet<String>,
    #[serde(default)]
    pub tags: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub sort: SortMode,
}

pub fn normalize_tags(raw: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for part in raw.split(|ch: char| ch == ',' || ch.is_whitespace()) {
        let tag = part
            .trim()
            .trim_start_matches('#')
            .to_lowercase()
            .chars()
            .filter(|ch| ch.is_alphanumeric() || *ch == '-' || *ch == '_')
            .take(24)
            .collect::<String>();
        if tag.is_empty() || !seen.insert(tag.clone()) {
            continue;
        }
        out.push(tag);
        if out.len() >= 16 {
            break;
        }
    }
    out
}

impl Library {
    pub fn path() -> PathBuf {
        config::state_home().join("wallpaper-picker/library.json")
    }

    pub fn load() -> Self {
        let Ok(text) = std::fs::read_to_string(Self::path()) else {
            return Self::default();
        };
        let mut library: Self = serde_json::from_str(&text).unwrap_or_default();
        let mut clean = HashMap::new();
        for (name, tags) in library.tags {
            let joined = tags.join(",");
            let normalized = normalize_tags(&joined);
            if !normalized.is_empty() {
                clean.insert(name, normalized);
            }
        }
        library.tags = clean;
        library
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path();
        let Some(parent) = path.parent() else {
            return Err("no library state dir".to_string());
        };
        if let Err(err) = std::fs::create_dir_all(parent) {
            return Err(format!("{}: {err}", parent.display()));
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(|err| err.to_string())?;
        let tmp = parent.join(format!(".library-{}.tmp", std::process::id()));
        std::fs::write(&tmp, bytes).map_err(|err| err.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|err| {
            let _ = std::fs::remove_file(&tmp);
            err.to_string()
        })
    }

    pub fn toggle_favorite(&mut self, name: &str) -> bool {
        if self.favorites.remove(name) {
            false
        } else {
            self.favorites.insert(name.to_string());
            true
        }
    }

    pub fn tags_for(&self, name: &str) -> Vec<String> {
        self.tags.get(name).cloned().unwrap_or_default()
    }

    pub fn set_tags(&mut self, name: &str, raw: &str) {
        let tags = normalize_tags(raw);
        if tags.is_empty() {
            self.tags.remove(name);
        } else {
            self.tags.insert(name.to_string(), tags);
        }
    }

    pub fn tag_count(&self) -> usize {
        self.tags.values().map(Vec::len).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_normalized_and_limited() {
        assert_eq!(
            normalize_tags(" #Purple, walls  purple 2d\tФОТО "),
            vec!["purple", "walls", "2d", "фото"]
        );
        assert_eq!(normalize_tags(",,,  "), Vec::<String>::new());
        let many = (0..40)
            .map(|i| format!("tag{i}"))
            .collect::<Vec<String>>()
            .join(" ");
        assert_eq!(normalize_tags(&many).len(), 16);
        let long = "a".repeat(100);
        assert_eq!(normalize_tags(&long)[0].len(), 24);
    }

    #[test]
    fn sort_mode_cycles_and_parses() {
        let mut mode = SortMode::Name;
        for _ in 0..4 {
            let next = mode.next();
            assert_eq!(SortMode::parse(next.as_str()), Some(next));
            mode = next;
        }
        assert_eq!(mode, SortMode::Name);
        assert_eq!(SortMode::parse("favorites"), Some(SortMode::Favorites));
        assert_eq!(SortMode::parse("nope"), None);
    }

    #[test]
    fn favorite_toggle_roundtrip() {
        let mut lib = Library::default();
        assert!(lib.toggle_favorite("a.jpg"));
        assert!(lib.favorites.contains("a.jpg"));
        assert!(!lib.toggle_favorite("a.jpg"));
        assert!(!lib.favorites.contains("a.jpg"));
        lib.set_tags("a.jpg", "#One two, two");
        assert_eq!(lib.tags_for("a.jpg"), vec!["one", "two"]);
        lib.set_tags("a.jpg", "   ");
        assert!(lib.tags_for("a.jpg").is_empty());
    }
}
