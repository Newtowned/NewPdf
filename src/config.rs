use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// RGB color pair used when Sioyek-style dark mode is enabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DarkPalette {
    pub bg: [u8; 3],
    pub fg: [u8; 3],
}

impl Default for DarkPalette {
    fn default() -> Self {
        Self {
            bg: [24, 24, 27],
            fg: [228, 228, 231],
        }
    }
}

/// Default TOML configuration written when no config file exists yet.
pub const DEFAULT_CONFIG_TOML: &str = r##"# NewPdf configuration file
# Edit values and press 'r' inside the viewer to reload without restarting.

default_zoom = 1.0
zoom_step = 1.15
scroll_step_px = 140.0
half_page_factor = 0.5
wheel_speed = 1.0
page_gap_px = 16.0
dark_mode = false
dark_bg_hex = "#18181b"
dark_fg_hex = "#e4e4e7"
window_width = 1100.0
window_height = 850.0
cache_pages = 24
lcd_text = false
# Optional custom editor command for Cmd+R (e.g. "zed", "code", "open")
# editor = "zed"
"##;

/// User-configurable preferences for NewPdf.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppConfig {
    pub default_zoom: f32,
    pub zoom_step: f32,
    pub scroll_step_px: f32,
    pub half_page_factor: f32,
    pub wheel_speed: f32,
    pub page_gap_px: f32,
    pub dark_mode: bool,
    pub dark_bg_hex: String,
    pub dark_fg_hex: String,
    pub window_width: f32,
    pub window_height: f32,
    pub cache_pages: usize,
    pub lcd_text: bool,
    pub editor: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            default_zoom: 1.0,
            zoom_step: 1.15,
            scroll_step_px: 140.0,
            half_page_factor: 0.5,
            wheel_speed: 1.0,
            page_gap_px: 16.0,
            dark_mode: false,
            dark_bg_hex: "#18181b".to_owned(),
            dark_fg_hex: "#e4e4e7".to_owned(),
            window_width: 1100.0,
            window_height: 850.0,
            cache_pages: 24,
            lcd_text: false,
            editor: None,
        }
    }
}

impl AppConfig {
    /// Clamps numeric fields to safe ranges.
    pub fn sanitized(mut self) -> Self {
        self.default_zoom = clamp_finite(self.default_zoom, 0.25, 4.0, 1.0);
        self.zoom_step = clamp_finite(self.zoom_step, 1.02, 2.0, 1.15);
        self.scroll_step_px = clamp_finite(self.scroll_step_px, 5.0, 500.0, 140.0);
        self.half_page_factor = clamp_finite(self.half_page_factor, 0.1, 1.0, 0.5);
        self.wheel_speed = clamp_finite(self.wheel_speed, 0.1, 5.0, 1.0);
        self.page_gap_px = clamp_finite(self.page_gap_px, 0.0, 120.0, 16.0);
        self.window_width = clamp_finite(self.window_width, 400.0, 3840.0, 1100.0);
        self.window_height = clamp_finite(self.window_height, 300.0, 2160.0, 850.0);
        self.cache_pages = self.cache_pages.clamp(4, 128);
        self
    }

    /// Resolves dark mode background and foreground colors with safe fallback.
    pub fn dark_palette(&self) -> DarkPalette {
        let defaults = DarkPalette::default();
        DarkPalette {
            bg: parse_hex_rgb(&self.dark_bg_hex).unwrap_or(defaults.bg),
            fg: parse_hex_rgb(&self.dark_fg_hex).unwrap_or(defaults.fg),
        }
    }
}

#[inline]
fn clamp_finite(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

/// Parses `#RRGGBB` or `RRGGBB` into an `[R, G, B]` array.
pub fn parse_hex_rgb(hex: &str) -> Option<[u8; 3]> {
    let clean = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    if clean.len() != 6 || !clean.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&clean[0..2], 16).ok()?;
    let g = u8::from_str_radix(&clean[2..4], 16).ok()?;
    let b = u8::from_str_radix(&clean[4..6], 16).ok()?;
    Some([r, g, b])
}

/// Returns the configuration file path (`NEWPDF_CONFIG` or `~/.config/newpdf/config.toml`).
pub fn default_config_path() -> PathBuf {
    if let Some(override_path) = std::env::var_os("NEWPDF_CONFIG")
        && !override_path.is_empty()
    {
        return PathBuf::from(override_path);
    }

    if let Some(home) = dirs::home_dir() {
        return home.join(".config").join("newpdf").join("config.toml");
    }

    PathBuf::from("config.toml")
}

/// Ensures the config file exists on disk (creating it with defaults if missing).
pub fn ensure_config_exists(path: &Path) -> Result<()> {
    if !path.exists() {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).with_context(|| {
                format!("Failed to create config directory {}", parent.display())
            })?;
        }
        fs::write(path, DEFAULT_CONFIG_TOML)
            .with_context(|| format!("Failed to write default config {}", path.display()))?;
    }
    Ok(())
}

/// Opens the configuration file in the configured editor (or macOS default text editor).
pub fn open_in_editor(config_path: &Path, editor: Option<&str>) -> Result<()> {
    ensure_config_exists(config_path)?;

    let custom = editor.map(str::trim).filter(|s| !s.is_empty());
    if let Some(cmd) = custom {
        Command::new(cmd)
            .arg(config_path)
            .spawn()
            .with_context(|| format!("Failed to launch editor `{cmd}`"))?;
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg("-t")
            .arg(config_path)
            .spawn()
            .context("Failed to open config file with macOS `open -t`")?;
        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    {
        anyhow::bail!("Set `editor = \"...\"` in {}", config_path.display())
    }
}

/// Loads the TOML config file, creating it with defaults if it does not exist.
/// Returns the effective config and an optional English notice/error for the status bar.
pub fn load_or_create(path: &Path) -> (AppConfig, Option<String>) {
    if !path.exists() {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(path, DEFAULT_CONFIG_TOML);
        return (AppConfig::default(), None);
    }

    let raw = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(err) => {
            return (
                AppConfig::default(),
                Some(format!("Config read error: {err}")),
            );
        }
    };

    match toml::from_str::<AppConfig>(&raw) {
        Ok(parsed) => (parsed.sanitized(), None),
        Err(err) => (
            AppConfig::default(),
            Some(format!("Invalid config ({}): {err}", path.display())),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_path(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        std::env::temp_dir().join(format!("newpdf_test_{name}_{nanos}.toml"))
    }

    #[test]
    fn default_template_matches_default_config() {
        let parsed: AppConfig =
            toml::from_str(DEFAULT_CONFIG_TOML).expect("default template must parse");
        assert_eq!(parsed, AppConfig::default());
    }

    #[test]
    fn partial_config_overrides_only_given_fields() {
        let parsed: AppConfig = toml::from_str(
            r#"
scroll_step_px = 42.0
dark_mode = true
"#,
        )
        .expect("partial config must parse");

        assert_eq!(parsed.scroll_step_px, 42.0);
        assert!(parsed.dark_mode);
        assert_eq!(parsed.default_zoom, AppConfig::default().default_zoom);
        assert_eq!(parsed.cache_pages, AppConfig::default().cache_pages);
    }

    #[test]
    fn creates_reloads_and_handles_invalid_toml() {
        let path = unique_temp_path("lifecycle");
        let _ = fs::remove_file(&path);

        let (cfg, err) = load_or_create(&path);
        assert!(err.is_none());
        assert_eq!(cfg, AppConfig::default());
        assert!(path.exists());

        fs::write(&path, "scroll_step_px = 35.0\ncache_pages = 32\n").expect("write override");
        let (reloaded, err) = load_or_create(&path);
        assert!(err.is_none());
        assert_eq!(reloaded.scroll_step_px, 35.0);
        assert_eq!(reloaded.cache_pages, 32);

        fs::write(&path, "not = [valid toml").expect("write invalid");
        let (fallback, err) = load_or_create(&path);
        assert!(err.is_some());
        assert_eq!(fallback, AppConfig::default());

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn parses_hex_colors_and_clamps_bounds() {
        assert_eq!(parse_hex_rgb("#1a2b3c"), Some([0x1a, 0x2b, 0x3c]));
        assert_eq!(parse_hex_rgb("ffffff"), Some([255, 255, 255]));
        assert_eq!(parse_hex_rgb("bad"), None);

        let raw = AppConfig {
            default_zoom: 10.0,
            zoom_step: 0.5,
            scroll_step_px: -20.0,
            half_page_factor: 5.0,
            wheel_speed: 0.0,
            page_gap_px: -4.0,
            window_width: 100.0,
            window_height: 9999.0,
            cache_pages: 999,
            dark_bg_hex: "#101012".to_owned(),
            dark_fg_hex: "invalid".to_owned(),
            ..AppConfig::default()
        };

        let clamped = raw.sanitized();
        assert_eq!(clamped.default_zoom, 4.0);
        assert_eq!(clamped.zoom_step, 1.02);
        assert_eq!(clamped.scroll_step_px, 5.0);
        assert_eq!(clamped.half_page_factor, 1.0);
        assert_eq!(clamped.wheel_speed, 0.1);
        assert_eq!(clamped.page_gap_px, 0.0);
        assert_eq!(clamped.window_width, 400.0);
        assert_eq!(clamped.window_height, 2160.0);
        assert_eq!(clamped.cache_pages, 128);

        let palette = clamped.dark_palette();
        assert_eq!(palette.bg, [0x10, 0x10, 0x12]);
        assert_eq!(palette.fg, DarkPalette::default().fg);
    }

    #[test]
    fn ensure_config_exists_creates_file_and_parses_editor() {
        let path = unique_temp_path("editor_cfg");
        let _ = fs::remove_file(&path);

        ensure_config_exists(&path).expect("config file should be created");
        assert!(path.exists());

        let parsed: AppConfig =
            toml::from_str("editor = \"zed\"\n").expect("editor field must parse");
        assert_eq!(parsed.editor.as_deref(), Some("zed"));

        let _ = fs::remove_file(&path);
    }
}
