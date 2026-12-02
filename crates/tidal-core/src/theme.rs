use crate::geom::Color;
use serde::Deserialize;
use std::path::Path;

/// Colours and a few metrics. Loaded from `assets/theme.json`; the simulator
/// reloads it on save so you can tune the look live.
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub bg: Color,
    pub sidebar_bg: Color,
    pub surface: Color,
    pub surface_focus: Color,
    pub text: Color,
    pub text_dim: Color,
    pub accent: Color,
    pub card_radius: f32,
}

impl Default for Theme {
    fn default() -> Self {
        let h = |s: &str| Color::from_hex(s).unwrap();
        // Black and white, like the service's own client: the artwork and the tier badge are the
        // only colours on screen.
        Theme {
            bg: h("#000000"),
            sidebar_bg: h("#000000"),
            surface: h("#141414"),
            surface_focus: h("#262626"),
            text: h("#ffffff"),
            text_dim: h("#9e9e9e"),
            accent: h("#ffffff"),
            card_radius: 18.0,
        }
    }
}

impl Theme {
    pub fn from_json(s: &str) -> Result<Theme, serde_json::Error> {
        serde_json::from_str(s)
    }

    pub fn load(path: &Path) -> Result<Theme, String> {
        let s = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        Theme::from_json(&s).map_err(|e| e.to_string())
    }
}
