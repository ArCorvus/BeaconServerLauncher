//! Launcher settings (settings.json in the app config folder).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Servers folder. Empty: `~/MCServers`.
    pub servers_dir: Option<String>,
    /// Prism Launcher path set manually. Empty: auto-detect.
    pub prism_path: Option<String>,
    /// Show advanced settings.
    pub advanced_mode: bool,
    /// UI language code (a file name in src/locales). Empty: English.
    pub language: Option<String>,
    /// Switch to the console tab when a server is started.
    pub open_console_on_start: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            servers_dir: None,
            prism_path: None,
            advanced_mode: false,
            language: None,
            open_console_on_start: true,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}

pub fn default_servers_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("MCServers")
}

pub fn servers_dir(s: &Settings) -> PathBuf {
    match s.servers_dir.as_deref().map(str::trim) {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => default_servers_dir(),
    }
}
