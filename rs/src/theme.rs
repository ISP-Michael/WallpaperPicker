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
