use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const SETTINGS_FILE: &str = "MultiFormatSettings.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub output_dir: String,
    pub font_size: f32,
    pub max_workers: usize,
    pub upgrade_mode: bool,
    pub dark_mode: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        let cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let default_workers = ((cpus as f64) * 0.75).floor().max(1.0) as usize;
        Self {
            output_dir: String::new(),
            font_size: 13.0,
            max_workers: default_workers,
            upgrade_mode: false,
            dark_mode: false,
        }
    }
}

impl AppSettings {
    fn settings_path() -> PathBuf {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                return dir.join(SETTINGS_FILE);
            }
        }
        PathBuf::from(SETTINGS_FILE)
    }

    pub fn load() -> Self {
        let path = Self::settings_path();
        if let Ok(content) = std::fs::read_to_string(&path) {
            if let Ok(mut parsed) = serde_json::from_str::<AppSettings>(&content) {
                parsed.font_size = parsed.font_size.clamp(10.0, 20.0);
                if parsed.max_workers == 0 {
                    parsed.max_workers = Self::default().max_workers;
                }
                return parsed;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let path = Self::settings_path();
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }
}
