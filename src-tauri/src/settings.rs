//! Настройки лаунчера (settings.json в папке конфигурации приложения).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Папка с серверами. Пусто — `~/MCServers`.
    pub servers_dir: Option<String>,
    /// Путь к Prism Launcher, указанный вручную. Пусто — автопоиск.
    pub prism_path: Option<String>,
    /// Показывать расширенные настройки.
    pub advanced_mode: bool,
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
