use serde::Deserialize;

use crate::config;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn hex(value: &str, alpha: u8) -> Option<Self> {
        let value = value.trim().trim_start_matches('#');
        let bytes = value.as_bytes();
        if bytes.len() != 6 && bytes.len() != 8 {
            return None;
        }
        if !bytes.iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
        let r = u8::from_str_radix(&value[0..2], 16).ok()?;
        let g = u8::from_str_radix(&value[2..4], 16).ok()?;
        let b = u8::from_str_radix(&value[4..6], 16).ok()?;
        let a = if bytes.len() == 8 {
            u8::from_str_radix(&value[6..8], 16).ok()?
        } else {
            alpha
        };
        Some(Self::new(r, g, b, a))
    }

    pub fn with_alpha(self, alpha: f32) -> Self {
        let alpha = alpha.clamp(0.0, 1.0);
        Self {
            a: (alpha * 255.0).round() as u8,
            ..self
        }
    }

    pub fn to_skia(self) -> tiny_skia::Color {
        tiny_skia::Color::from_rgba8(self.r, self.g, self.b, self.a)
    }
}

impl From<Color> for tiny_skia::Color {
    fn from(color: Color) -> Self {
        color.to_skia()
    }
}

pub struct Category {
    pub id: &'static str,
    pub name: &'static str,
    pub color: Color,
}

pub const CATEGORIES: [Category; 10] = [
    Category {
        id: "all",
        name: "All",
        color: Color::new(229, 231, 235, 255),
    },
    Category {
        id: "red",
        name: "Red",
        color: Color::new(239, 68, 68, 255),
    },
    Category {
        id: "orange",
        name: "Orange",
        color: Color::new(249, 115, 22, 255),
    },
    Category {
        id: "yellow",
        name: "Yellow",
        color: Color::new(234, 179, 8, 255),
    },
    Category {
        id: "green",
        name: "Green",
        color: Color::new(34, 197, 94, 255),
    },
    Category {
        id: "cyan",
        name: "Cyan",
        color: Color::new(6, 182, 212, 255),
    },
    Category {
        id: "blue",
        name: "Blue",
        color: Color::new(59, 130, 246, 255),
    },
    Category {
        id: "purple",
        name: "Purple",
        color: Color::new(139, 92, 246, 255),
    },
    Category {
        id: "pink",
        name: "Pink",
        color: Color::new(236, 72, 153, 255),
    },
    Category {
        id: "gray",
        name: "Gray",
        color: Color::new(107, 114, 128, 255),
    },
];

pub fn category_for_hue(hue: f32) -> usize {
    let hue = hue.rem_euclid(360.0);
    if hue < 18.0 || hue >= 345.0 {
        1
    } else if hue < 48.0 {
        2
    } else if hue < 72.0 {
        3
    } else if hue < 168.0 {
        4
    } else if hue < 205.0 {
        5
    } else if hue < 262.0 {
        6
    } else if hue < 310.0 {
        7
    } else {
        8
    }
}

#[allow(dead_code)]
pub fn category_for_hsv(hue: f32, saturation: f32, value: f32) -> usize {
    if value < 0.12 || saturation < 0.14 {
        return 9;
    }
    category_for_hue(hue)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Light,
    Dark,
}

impl Mode {
    pub fn parse(value: &str) -> Option<Self> {
        match value
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .to_ascii_lowercase()
            .as_str()
        {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn opposite(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }
}

#[derive(Deserialize, Default)]
struct Palette {
    #[serde(rename = "mPrimary")]
    primary: Option<String>,
    #[serde(rename = "mOnPrimary")]
    on_primary: Option<String>,
    #[serde(rename = "mSecondary")]
    secondary: Option<String>,
    #[serde(rename = "mOnSecondary")]
    on_secondary: Option<String>,
    #[serde(rename = "mTertiary")]
    tertiary: Option<String>,
    #[serde(rename = "mOnTertiary")]
    on_tertiary: Option<String>,
    #[serde(rename = "mError")]
    error: Option<String>,
    #[serde(rename = "mOnError")]
    on_error: Option<String>,
    #[serde(rename = "mSurface")]
    surface: Option<String>,
    #[serde(rename = "mOnSurface")]
    on_surface: Option<String>,
    #[serde(rename = "mSurfaceVariant")]
    surface_variant: Option<String>,
    #[serde(rename = "mOnSurfaceVariant")]
    on_surface_variant: Option<String>,
    #[serde(rename = "mOutline")]
    outline: Option<String>,
}

#[derive(Deserialize, Default)]
struct PaletteDoc {
    dark: Option<Palette>,
    light: Option<Palette>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaletteColors {
    pub primary: Color,
    pub on_primary: Color,
    pub secondary: Color,
    pub on_secondary: Color,
    pub tertiary: Color,
    pub on_tertiary: Color,
    pub error: Color,
    pub on_error: Color,
    pub surface: Color,
    pub on_surface: Color,
    pub surface_variant: Color,
    pub on_surface_variant: Color,
    pub outline: Color,
}

impl PaletteColors {
    fn from_palette(palette: &Palette, branch: &str) -> Result<Self, String> {
        let mut missing = Vec::new();
        let mut pick = |name: &'static str, value: &Option<String>| -> Color {
            match value.as_deref().and_then(|text| Color::hex(text, 255)) {
                Some(color) => color,
                None => {
                    missing.push(name);
                    Color::new(0, 0, 0, 255)
                }
            }
        };
        let colors = Self {
            primary: pick("mPrimary", &palette.primary),
            on_primary: pick("mOnPrimary", &palette.on_primary),
            secondary: pick("mSecondary", &palette.secondary),
            on_secondary: pick("mOnSecondary", &palette.on_secondary),
            tertiary: pick("mTertiary", &palette.tertiary),
            on_tertiary: pick("mOnTertiary", &palette.on_tertiary),
            error: pick("mError", &palette.error),
            on_error: pick("mOnError", &palette.on_error),
            surface: pick("mSurface", &palette.surface),
            on_surface: pick("mOnSurface", &palette.on_surface),
            surface_variant: pick("mSurfaceVariant", &palette.surface_variant),
            on_surface_variant: pick("mOnSurfaceVariant", &palette.on_surface_variant),
            outline: pick("mOutline", &palette.outline),
        };
        if missing.is_empty() {
            Ok(colors)
        } else {
            Err(format!("{branch}: missing/invalid {}", missing.join(", ")))
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub mode: String,
    pub primary: Color,
    pub on_primary: Color,
    pub secondary: Color,
    pub on_secondary: Color,
    pub tertiary: Color,
    pub on_tertiary: Color,
    pub error: Color,
    pub on_error: Color,
    pub surface: Color,
    pub on_surface: Color,
    pub surface_variant: Color,
    pub on_surface_variant: Color,
    pub outline: Color,
}

impl Theme {
    pub fn fallback(mode: &str) -> Self {
        let light = mode == "light";
        let pick = |value: &str| Color::hex(value, 255).unwrap_or(Color::new(128, 128, 128, 255));
        if light {
            Self {
                mode: "light".into(),
                primary: pick("#0058bd"),
                on_primary: pick("#ffffff"),
                secondary: pick("#495e89"),
                on_secondary: pick("#ffffff"),
                tertiary: pick("#8b36a0"),
                on_tertiary: pick("#ffffff"),
                error: pick("#ba1a1a"),
                on_error: pick("#ffffff"),
                surface: pick("#f9f9ff"),
                on_surface: pick("#191b22"),
                surface_variant: pick("#dee2f2"),
                on_surface_variant: pick("#424753"),
                outline: pick("#727785"),
            }
        } else {
            Self {
                mode: "dark".into(),
                primary: pick("#adc6ff"),
                on_primary: pick("#002e69"),
                secondary: pick("#b1c6f7"),
                on_secondary: pick("#193057"),
                tertiary: pick("#f4aeff"),
                on_tertiary: pick("#55006a"),
                error: pick("#ffb4ab"),
                on_error: pick("#690005"),
                surface: pick("#11131a"),
                on_surface: pick("#e1e2eb"),
                surface_variant: pick("#424753"),
                on_surface_variant: pick("#c2c6d5"),
                outline: pick("#8c909f"),
            }
        }
    }

    fn from_colors(mode: &str, c: &PaletteColors) -> Self {
        Self {
            mode: mode.to_string(),
            primary: c.primary,
            on_primary: c.on_primary,
            secondary: c.secondary,
            on_secondary: c.on_secondary,
            tertiary: c.tertiary,
            on_tertiary: c.on_tertiary,
            error: c.error,
            on_error: c.on_error,
            surface: c.surface,
            on_surface: c.on_surface,
            surface_variant: c.surface_variant,
            on_surface_variant: c.on_surface_variant,
            outline: c.outline,
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::fallback("dark")
    }
}

fn fnv1a64(seed: u64, bytes: &[u8]) -> u64 {
    let mut hash = seed;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[derive(Clone, Debug)]
pub struct PaletteSnapshot {
    pub mode: Mode,
    pub dark: Option<PaletteColors>,
    pub light: Option<PaletteColors>,
    pub fingerprint: u64,
    pub degraded: bool,
    pub errors: Vec<String>,
}

impl PaletteSnapshot {
    pub fn load() -> Self {
        let mode = config::read_theme_mode()
            .and_then(|value| Mode::parse(&value))
            .unwrap_or(Mode::Dark);
        let path = config::palette_path();
        let mut errors = Vec::new();
        let mut dark = None;
        let mut light = None;
        let mut hash = fnv1a64(0xcbf2_9ce4_8422_2325, mode.as_str().as_bytes());
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                hash = fnv1a64(hash, text.as_bytes());
                match serde_json::from_str::<PaletteDoc>(&text) {
                    Ok(doc) => {
                        if let Some(palette) = doc.dark.as_ref() {
                            match PaletteColors::from_palette(palette, "dark") {
                                Ok(colors) => dark = Some(colors),
                                Err(err) => errors.push(err),
                            }
                        } else {
                            errors.push("dark: branch missing".to_string());
                        }
                        if let Some(palette) = doc.light.as_ref() {
                            match PaletteColors::from_palette(palette, "light") {
                                Ok(colors) => light = Some(colors),
                                Err(err) => errors.push(err),
                            }
                        } else {
                            errors.push("light: branch missing".to_string());
                        }
                    }
                    Err(err) => errors.push(format!("palette json: {err}")),
                }
            }
            Err(err) => errors.push(format!("palette file: {err}")),
        }
        if let (Some(dark_colors), Some(light_colors)) = (dark, light) {
            if dark_colors == light_colors {
                errors.push("dark and light palettes are identical".to_string());
            }
        }
        let degraded = dark.is_none() || light.is_none() || !errors.is_empty();
        Self {
            mode,
            dark,
            light,
            fingerprint: hash,
            degraded,
            errors,
        }
    }

    pub fn theme_for(&self, mode: &str) -> Theme {
        let parsed = Mode::parse(mode).unwrap_or(Mode::Dark);
        let colors = match parsed {
            Mode::Light => self.light.as_ref(),
            Mode::Dark => self.dark.as_ref(),
        };
        match colors {
            Some(colors) => Theme::from_colors(parsed.as_str(), colors),
            None => Theme::fallback(parsed.as_str()),
        }
    }

    pub fn active(&self) -> Theme {
        self.theme_for(self.mode.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_is_ascii_safe() {
        assert_eq!(
            Color::hex("#ff00aa", 255),
            Some(Color::new(255, 0, 170, 255))
        );
        assert_eq!(Color::hex("aéabc", 255), None);
        assert_eq!(
            Color::hex("#ff00aaff", 255),
            Some(Color::new(255, 0, 170, 255))
        );
        assert_eq!(Color::hex("#gggggg", 255), None);
    }

    #[test]
    fn hue_boundaries() {
        assert_eq!(category_for_hue(0.0), 1);
        assert_eq!(category_for_hue(350.0), 1);
        assert_eq!(category_for_hue(20.0), 2);
        assert_eq!(category_for_hue(60.0), 3);
        assert_eq!(category_for_hue(120.0), 4);
        assert_eq!(category_for_hue(180.0), 5);
        assert_eq!(category_for_hue(230.0), 6);
        assert_eq!(category_for_hue(290.0), 7);
        assert_eq!(category_for_hue(320.0), 8);
        assert_eq!(category_for_hsv(300.0, 0.02, 0.5), 9);
        assert_eq!(category_for_hsv(300.0, 0.5, 0.05), 9);
    }

    #[test]
    fn hex_fuzz_no_panic() {
        let alphabet: Vec<char> = "0123456789abcdefABCDEF#gя🎨 \t".chars().collect();
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        for _ in 0..1000 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let len = (seed >> 33) as usize % 20;
            let mut value = String::new();
            for _ in 0..len {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                value.push(alphabet[(seed >> 33) as usize % alphabet.len()]);
            }
            if let Some(color) = Color::hex(&value, 200) {
                assert!(value.trim().trim_start_matches('#').is_ascii());
                let _ = color.to_skia();
            }
        }
    }
}
