use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Clone, Serialize, Deserialize)]
pub struct Settings {
    pub dark_mode: bool,
    pub show_hidden: bool,
    pub details_view: bool,
}

impl Default for Settings {
    fn default() -> Self { Self { dark_mode: true, show_hidden: false, details_view: true } }
}

impl Settings {
    fn path() -> Option<PathBuf> {
        directories::ProjectDirs::from("com", "Lumen", "LumenFileExplorer")
            .map(|p| p.config_dir().join("settings.json"))
    }

    pub fn load() -> Self {
        Self::path().and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        if let Some(path) = Self::path() {
            if let Some(parent) = path.parent() { let _ = fs::create_dir_all(parent); }
            if let Ok(json) = serde_json::to_string_pretty(self) { let _ = fs::write(path, json); }
        }
    }
}
