use serde::Deserialize;

use crate::config;

#[derive(Clone, Copy, Debug)]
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
        if value.len() != 6 {
            return None;
        }
        let r = u8::from_str_radix(&value[0..2], 16).ok()?;
        let g = u8::from_str_radix(&value[2..4], 16).ok()?;
        let b = u8::from_str_radix(&value[4..6], 16).ok()?;
        Some(Self::new(r, g, b, alpha))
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

pub fn category_for_hsv(hue: f32, saturation: f32, value: f32) -> usize {
    if value < 0.12 || saturation < 0.14 {
        return 9;
    }
    if hue < 15.0 || hue >= 345.0 {
        return 1;
    }
    if hue < 45.0 {
        return 2;
    }
    if hue < 75.0 {
        return 3;
    }
    if hue < 165.0 {
        return 4;
    }
    if hue < 200.0 {
        return 5;
    }
    if hue < 260.0 {
        return 6;
    }
    if hue < 310.0 {
        return 7;
    }
    8
}

#[derive(Deserialize, Default)]
struct Palette {
    #[serde(rename = "mPrimary")]
    primary: Option<String>,
    #[serde(rename = "mSurface")]
    surface: Option<String>,
    #[serde(rename = "mSurfaceVariant")]
    surface_variant: Option<String>,
    #[serde(rename = "mOnSurface")]
    on_surface: Option<String>,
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

#[derive(Clone)]
pub struct Theme {
    pub mode: String,
    pub primary: Color,
    pub surface: Color,
    pub surface_variant: Color,
    pub on_surface: Color,
    pub on_surface_variant: Color,
    pub outline: Color,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            mode: "dark".into(),
            primary: Color::hex("#33b1ff", 255).unwrap(),
            surface: Color::hex("#161616", 255).unwrap(),
            surface_variant: Color::hex("#262626", 255).unwrap(),
            on_surface: Color::hex("#f2f4f8", 255).unwrap(),
            on_surface_variant: Color::hex("#c2c6d5", 255).unwrap(),
            outline: Color::hex("#525252", 255).unwrap(),
        }
    }
}

impl Theme {
    pub fn instant_mode(mode: &str, current: &Theme) -> Self {
        let mut theme = current.clone();
        theme.mode = mode.to_string();

        if mode == "light" {
            theme.primary = Color::hex("#0058bd", 255).unwrap_or(theme.primary);
            theme.surface = Color::hex("#f9f9ff", 255).unwrap_or(theme.surface);
            theme.surface_variant = Color::hex("#dee2f2", 255).unwrap_or(theme.surface_variant);
            theme.on_surface = Color::hex("#191b22", 255).unwrap_or(theme.on_surface);
            theme.on_surface_variant =
                Color::hex("#43474f", 255).unwrap_or(theme.on_surface_variant);
            theme.outline = Color::hex("#727785", 255).unwrap_or(theme.outline);
        } else {
            theme.primary = Color::hex("#adc6ff", 255).unwrap_or(theme.primary);
            theme.surface = Color::hex("#11131a", 255).unwrap_or(theme.surface);
            theme.surface_variant = Color::hex("#424753", 255).unwrap_or(theme.surface_variant);
            theme.on_surface = Color::hex("#e1e2eb", 255).unwrap_or(theme.on_surface);
            theme.on_surface_variant =
                Color::hex("#c2c6d5", 255).unwrap_or(theme.on_surface_variant);
            theme.outline = Color::hex("#8c909f", 255).unwrap_or(theme.outline);
        }

        theme
    }

    pub fn load() -> Self {
        let mode = config::noctalia(&["theme-mode-get"])
            .map(|value| value.trim().to_string())
            .filter(|value| value == "light" || value == "dark")
            .unwrap_or_else(|| "dark".into());

        let doc: PaletteDoc = std::fs::read_to_string(config::palette_path())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();

        let palette = if mode == "light" {
            doc.light.as_ref().or(doc.dark.as_ref())
        } else {
            doc.dark.as_ref().or(doc.light.as_ref())
        };

        let fallback = Theme::default();
        let Some(palette) = palette else {
            return Theme {
                mode,
                ..fallback
            };
        };

        let pick = |value: &Option<String>, default: Color| {
            value
                .as_deref()
                .and_then(|value| Color::hex(value, 255))
                .unwrap_or(default)
        };

        Self {
            mode,
            primary: pick(&palette.primary, fallback.primary),
            surface: pick(&palette.surface, fallback.surface),
            surface_variant: pick(&palette.surface_variant, fallback.surface_variant),
            on_surface: pick(&palette.on_surface, fallback.on_surface),
            on_surface_variant: pick(&palette.on_surface_variant, fallback.on_surface_variant),
            outline: pick(&palette.outline, fallback.outline),
        }
    }
}
